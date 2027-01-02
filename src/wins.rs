//! Several windows in one process. Because every window lives on the same thread and shares one web engine, a tab moves
//! to another window together with its running page: nothing is loaded again, and videos and half-written forms stay.
//!
//! Everything here runs while `APPS` is not borrowed, because Windows' own move loop delivers messages to all windows
//! for as long as the mouse button is held.
use super::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};

thread_local! {
    /// Main windows that are open, oldest first.
    static WINS: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    /// The window that restores and saves the session was closed while others are still open.
    static ORPHANS: Cell<bool> = const { Cell::new(false) };
    /// Another window of this process is downloading.
    pub(super) static OTHER_DL: Cell<bool> = const { Cell::new(false) };
    /// The mouse is moving a window. Giving a page the focus now would make Windows stop the move halfway.
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// What the event being handled changed that other windows show too.
    static SHARE: Cell<u8> = const { Cell::new(0) };
}

pub(super) const SETTINGS: u8 = 1;
pub(super) const MARKS: u8 = 2;
pub(super) const HISTORY: u8 = 4;
pub(super) const DOWNLOADS: u8 = 8;
pub(super) const EXTS: u8 = 16;
pub(super) const ENGINE: u8 = 32;

pub(super) fn share(what: u8) {
    SHARE.set(SHARE.get() | what);
}

/// Do not focus anything in this window now: a window is being dragged, or the user works in another one of ours
/// (a page that finishes loading in the background must not pull its window to the front).
pub(super) fn hold_focus(hwnd: HWND) -> bool {
    let front = unsafe { GetForegroundWindow() };
    DRAGGING.get() || front != hwnd && WINS.with_borrow(|w| w.contains(&front))
}

/// Register a new main window. Its events are handled from now on.
pub fn add(app: App) {
    WINS.with_borrow_mut(|w| w.push(app.hwnd));
    MAIN.set(app.hwnd);
    APPS.with_borrow_mut(|a| a.push(app));
}

/// Run `f` on the application of this window; None while another event is being handled.
pub fn with_app<R>(hwnd: HWND, f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APPS.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.iter_mut().find(|a| a.hwnd == hwnd).map(f)))
}

/// The main window that a child window, menu, or dialog belongs to.
pub fn main_of(hwnd: HWND) -> HWND {
    let known = |h: HWND| WINS.with_borrow(|w| w.contains(&h));
    unsafe {
        let root = GetAncestor(hwnd, GA_ROOT);
        if known(root) {
            return root;
        }
        GetWindow(root, GW_OWNER).ok().filter(|o| known(*o)).unwrap_or(MAIN.get())
    }
}

/// The window was destroyed. Returns the window that takes over answering for this profile, or None when it was the
/// last one.
pub fn remove(hwnd: HWND) -> Option<HWND> {
    WINS.with_borrow_mut(|w| w.retain(|h| *h != hwnd));
    let gone = APPS.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        let i = a.iter().position(|a| a.hwnd == hwnd)?;
        Some(a.remove(i))
    });
    if gone.as_ref().is_some_and(|a| !a.detached) {
        ORPHANS.set(true);
    }
    let next = WINS.with_borrow(|w| w.first().copied());
    if let (Some(a), true) = (&gone, next.is_some()) {
        a.stop_jobs();
    }
    drop(gone); // closes its pages, outside the borrow
    if let Some(h) = next.filter(|_| MAIN.get() == hwnd) {
        MAIN.set(h);
    }
    next
}

/// The windows an event belongs to. Page events follow the tab, wherever it is now.
pub(super) fn route(apps: &[App], to: HWND, ev: &Ev) -> Vec<usize> {
    let find = |f: &dyn Fn(&App) -> bool| apps.iter().position(f).into_iter().collect::<Vec<_>>();
    let pop = || find(&|a| a.ext_pop.is_some());
    match ev {
        Ev::EngineDied | Ev::SiteMem | Ev::Ext(ExtEv::Blur(_)) => (0..apps.len()).collect(),
        Ev::EnvReady(Ok(_)) => (0..apps.len()).filter(|i| apps[*i].env.is_none()).collect(),
        Ev::Ext(ExtEv::Size(..)) => pop(),
        _ => match ev.tab() {
            Some(engine::POP_ID) => pop(),
            // Without its tab (a download in a tab that closed itself), the event stays with the window it came to.
            Some(id) => {
                let l = find(&|a| a.index(id).is_some());
                if l.is_empty() { find(&|a| a.hwnd == to) } else { l }
            }
            None => find(&|a| a.hwnd == to),
        },
    }
    .into_iter()
    .filter(|i| !apps[*i].tabs.is_empty())
    .collect()
}

