//! Desks: named sets of windows, each with its place on the monitors and its tabs. Only one desk is open at a time; the
//! others exist as a few lines in `meja.json`, so they use no memory at all.
//!
//! Like `wins`, everything that opens, moves, or closes windows runs while `APPS` is not borrowed.
use super::*;
use store::Session;

const FILE: &str = "meja.json";
/// A window that was closed leaves its desk only after this long. Until then the user may simply be closing Levser,
/// one window after the other, and wants all of them back next time.
const SETTLE: Duration = Duration::from_secs(60);
pub(super) const NAME_MAX: usize = 40;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct DeskWin {
    pub place: Option<Place>,
    #[serde(flatten)]
    pub tabs: Session,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Desk {
    name: String,
    windows: Vec<DeskWin>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Desks {
    /// The desk that is open; empty when the windows belong to none.
    current: String,
    list: Vec<Desk>,
}

/// For menus: name, number of windows and tabs, and whether it is open.
pub(super) struct Info {
    pub name: String,
    pub windows: usize,
    pub tabs: usize,
    pub on: bool,
}

thread_local! {
    static ALL: RefCell<Option<Desks>> = const { RefCell::new(None) };
    /// This process owns the session of its profile. Private windows and secondary processes have no desks.
    static OWNER: Cell<bool> = const { Cell::new(false) };
    /// Since when fewer windows are open than the desk has.
    static FEWER: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Desks {
    fn at(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|d| same(&d.name, name))
    }
    /// Store windows under a name, replacing the desk that has it.
    fn put(&mut self, name: &str, windows: Vec<DeskWin>) {
        match self.at(name) {
            Some(i) => self.list[i].windows = windows,
            None => self.list.push(Desk { name: name.into(), windows }),
        }
    }
    /// A name that is still free: "Before", "Before 2", ...
    fn free(&self, base: &str) -> String {
        (1..).map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") }).find(|n| self.at(n).is_none()).unwrap_or_default()
    }
}

/// Read the desks, change them, and write the file when something really changed.
fn with<R>(dir: &std::path::Path, f: impl FnOnce(&mut Desks) -> R) -> R {
    ALL.with_borrow_mut(|a| {
        let d = a.get_or_insert_with(|| load(dir, FILE).unwrap_or_default());
        let before = serde_json::to_string(d).unwrap_or_default();
        let r = f(d);
        if serde_json::to_string(d).unwrap_or_default() != before {
            store::save(dir, FILE, d);
        }
        r
    })
}

pub(super) fn owner() -> bool {
    OWNER.get()
}

pub(super) fn list(dir: &std::path::Path) -> Vec<Info> {
    if !owner() {
        return Vec::new();
    }
    with(dir, |d| {
        let on = |n: &str| !d.current.is_empty() && same(n, &d.current);
        d.list.iter().map(|k| Info { name: k.name.clone(), windows: k.windows.len(), tabs: k.windows.iter().map(|w| w.tabs.tabs.len()).sum(), on: on(&k.name) }).collect()
    })
}

/// Name of the open desk, or empty.
pub(super) fn current(dir: &std::path::Path) -> String {
    if owner() { with(dir, |d| d.current.clone()) } else { String::new() }
}

/// Called once, by the first window. Returns what that window should show when a desk was open last time. Without
/// session restore Levser starts empty, and the desk simply counts as closed.
pub(super) fn begin(dir: &std::path::Path, restore: bool) -> Option<DeskWin> {
    OWNER.set(true);
    with(dir, |d| {
        let first = d.at(&d.current).filter(|_| restore && !d.current.is_empty()).and_then(|i| d.list[i].windows.first().cloned());
        if first.is_none() {
            d.current.clear();
        }
        first
    })
}

/// The windows that are open now. The one that saves the session comes first, because it is there at the next start.
fn capture(apps: &[App]) -> Vec<DeskWin> {
    let mut v: Vec<&App> = apps.iter().filter(|a| !a.private && !a.tabs.is_empty() && a.intro.is_none()).collect();
    v.sort_by_key(|a| a.detached);
    v.into_iter().map(|a| DeskWin { place: a.place_now(), tabs: a.session() }).collect()
}

/// Bring the open desk up to date with its windows.
pub(super) fn keep() {
    if !owner() {
        return;
    }
    let Some((dir, now)) = APPS.with(|a| a.try_borrow().ok().and_then(|a| Some((a.first()?.dir.clone(), capture(&a))))) else { return };
    if now.is_empty() {
        return;
    }
    with(&dir, |d| {
        let Some(i) = d.at(&d.current).filter(|_| !d.current.is_empty()) else { return };
        if now.len() < d.list[i].windows.len() {
            let since = FEWER.get().unwrap_or_else(Instant::now);
            FEWER.set(Some(since));
            if since.elapsed() < SETTLE {
                return;
            }
        }
        FEWER.set(None);
        d.list[i].windows = now;
    });
}

/// Save all open windows as a desk, which is then the open one.
pub(super) fn save_as(name: &str) {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect();
    if name.is_empty() || !owner() {
        return;
    }
    let (dir, now) = APPS.with_borrow(|a| (a.first().map(|a| a.dir.clone()).unwrap_or_default(), capture(a)));
    if now.is_empty() {
        return;
    }
    FEWER.set(None);
    with(&dir, |d| {
        d.put(&name, now);
        d.current = d.at(&name).map(|i| d.list[i].name.clone()).unwrap_or_default();
    });
}

/// Delete a desk. Its windows stay when it is the open one.
pub(super) fn delete(dir: &std::path::Path, name: &str) {
    with(dir, |d| {
        d.list.retain(|k| !same(&k.name, name));
        if same(&d.current, name) {
            d.current.clear();
        }
    });
}

/// Move a window to its saved place. A place on a monitor that is not there anymore is ignored.
fn place(hwnd: HWND, p: Option<Place>, visible: bool) {
    let mut big = false;
    if let Some(p) = p {
        let r = RECT { left: p.0, top: p.1, right: p.2, bottom: p.3 };
        let bar = RECT { bottom: r.top + 40, ..r };
        if r.right - r.left >= 200 && r.bottom - r.top >= 200 && !unsafe { MonitorFromRect(&bar, MONITOR_DEFAULTTONULL) }.is_invalid() {
            let show = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            let wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, showCmd: show.0 as u32, rcNormalPosition: r, ..Default::default() };
            // Twice: arriving on a monitor with another scale resizes the window the first time.
            for _ in 0..2 {
                let _ = unsafe { SetWindowPlacement(hwnd, &wp) };
            }
            big = p.4;
        }
    }
    unsafe {
        if big {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        } else if !visible {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Open the windows of a desk next to the main one.
fn unfold(main: HWND, windows: &[DeskWin]) {
    for w in windows {
        let Some((dir, env, icons)) = wins::with_app(main, |a| (a.dir.clone(), a.env.clone(), a.icons.clone())) else { return };
        let Ok(h) = (unsafe { crate::new_window(dir, false, true, None) }) else { return };
        wins::with_app(h, |a| {
            // One engine serves all windows, and its extensions are already loaded.
            a.ext_synced = env.is_some();
            a.env = env;
            a.icons = icons;
            a.start_with(Some(w.tabs.clone()), None);
        });
        place(h, w.place, false);
        unsafe { SetTimer(Some(h), 1, 5000, None) };
    }
}

/// After Levser has started: open the other windows of the desk that was open last time.
pub fn resume(main: HWND) {
    let Some(dir) = wins::with_app(main, |a| a.dir.clone()).filter(|_| owner()) else { return };
    let rest = with(&dir, |d| d.at(&d.current).filter(|_| !d.current.is_empty()).map(|i| d.list[i].windows[1..].to_vec())).unwrap_or_default();
    if !rest.is_empty() {
        unfold(main, &rest);
        let _ = unsafe { SetForegroundWindow(main) };
        drain();
    }
}

/// Put away the open windows and bring back those of another desk. Nothing is lost: windows that belong to no desk
/// become one.
pub(super) fn open(hwnd: HWND, name: &str) {
    if !owner() {
        return;
    }
    let (dir, busy, now, blank) = APPS.with_borrow(|a| {
        let real = a.iter().any(|a| a.tabs.iter().any(|t| t.burn.is_none() && t.page == Page::Web));
        (a.first().map(|a| a.dir.clone()).unwrap_or_default(), a.iter().any(|a| a.dl_running() || a.tabs.iter().any(|t| t.downloads > 0)), capture(a), !real)
    });
    let target = with(&dir, |d| d.at(name).map(|i| (d.list[i].name.clone(), d.list[i].windows.clone(), same(name, &d.current))));
    let Some((name, windows, already)) = target else { return };
    if already {
        let all: Vec<HWND> = APPS.with_borrow(|a| a.iter().map(|a| a.hwnd).filter(|h| *h != hwnd).collect());
        for h in all.into_iter().chain([hwnd]) {
            unsafe {
                let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(h);
            }
        }
        return;
    }
    if busy {
        return dispatch(hwnd, Ev::Say(tr("Masih ada unduhan yang berjalan. Tunggu sampai selesai, lalu ganti meja.").into()));
    }
    let Some((first, rest)) = windows.split_first() else { return };
    with(&dir, |d| {
        if !d.current.is_empty() {
            let cur = d.current.clone();
            d.put(&cur, now);
        } else if !blank {
            let old = d.free(tr("Meja sebelumnya"));
            d.put(&old, now);
        }
        d.current = name;
    });
    FEWER.set(None);
    let (main, old) = APPS.with_borrow_mut(|a| {
        a.iter_mut().for_each(App::save_all);
        let main = a.iter().find(|a| !a.detached).map_or(hwnd, |a| a.hwnd);
        (main, a.iter().map(|a| a.hwnd).filter(|h| *h != main).collect::<Vec<_>>())
    });
    wins::with_app(main, |a| {
        a.detached = false;
        a.use_session(first.tabs.clone());
    });
    place(main, first.place, true);
    unfold(main, rest);
    for h in old {
        wins::with_app(h, |a| a.dl_guard(None));
        let _ = unsafe { DestroyWindow(h) };
    }
    unsafe {
        if IsIconic(main).as_bool() {
            let _ = ShowWindow(main, SW_RESTORE);
        }
        let _ = SetForegroundWindow(main);
    }
    drain();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(url: &str) -> DeskWin {
        let tabs = vec![store::SavedTab { url: url.into(), title: String::new(), pinned: false, group: 0 }];
        DeskWin { place: Some(Place(1, 2, 3, 4, true)), tabs: Session { tabs, ..Default::default() } }
    }

    #[test]
    fn meja_tersimpan() {
        let mut d = Desks::default();
        d.put("Work", vec![win("https://a/"), win("https://b/")]);
        d.put("work", vec![win("https://c/")]);
        d.put("Gaming", vec![win("https://d/")]);
        assert_eq!((d.list.len(), d.list[0].name.as_str(), d.list[0].windows.len()), (2, "Work", 1));
        assert_eq!(d.free("Before"), "Before");
        d.put("before", vec![]);
        assert_eq!(d.free("Before"), "Before 2");
        let back: Desks = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert!(back.list[0].windows[0].place == Some(Place(1, 2, 3, 4, true)));
        assert_eq!(back.list[0].windows[0].tabs.tabs[0].url, "https://c/");
    }

    #[test]
    fn mulai_lagi() {
        let dir = std::env::temp_dir().join(format!("levser-meja-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        with(&dir, |d| {
            d.put("Work", vec![win("https://a/"), win("https://b/")]);
            d.current = "Work".into();
        });
        assert_eq!(begin(&dir, true).unwrap().tabs.tabs[0].url, "https://a/");
        assert!(list(&dir)[0].on && list(&dir)[0].windows == 2 && current(&dir) == "Work");
        // Started without its tabs: the desk stays as it was instead of being overwritten by an empty window.
        assert!(begin(&dir, false).is_none() && current(&dir).is_empty() && list(&dir)[0].tabs == 2);
        delete(&dir, "WORK");
        assert!(list(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