/// Bring the other windows up to date with what window `i` just changed.
pub(super) fn spread(apps: &mut [App], i: usize) {
    let what = SHARE.take();
    if what == 0 || apps.len() < 2 {
        return;
    }
    let on = |bit: u8| what & bit != 0;
    let (set, marks, history) = (apps[i].set.clone(), apps[i].marks.clone(), on(HISTORY).then(|| apps[i].history.clone()));
    for j in (0..apps.len()).filter(|j| *j != i) {
        if on(DOWNLOADS) {
            let done = apps[i].dls_done();
            apps[j].use_dls(done);
        }
        let a = &mut apps[j];
        if on(SETTINGS) {
            a.use_settings(set.clone());
            a.wall = None;
        }
        if on(MARKS) {
            a.marks = marks.clone();
            a.read_icons();
        }
        if let Some(h) = &history {
            a.history = h.clone();
            a.history_dirty = false; // window `i` writes it
        }
        if on(EXTS) {
            a.exts.clear();
            a.load_exts(false);
        }
        if on(ENGINE) {
            a.drop_engine();
        }
        a.sync();
        let _ = unsafe { InvalidateRect(Some(a.hwnd), None, false) };
    }
}

/// A tab on its way to another window.
struct Moving {
    tab: Tab,
    dls: Vec<dl::Dl>,
    env: Option<Env>,
}

impl App {
    /// Take a tab out of this window without closing its page. May leave the window without tabs: then it must be
    /// destroyed next.
    fn release(&mut self, id: u64) -> Option<Moving> {
        let i = self.index(id)?;
        self.close_pop();
        self.hide_suggest();
        let mut tab = self.tabs.remove(i);
        tab.group = 0;
        tab.pinned = false;
        let last = self.tabs.is_empty();
        let m = Moving { tab, dls: self.take_dls(if last { None } else { Some(id) }), env: self.env.clone() };
        self.pressed = None;
        self.dragged = false;
        self.hover = None;
        self.hits.clear();
        self.page_full = false;
        if !last {
            if i < self.active || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.regroup();
            self.activate(self.active);
            self.drive();
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
        }
        Some(m)
    }

    fn adopt(&mut self, m: Moving, at: usize) {
        if self.env.is_none() {
            // One engine serves all windows, and its extensions are already loaded.
            self.ext_synced = m.env.is_some();
            self.env = m.env;
        }
        let mut t = m.tab;
        if let Some(v) = &t.view {
            v.reparent(self.hwnd);
        }
        t.shown = false; // measured and shown again by `sync`
        self.dls.extend(m.dls);
        let at = at.min(self.tabs.len());
        self.tabs.insert(at, t);
        if self.tabs.len() > 1 && at <= self.active {
            self.active += 1;
        }
        self.activate(at);
        self.drive();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    /// Where the first tab is drawn, from the top left of the window's content.
    fn first_tab(&self) -> (i32, i32) {
        if self.set.side_tabs {
            (self.s(8), self.base_h() + self.s(46))
        } else {
            (self.s(8), self.s(if self.set.compact { 3 } else { 6 }))
        }
    }

    /// The place in the tab bar under this point, or None when it is somewhere else.
    fn slot_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.full() || self.intro.is_some() {
            return None;
        }
        let pins = self.tabs.iter().filter(|t| t.pinned).count();
        let at = if self.set.side_tabs {
            (0..self.content.left).contains(&x).then(|| (y - self.content.top - self.s(46) + self.side_scroll).max(0) / self.s(37))
        } else {
            (y >= 0 && y < self.s(44) && x >= 0 && x < self.client_w()).then(|| (x - self.s(8)).max(0) / self.tab_w.max(1))
        }?;
        Some((at as usize).clamp(pins, self.tabs.len()))
    }

    /// Restored size of this window, even while it is maximized or in full screen.
    fn plain_size(&self) -> (i32, i32) {
        let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        match &self.windowed {
            Some((_, w)) => wp = *w,
            None => {
                let _ = unsafe { GetWindowPlacement(self.hwnd, &mut wp) };
            }
        }
        let r = wp.rcNormalPosition;
        ((r.right - r.left).max(self.s(480)), (r.bottom - r.top).max(self.s(360)))
    }

    /// Add the tabs of this window to the saved session, so that they are there next time.
    fn keep_tabs(&self) {
        if self.private || !self.set.restore {
            return;
        }
        let mut s = load::<Session>(&self.dir, "sesi.json").unwrap_or_default();
        for t in self.tabs.iter().filter(|t| t.burn.is_none() && t.page != Page::Home) {
            let url = t.page.info().map_or(t.url.clone(), |p| p.1.into());
            if !s.tabs.iter().any(|o| o.url == url) {
                s.tabs.push(store::SavedTab { url, title: t.title.clone(), pinned: false, group: 0 });
            }
        }
        store::save(&self.dir, "sesi.json", &s);
    }

    /// The last window closes after the one that saves the session: add its tabs instead of losing them.
    pub(super) fn keep_orphans(&self) {
        // An open desk already remembers every window.
        if desk::current(&self.dir).is_empty() && self.detached && ORPHANS.get() && WINS.with_borrow(|w| w.len()) == 1 {
            self.keep_tabs();
        }
    }
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

fn button_down() -> bool {
    unsafe {
        let k = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(k.0 as i32) < 0
    }
}

/// Let Windows move the window with the mouse until the button is released: smooth, across monitors, and with Snap.
/// Dropping it on the tab bar of another window puts the tab there.
pub(super) fn drag_window(hwnd: HWND) {
    DRAGGING.set(true);
    let moved = move_loop(hwnd);
    DRAGGING.set(false);
    if moved {
        attach(hwnd);
    }
    dispatch(unsafe { GetForegroundWindow() }, Ev::Focus);
}

/// True when the window ended up somewhere else.
fn move_loop(hwnd: HWND) -> bool {
    unsafe {
        if !button_down() {
            return false;
        }
        let mut start = RECT::default();
        let _ = GetWindowRect(hwnd, &mut start);
        let p = cursor();
        let _ = ReleaseCapture();
        let at = LPARAM(((p.y as u16 as u32) << 16 | p.x as u16 as u32) as i32 as isize);
        SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM((SC_MOVE | 0x2) as usize)), Some(at));
        let mut end = RECT::default();
        // Unchanged when canceled with Esc, or never moved.
        IsWindow(Some(hwnd)).as_bool() && GetWindowRect(hwnd, &mut end).is_ok() && end != start
    }
}

/// The window of ours right below the dragged one at this point. A window of another program in between hides it.
fn below(hwnd: HWND, p: POINT) -> Option<HWND> {
    let mut h = hwnd;
    loop {
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok().filter(|h| !h.is_invalid())?;
        let (mut r, mut cloaked) = (RECT::default(), 0u32);
        unsafe {
            let _ = GetWindowRect(h, &mut r);
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            let through = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || cloaked != 0 || through || !PtInRect(&r, p).as_bool() {
                continue;
            }
        }
        // Menus and suggestions of the dragged window itself do not count.
        if main_of(h) == hwnd && h != hwnd && unsafe { GetWindow(h, GW_OWNER) }.is_ok_and(|o| o == hwnd) {
            continue;
        }
        return WINS.with_borrow(|w| w.contains(&h)).then_some(h);
    }
}

fn attach(hwnd: HWND) {
    let p = cursor();
    let Some(to) = below(hwnd, p) else { return };
    let mut c = p;
    let _ = unsafe { ScreenToClient(to, &mut c) };
    let done = APPS.with_borrow_mut(|apps| {
        let from = apps.iter().position(|a| a.hwnd == hwnd)?;
        let at = apps.iter().position(|a| a.hwnd == to)?;
        let x = side_x(c.x, 1, apps[at].client_w());
        let slot = apps[at].slot_at(x, c.y)?;
        if apps[from].tabs.len() != 1 || apps[from].tabs[0].creating || apps[from].intro.is_some() {
            return None;
        }
        let id = apps[from].tabs[0].id;
        let m = apps[from].release(id)?;
        apps[at].adopt(m, slot);
        // The window that saves the session hands this duty over instead of leaving it behind.
        if !std::mem::replace(&mut apps[from].detached, true) {
            apps[at].detached = false;
        }
        Some(())
    });
    if done.is_some() {
        unsafe {
            let _ = DestroyWindow(hwnd);
            let _ = SetForegroundWindow(to);
        }
        drain();
    }
}

/// Move a tab into a window of its own. `grab`: the cursor is holding the tab at this point inside it, and the new
/// window follows the mouse at once. Without it, the new window opens next to the old one.
pub(super) fn tear(from: HWND, id: u64, grab: Option<(i32, i32)>) {
    let Some(Some((dir, private, size, dpi))) =
        with_app(from, |a| (a.tabs.len() > 1 && a.index(id).is_some()).then(|| (a.dir.clone(), a.private, a.plain_size(), a.dpi)))
    else {
        return;
    };
    let p = cursor();
    let s1 = (dpi / 96).max(1);
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut mi) };
    let work = mi.rcWork;
    let (w, h) = (size.0.min(work.right - work.left), size.1.min(work.bottom - work.top));
    let place = match grab {
        Some(_) => rect(p.x - w / 4, p.y - 20 * s1, w, h),
        None => {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(from, &mut r) };
            rect((r.left + 36 * s1).clamp(work.left, work.right - w), (r.top + 36 * s1).clamp(work.top, work.bottom - h), w, h)
        }
    };
    let Ok(new) = (unsafe { crate::new_window(dir, private, true, Some(place)) }) else { return };
    DRAGGING.set(grab.is_some());
    let ok = APPS.with_borrow_mut(|apps| {
        let a = apps.iter().position(|a| a.hwnd == from)?;
        let b = apps.iter().position(|a| a.hwnd == new)?;
        let m = apps[a].release(id)?;
        let (news, asked, icons) = (apps[a].news.clone(), apps[a].asked, apps[a].icons.clone());
        let b = &mut apps[b];
        (b.news, b.asked, b.icons) = (news, asked, icons);
        b.adopt(m, 0);
        Some(())
    });
    if ok.is_none() {
        DRAGGING.set(false);
        let _ = unsafe { DestroyWindow(new) };
        return;
    }
    unsafe {
        if let Some((gx, gy)) = grab {
            // Put the tab exactly under the cursor, where it was held.
            let (mut o, mut r, mut c) = (POINT::default(), RECT::default(), RECT::default());
            let _ = ClientToScreen(new, &mut o);
            let _ = GetWindowRect(new, &mut r);
            let _ = GetClientRect(new, &mut c);
            // The other monitor may have a different scale.
            let (first, now) = with_app(new, |a| (a.first_tab(), a.dpi)).unwrap_or(((0, 0), dpi));
            let x = side_x(first.0 + gx.clamp(0, 200 * dpi / 96) * now / dpi, 1, c.right);
            let y = first.1 + gy.clamp(0, 32 * dpi / 96) * now / dpi;
            let _ = SetWindowPos(new, None, p.x - x - (o.x - r.left), p.y - y - (o.y - r.top), 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = ShowWindow(new, SW_SHOW);
        let _ = SetForegroundWindow(new);
        let _ = UpdateWindow(new);
        SetTimer(Some(new), 1, 5000, None);
    }
    drain();
    if grab.is_some() {
        drag_window(new);
    }
}

/// Close every window of this process, keeping all tabs for the next start. Used by the updater.
pub(super) fn quit_all() {
    desk::keep();
    let all = APPS.with_borrow_mut(|apps| {
        for a in apps.iter_mut() {
            a.dl_guard(None);
            a.save_all();
        }
        apps.iter().filter(|a| a.detached && desk::current(&a.dir).is_empty()).for_each(App::keep_tabs);
        // The window that owns the session goes last.
        let mut v: Vec<(bool, HWND)> = apps.iter().map(|a| (!a.detached, a.hwnd)).collect();
        v.sort_by_key(|x| x.0);
        v
    });
    ORPHANS.set(false);
    for (_, h) in all {
        let _ = unsafe { DestroyWindow(h) };
    }
}

/// Windows of Levser that run in another process (private windows and other profiles). They keep the program file in
/// use, so it cannot be replaced.
pub(super) fn others_open() -> bool {
    !others().is_empty()
}

/// Close them the same way as the X button, so that they save their data and can still ask about downloads.
pub(super) fn ask_others_to_close() {
    for h in others() {
        let _ = unsafe { PostMessageW(Some(HWND(h as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

fn others() -> Vec<isize> {
    let mut out = Vec::new();
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let Ok(me) = std::env::current_exe() else { return out };
    let mut after = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, crate::CLASS, windows::core::PCWSTR::null()) {
            if h.is_invalid() {
                break;
            }
            after = Some(h);
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == std::process::id() {
                continue;
            }
            let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
            let (mut b, mut n) = ([0u16; 1024], 1024u32);
            let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n).is_ok();
            let _ = CloseHandle(p);
            if ok && String::from_utf16_lossy(&b[..n as usize]).eq_ignore_ascii_case(&me.to_string_lossy()) {
                out.push(h.0 as isize);
            }
        }
    }
    out
}
