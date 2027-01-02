//! Application state, event handling, and interface painting.
//!
//! The important rule: every event enters a queue and is handled one at a time in `drain`. Menus and dialogs (which
//! run their own message loop) run as a `Modal` after the borrow of `APPS` is released, so it is never borrowed
//! twice.
use crate::engine::{self, Env, View};
use crate::gfx::*;
use crate::google::Account;
use crate::icon;
use crate::lang::{self, tr, trf};
use crate::update;
use crate::scene;
use crate::store::{self, *};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Controller, ICoreWebView2DownloadOperation};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[path = "desk.rs"]
pub(crate) mod desk;
#[path = "dl.rs"]
pub(crate) mod dl;
#[path = "ext.rs"]
mod ext;
#[path = "intro.rs"]
mod intro;
#[path = "ui.rs"]
mod ui;
#[path = "sync.rs"]
mod sync;
#[path = "wins.rs"]
pub(crate) mod wins;

thread_local! {
    /// One entry per main window of this process.
    pub static APPS: RefCell<Vec<App>> = const { RefCell::new(Vec::new()) };
    static QUEUE: RefCell<VecDeque<(To, Ev)>> = const { RefCell::new(VecDeque::new()) };
    /// The window whose event was handled last; receives the events that belong to no window in particular.
    pub static MAIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// Tab ids are unique across all windows, because tabs move between them.
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    /// True while the address box text is changed by the program instead of the user.
    pub static SETTING_TEXT: Cell<bool> = const { Cell::new(false) };
    /// Windows in full screen, where Esc means leaving it.
    static FULL: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    /// Text color, background, and brush of the address box. Kept apart from `APPS` because Windows also asks for
    /// them while `APPS` is borrowed (the box would turn white if that failed).
    pub static EDIT_COLORS: Cell<(COLORREF, COLORREF, HBRUSH)> =
        const { Cell::new((COLORREF(0), COLORREF(0), HBRUSH(std::ptr::null_mut()))) };
}

pub const WM_DRAIN: u32 = WM_APP + 1;
/// Sent by the painting thread when the wallpaper is finished.
pub const WM_SCENE: u32 = WM_APP + 2;
/// Sent by the Google sign-in thread when it is finished.
pub const WM_LOGIN: u32 = WM_APP + 3;
/// Sent by the update thread when it has news.
pub const WM_UPDATE: u32 = WM_APP + 4;
/// Sent by the extension thread when its download is finished.
pub const WM_EXT: u32 = WM_APP + 5;

pub const WM_SYNC: u32 = WM_APP + 6;
/// Sent by the translation thread when its answer is ready.
pub const WM_TRANSLATE: u32 = WM_APP + 7;
/// Sent by a media probe when its answer is ready.
pub const WM_MEDIA: u32 = WM_APP + 8;
/// Sent by the background search-suggestion thread when results arrive.
pub const WM_SUGGEST: u32 = WM_APP + 9;
pub const WM_RECALL: u32 = WM_APP + 10;
/// Tab, the playlist that was read, and what it holds.
type MediaReply = (u64, String, Vec<crate::media::MediaItem>);
type Painted = (String, i32, i32, Vec<u32>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    NewTab, CloseTab, Reopen, NextTab, PrevTab, TabN(usize), FocusUrl, Reload, Back, Forward, Home,
    Star, History, Bookmarks, Downloads, Settings, Memory, Private, ToggleBar, Fullscreen, Print,
    ZoomIn, ZoomOut, ZoomReset, Quit, Burn, Unfull,
    Pip, SideTabs, Extensions, Reader, Translate, Media,
    Palette, SavePage, DarkWeb, Douse,
    Unique, Desks, Phone, Bill, Recall, Game,
    Grab,
}

pub enum ExtEv {
    /// The user agreed to install the extension that was prepared.
    Install(String),
    /// The engine finished loading it, or refused it.
    Added(String, windows::core::Result<bool>),
    /// An extension from a developer folder finished reloading.
    Reloaded(String, windows::core::Result<()>),
    Remove(String),
    Gone(String),
    Open(String),
    /// Pin an extension icon to the toolbar, or unpin it.
    Pin(String),
    /// Turn an extension on or off.
    Switch(String),
    /// Restart the web engine so that the tab audio permission takes effect.
    Restart,
    /// Ask for confirmation before removing an extension.
    Confirm(String),
    /// Its small window lost focus.
    Blur(isize),
    Size(i32, i32),
}

pub enum Ev {
    EnvReady(windows::core::Result<Env>),
    ViewReady(u64, windows::core::Result<ICoreWebView2Controller>),
    EngineDied,
    Title(u64, String),
    Source(u64, String, bool),
    Loading(u64),
    /// Finished loading: whether it worked, and the engine's error code.
    Loaded(u64, bool, i32),
    Nav(u64, bool, bool),
    Favicon(u64, Option<Image>, Vec<u8>),
    Audio(u64, bool),
    Download(u64, i32),
    PageFullscreen(u64, bool),
    OpenTab(u64, String),
    /// Open a link in a new tab without switching to it.
    OpenBack(u64, String),
    /// Search for the text selected on the page.
    Search(u64, String),
    /// Translate the text selected on the page from the context menu.
    TrSelection(u64, String),
    /// Page HTML captured for Save Page (`Ctrl+S`).
    PageHtml(String, String),
    /// Result of writing a saved page to disk.
    PageSaved(Result<PathBuf, String>),
    /// Toggle smart website dark mode (`Ctrl+Shift+M`).
    ToggleDarkWeb,
    Readable(u64, bool),
    /// This tab's startup scripts are registered, so its first page may open.
    First(u64),
    /// Ctrl+Enter in the address box.
    UrlCom,
    MarkRename(usize),
    CloseTab(u64),
    ForceClose(u64),
    CloseOthers(u64),
    CloseRight(u64),
    CloseLeft(u64),
    Duplicate(u64),
    DetachTab(u64),
    Mute(u64),
    Pin(u64),
    Group(u64, u8),
    GroupMenu(u64),
    NewGroup(u64),
    Recolor(u8, u8),
    RenameGroup(u8),
    Collapse(u8),
    /// Open the user profile submenu.
    ProfileMenu,
    /// Move (relaunch) to a named profile; "default" is the main one.
    SwitchProfile(String),
    /// Dialog for creating a new profile.
    NewProfile,
    DelBookmark(usize),
    OpenMark(String),
    /// Open the Bookmarks page at this folder.
    MarkDir(String),
    MoveMenu(usize),
    MoveMark(usize, String),
    FolderNew(usize),
    FolderRename(usize),
    FolderOpen(String),
    /// Move everything out of a folder.
    FolderFree(String),
    FolderAsk(String),
    FolderDel(String),
    DelHistory(usize),
    Wallpaper(String),
    PickedImage(PathBuf),
    ClearHistory,
    ClearData,
    Cmd(Cmd),
    Go(String),
    Size(bool),
    Moved,
    Dpi(u32),
    Focus,
    Save,
    Tick,
    SceneReady,
    MouseDown(i32, i32, u8),
    MouseUp(i32, i32),
    MouseMove(i32, i32, bool),
    MouseLeave,
    Wheel(i32),
    UrlTyped,
    UrlEnter,
    UrlEsc,
    UrlArrow(i32),
    UrlBlur,
    SuggestClick(i32),
    SuggestHover(i32),
    SuggestTick,
    SuggestMsg,
    WarmTick,
    Anim,
    Theme,
    /// Put every other tab to sleep now.
    Douse,
    /// Open settings at a given section.
    Section(usize),
    /// Refill the time of an Ember tab.
    Refuel(u64),
    PickImage,
    ForceQuit,
    PopMove(i32, i32),
    PopClick(i32, i32),
    PopKey(u16),
    PopTyped,
    PopBlur,
    DlNew(u64, ICoreWebView2DownloadOperation),
    DlTick,
    /// The side tab bar should widen or shrink.
    SideTick,
    /// The mouse's "back" side button was pressed over a web page, at this point.
    WebBack(i32, i32),
    LoginDone,
    SyncDone,
    Update,
    /// The user agreed to close the other Levser processes for the update.
    UpdateOver(PathBuf),
    /// The first page has content: the background returns to the web's default white.
    Dom(u64),
    /// Check whether the cursor touches the top edge in full screen.
    Peek,
    Key(u16),
    /// Picture-in-picture result: turned on, or turned off. Both false means it failed.
    Pip(u64, bool, bool),
    /// Import bookmarks from another browser's file.
    Import(PathBuf),
    /// Choose a bookmark file to import, and save the bookmarks to a file.
    ImportFile,
    ExportMarks(PathBuf),
    Ext(ExtEv),
    ExtMsg,
    /// A `.crx` package was caught among the downloads: install it as an extension.
    InstallCrx(String),
    /// Open the dialog for choosing a `.crx` file on the computer.
    LoadCrx,
    /// Choose the folder of an extension under development.
    LoadFolder,
    FolderPicked(PathBuf),
    DownloadDir(PathBuf),
    /// Right-click in the address box, and the choices there.
    EditMenu,
    EditDo(u32),
    /// Show or hide one toolbar button.
    Tool(u8),
    /// Show or hide one part of the start page.
    HomePart(u8),
    /// This site may or may not be put to sleep.
    Awake(String),
    PasteGo,
    /// A request or message from the translation script on a page, and the answer to it.
    TrReq(u64, String),
    TrMsg,
    TrPage,
    TrRestore,
    TrQuick,
    TrLang(String),
    /// A `.crx` file was chosen: read and install it.
    CrxPicked(PathBuf),
    /// The network delivered a video, a sound, or a playlist to this tab.
    MediaFound(u64, crate::media::MediaItem),
    /// The page's answer to `ask_media`.
    MediaPage(u64, serde_json::Value),
    /// Read this playlist, with the cookies for its address.
    MediaProbe(u64, crate::media::MediaItem, String),
    MediaMsg,
    MediaDl(crate::media::MediaItem),
    /// Find what can be downloaded at this link.
    Grab(String),
    GrabTick,
    /// The user agreed to fetch yt-dlp, which then reads this address.
    ToolGet(String),
    /// Start the download: cookies, and whether it may be listed on disk.
    MediaGo(crate::media::MediaItem, String, bool),
    /// Show a message.
    Say(String),
    DeskOpen(String),
    /// Ask for the name under which the open windows are saved.
    DeskSave,
    DeskDelMenu,
    DeskAsk(String),
    DeskDel(String),
    /// The memory of each tab was measured.
    SiteMem,
    /// Address and text of a page that has been read for a while.
    PageText(u64, String, String),
    /// The user agreed to have pages remembered.
    RecallOn,
    RecallMsg,
    /// Delete the text of every page that was remembered.
    RecallClear,
    /// Open another program of the Lev family, by its place in `ui::FAMILY`.
    Companion(usize),
}

pub enum Modal {
    MainMenu,
    Palette,
    SavePage(String, String),
    TabMenu(u64, bool),
    GroupMenu(u64),
    ProfileMenu,
    MarkMenu(usize),
    /// Folder contents, folder options, and the choice of a destination folder.
    FolderList(usize),
    FolderMenu(usize),
    MoveMenu(usize),
    /// Bookmarks that do not fit on the bar, starting at this index.
    MoreMarks(usize),
    AskFolder(String),
    WallMenu,
    ImportMenu,
    ImportFile,
    ExportMarks,
    AskEngineRestart,
    RowMenu(usize),
    ExtMenu,
    TranslateMenu,
    MediaMenu,
    /// What yt-dlp found.
    FoundMenu,
    AskTool(String),
    /// Right-click menu of one extension icon on the toolbar.
    ExtOne(usize),
    AskExt(String, crate::crx::Info),
    AskExtRestart(String),
    AskExtGone(String),
    Meter,
    PickImage,
    LoadCrx,
    LoadFolder,
    DownloadDir,
    LoadMenu,
    ToolMenu,
    HomeMenu,
    EditMenu,
    Msg(String),
    ConfirmClose(u64),
    ConfirmQuit,
    ConfirmClearHistory,
    ConfirmClearData,
    Private,
    Destroy,
    /// Let the mouse move this window.
    DragWindow,
    /// Move a tab to a window of its own; see `wins::tear`.
    Tear(u64, Option<(i32, i32)>),
    /// Close all windows of this process.
    QuitAll,
    /// Other Levser processes keep the program file in use; this installer waits for them.
    AskUpdate(PathBuf),
    /// Menu with the features born in Levser.
    UniqueMenu,
    DeskMenu,
    DeskDelMenu,
    AskDesk(String),
    /// Open, save, or refresh a desk; see `desk`.
    DeskOpen(String),
    DeskSaveAs(String),
    DeskKeep,
    AskRecall,
    AskRecallClear,
    /// The code that opens this page on a phone.
    Phone,
    /// What this site costs.
    Bill,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Hit {
    Find, Tab(u64), TabClose(u64), TabAudio(u64), NewTab, Back, Forward, Reload, Home, Star, Reader, Translate, Media, Menu, SettingsBtn, Omni, Tool(u8),
    Mark(usize), Folder(usize), MoreMarks(usize), Wall, Row(usize), RowDel(usize), ClearHistory, AddMark,
    Close, Max, Min, Meter, Burn, Shield, Nav(usize), Set(u8, u8), Group(u8),
    Downloads, PickDns, Upgrade, CheckUpdate, NoNews, Dl(usize, u8), Ext(usize, u8), Intro(u8), Login, Logout,
}

#[derive(Clone, Copy, PartialEq)]
enum Page { Web, Home, History, Bookmarks, Settings, Memory, Downloads, Extensions, Recall }

impl Page {
    const INTERNAL: [(Page, &'static str, &'static str); 8] = [
        (Page::Home, "levser://home", "Tab baru"),
        (Page::History, "levser://history", "Riwayat"),
        (Page::Bookmarks, "levser://bookmarks", "Bookmark"),
        (Page::Settings, "levser://settings", "Pengaturan"),
        (Page::Memory, "levser://memory", "Pemakaian memori"),
        (Page::Downloads, "levser://downloads", "Unduhan"),
        (Page::Extensions, "levser://extensions", "Ekstensi"),
        (Page::Recall, "levser://recall", "Yang pernah dibaca"),
    ];
    fn from_url(u: &str) -> Page {
        let u = u.trim_end_matches('/').to_ascii_lowercase();
        let u = u.strip_prefix("madify://").map(|rest| format!("levser://{rest}")).unwrap_or(u);
        let u = match u.as_str() {
            "levser://riwayat" => "levser://history",
            "levser://bookmark" => "levser://bookmarks",
            "levser://pengaturan" => "levser://settings",
            "levser://memori" => "levser://memory",
            "levser://unduhan" => "levser://downloads",
            u => u,
        };
        Self::INTERNAL.iter().find(|p| p.1 == u).map_or(Page::Home, |p| p.0)
    }
    fn info(self) -> Option<&'static (Page, &'static str, &'static str)> {
        Self::INTERNAL.iter().find(|p| p.0 == self)
    }
}

/// How often the page of a pasted link is searched, every 0.7 seconds.
const GRAB_LOOKS: u8 = 22;
/// Stands for yt-dlp where media answers name their tab.
const TOOL_ID: u64 = u64::MAX;

struct Tab {
    id: u64,
    /// Address of an extension's new tab page. Not shown in the address box.
    blank: String,
    /// The tab that opened this one in the background.
    opener: u64,
    /// The page is suitable for Reader Mode.
    readable: bool,
    media: Vec<crate::media::MediaItem>,
    /// Answers still expected before the media menu opens.
    media_wait: u32,
    /// Looks left at the page of a pasted link, until something to download shows up; 0 = not looking.
    grab: u8,
    /// The page plays something whose file it does not name.
    blob: bool,
    page: Page,
    url: String,
    title: String,
    icon: Option<Rc<Image>>,
    view: Option<View>,
    creating: bool,
    shown: bool,
    /// The page could not be opened: title and explanation.
    err: Option<(&'static str, &'static str)>,
    loading: bool,
    back: bool,
    fwd: bool,
    audio: bool,
    muted: bool,
    downloads: i32,
    seen: Instant,
    /// Its video is showing in a small window, so this tab is not put to sleep.
    pip: bool,
    /// Ember tab: when this tab burns out.
    burn: Option<Instant>,
    /// Ticks this page has been on screen; 255 = its text was already remembered.
    look: u8,
    /// Pinned tab: shown compactly on the left and never put to sleep.
    pinned: bool,
    /// Color group, 0 = no group, 1..=6 = color.
    group: u8,
    /// The page is showing a translation, or is still being translated.
    translated: bool,
    translating: bool,
    /// Ticks left until the memory left over from loading the page is cleaned up; 0 = none.
    tidy: u8,
    tidied: Option<Instant>,
}

impl Tab {
    fn forget_media(&mut self) {
        self.media = Vec::new();
        self.media_wait = 0;
        self.blob = false;
    }
    /// `awake`: sites that must not be put to sleep.
    fn can_sleep(&self, awake: &[String]) -> bool {
        !store::on_site(awake, &self.url) && !self.shown && !self.pinned && !self.audio && !self.pip && !self.loading && self.downloads == 0 && self.view.as_ref().is_some_and(|v| !v.suspended)
    }
    fn address(&self) -> &str {
        match self.page.info() {
            Some((Page::Home, ..)) => "",
            Some(p) => p.1,
            None if self.url == "about:blank" => "",
            None if !self.blank.is_empty() && self.url.starts_with(&self.blank) => "",
            None => &self.url,
        }
    }
    fn label(&self) -> &str {
        match self.page.info() {
            Some(p) => tr(p.2),
            None if self.title.is_empty() => &self.url,
            None => &self.title,
        }
    }
}

#[derive(Clone, Copy)]
struct Colors { bar: u32, field: u32, text: u32, dim: u32, hover: u32, page: u32 }

/// Colors of the bar, cards, and background for one theme: a neutral base mixed with the theme's own color. Light
/// mode is deliberately soft gray instead of white, so that it does not glare.
fn colors(theme: usize, dark: bool, black: bool) -> Colors {
    let tint = ui::THEMES[theme.min(ui::THEMES.len() - 1)].3;
    let m = |base: u32, t: f32| ui::lerp(base, tint, t);
    if black {
        // Pure OLED black with neutral charcoal cards.
        Colors { bar: 0, field: m(0x141518, 0.04), text: 0xf0f2f5, dim: 0x9aa0ac, hover: m(0x212329, 0.06), page: 0 }
    } else if dark {
        // Authentic Brave Desktop matte charcoal palette (calm neutral surfaces, zero neon tint).
        Colors { bar: m(0x17181b, 0.04), field: m(0x202227, 0.05), text: 0xf0f2f5, dim: 0x9aa0ac, hover: m(0x2a2d34, 0.06), page: m(0x141518, 0.03) }
    } else {
        // Clean Brave Desktop light mode.
        Colors { bar: m(0xdee1e6, 0.04), field: 0xf1f3f4, text: 0x202124, dim: 0x5f6368, hover: 0xffffff, page: 0xf8f9fa }
    }
}
/// Height of the notification card below the toolbar.
const NOTICE: i32 = 66;

struct Fonts { ui: Font, semi: Font, title: Font, hello: Font, big: Font, bold: Font, small: Font, icon: Font, head: Font, tiny: Font }

impl Fonts {
    fn new(d: i32) -> Self {
        let s = |v: i32| v * d / 96;
        Self {
            ui: Font::new(s(13), 400, false),
            semi: Font::new(s(13), 400, false),
            title: Font::new(s(18), 400, false),
            hello: Font::new(s(42), 300, false),
            big: Font::new(s(30), 400, true),
            bold: Font::new(s(14), 400, false),
            small: Font::new(s(12), 400, false),
            icon: Font::new(s(14), 400, true),
            tiny: Font::new(s(10), 400, true),
            head: Font::new(s(26), 350, false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum UpdateState {
    Idle,
    Checking,
    UpToDate(String),
    Error(String),
}

pub struct App {
    hwnd: HWND,
    pub edit: HWND,
    popup: HWND,
    dir: PathBuf,
    private: bool,
    set: Settings,
    marks: Vec<Bookmark>,
    /// The folder open on the Bookmarks page; empty at the top level.
    mark_dir: String,
    /// The bookmark being moved, or whose folder is being renamed, through a dialog.
    mark_for: usize,
    /// The settings row drawn last: its bottom edge and its color. A row that starts right there joins its card.
    last_row: std::cell::Cell<(i32, u32)>,
    history: Vec<Visit>,
    history_dirty: bool,
    saved_session: String,
    save_warned: bool,
    env: Option<Env>,
    env_creating: bool,
    last_death: Option<Instant>,
    tabs: Vec<Tab>,
    active: usize,
    closed: Vec<(String, String)>,
    icons: HashMap<String, Rc<Image>>,
    /// Hosts whose logo has been requested since Levser was opened.
    icons_asked: std::collections::HashSet<String>,
    /// Latest favicon PNG bytes per host, saved when the site is bookmarked.
    fav_bytes: HashMap<String, Vec<u8>>,
    /// List of tab groups (index = group id - 1).
    groups: Vec<store::Group>,
    modals: Vec<Modal>,
    dpi: i32,
    fonts: Fonts,
    pub dark: bool,
    edit_brush: HBRUSH,
    hits: Vec<(RECT, Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    /// What is being pressed, and whether it has been dragged: releasing it is then no longer a click.
    held: RECT,
    dragged: bool,
    /// Where the mouse button went down.
    press_at: (i32, i32),
    /// True when this window was opened via `--new-window` / tab tear-off (shares profile, skips overwriting sesi.json).
    detached: bool,
    /// The address was just copied; the check mark goes away on the next click.
    pub(super) copied: bool,
    tab_w: i32,
    scroll: i32,
    typed: bool,
    shown_url: (u64, String),
    sugg: Vec<Bookmark>,
    sugg_sel: i32,
    /// Search suggestions already received.
    sugg_web: store::WebSuggest,
    sugg_sent: Option<Instant>,
    /// The last text the search engine had no answer for.
    sugg_failed: String,
    minimized: bool,
    page_full: bool,
    user_full: bool,
    windowed: Option<(isize, WINDOWPLACEMENT)>,
    wall: Option<(String, Surface)>,
    painting: Option<std::sync::mpsc::Receiver<Painted>>,
    mem: Vec<(String, u64)>,
    minute: u16,
    content: RECT,
    menu: HWND,
    pop: Option<ui::Pop>,
    pop_closed: Option<(u8, Instant)>,
    anim: HashMap<Hit, f32>,
    /// Switch positions 0..1: ad blocking, bookmarks bar, tab restore, Living Crater, ... + smart dark web.
    tog: [f32; 17],
    /// The cursor is over the compact side tabs, and whether that bar is currently widened.
    side_hot: bool,
    side_open: bool,
    side_scroll: i32,
    /// Width of the "Install in Levser" button in the address box.
    offer_w: i32,
    /// The tab last made sure to be visible in the side bar.
    side_seen: u64,
    place: Option<Place>,
    is_default: bool,
    spin: f32,
    /// Interval of the running animation timer; 0 = off.
    anim_ms: u32,
    section: usize,
    scroll_max: i32,
    thumbs: Vec<Surface>,
    own_thumb: Option<(String, Surface)>,
    /// Memory before dousing, MB saved (once measured), and start time.
    doused: Option<(u64, Option<u64>, Instant)>,
    /// Lava level of the Living Crater, 0 to 4.
    lava: i32,
    /// The bar is shown temporarily in full screen because the cursor touched the top edge.
    peek: bool,
    timers: (bool, bool),
    dls: Vec<dl::Dl>,
    intro: Option<intro::Intro>,
    account: Option<Account>,
    photo: Option<Rc<Image>>,
    login: Option<intro::Login>,
    /// Google refresh token (for sync through Drive), loaded from its encrypted file.
    refresh: Option<String>,
    syncing: Option<std::sync::mpsc::Receiver<sync::SyncMsg>>,
    /// Timestamp of the last data version we know to be on Drive.
    synced_at: u64,
    /// Fingerprint of the synced files at the last push or pull (to detect changes).
    sync_hash: u64,
    /// 0 idle, 1 syncing, 2 finished, 3 failed.
    sync_state: u8,
    /// When the last periodic sync ran. None = run it on the next tick.
    last_sync: Option<Instant>,
    /// The new version on offer, and whether its installer is being downloaded.
    news: Option<update::News>,
    fetching: bool,
    /// Percentage of the installer received.
    fetched: std::sync::Arc<std::sync::atomic::AtomicU8>,
    pub(super) upd_state: UpdateState,
    upd: Option<std::sync::mpsc::Receiver<update::Msg>>,
    asked: Option<Instant>,
    exts: Vec<ext::Ext>,
    ext_pop: Option<ext::ExtPop>,
    /// The extension allowed to capture tab audio in the running engine.
    pub(super) grab: String,
    /// The running engine does not store its web cache on disk.
    pub(super) lean: bool,
    /// Extensions being downloaded.
    ext_busy: Option<String>,
    /// The extension list has been matched with the running engine.
    ext_synced: bool,
    ext_asked: Option<Instant>,
    ext_tx: std::sync::mpsc::Sender<crate::crx::Msg>,
    ext_rx: std::sync::mpsc::Receiver<crate::crx::Msg>,
    tr_tx: std::sync::mpsc::Sender<(u64, String)>,
    tr_rx: std::sync::mpsc::Receiver<(u64, String)>,
    media_tx: std::sync::mpsc::Sender<MediaReply>,
    media_rx: std::sync::mpsc::Receiver<MediaReply>,
    /// What yt-dlp found last, and whether it is still looking.
    found: Vec<crate::media::MediaItem>,
    tool_busy: bool,
    sugg_tx: std::sync::mpsc::Sender<(usize, String, Vec<Bookmark>)>,
    sugg_rx: std::sync::mpsc::Receiver<(usize, String, Vec<Bookmark>)>,
    /// Pre-warmed hidden WebView2 controller ready for instant 0 ms navigation on the next search or tab.
    warm_view: Option<View>,
    warm_creating: bool,
    /// A game is running, or Game Mode was turned on by hand.
    gaming: bool,
    /// The last search in pages that were read: the text, its results, and whether it is still running.
    recall_q: String,
    recall_hits: Vec<crate::recall::Found>,
    recall_busy: bool,
    recall_tx: std::sync::mpsc::Sender<(String, Vec<crate::recall::Found>)>,
    recall_rx: std::sync::mpsc::Receiver<(String, Vec<crate::recall::Found>)>,
    /// Hostnames already pre-resolved into the OS DNS cache during typing.
    dns_warmed: std::collections::HashSet<String>,
}

/// Who an event is for, looked up when it is handled.
#[derive(Clone, Copy)]
enum To {
    Win(HWND),
    /// The window that holds this tab at that moment.
    Tab(u64),
}

impl Ev {
    /// The tab this event is about.
    fn tab(&self) -> Option<u64> {
        use Ev::*;
        Some(match self {
            ViewReady(id, _) | Title(id, _) | Source(id, ..) | Loading(id) | Loaded(id, ..) | Nav(id, ..) | Favicon(id, ..) | Audio(id, _)
            | Download(id, _) | PageFullscreen(id, _) | OpenTab(id, _) | OpenBack(id, _) | Search(id, _) | TrSelection(id, _) | Readable(id, _)
            | First(id) | CloseTab(id) | DlNew(id, _) | Dom(id) | Pip(id, ..) | TrReq(id, _) | MediaFound(id, _) | MediaPage(id, _)
            | MediaProbe(id, ..) | PageText(id, ..) => *id,
            _ => return None,
        })
    }
}

fn enqueue(to: To, ev: Ev) {
    QUEUE.with_borrow_mut(|q| q.push_back((to, ev)));
    let _ = unsafe { PostMessageW(Some(MAIN.get()), WM_DRAIN, WPARAM(0), LPARAM(0)) };
}

/// For events that name their tab, and for those without a window of their own.
pub fn post(ev: Ev) {
    enqueue(To::Win(MAIN.get()), ev);
}

pub fn post_to(hwnd: HWND, ev: Ev) {
    enqueue(To::Win(hwnd), ev);
}

/// For the window that holds this tab.
pub fn post_tab(id: u64, ev: Ev) {
    enqueue(To::Tab(id), ev);
}

pub fn dispatch(hwnd: HWND, ev: Ev) {
    QUEUE.with_borrow_mut(|q| q.push_back((To::Win(hwnd), ev)));
    drain();
}

pub fn drain() {
    loop {
        let modals = APPS.with(|a| {
            let Ok(mut apps) = a.try_borrow_mut() else { return None };
            let (to, ev) = QUEUE.with_borrow_mut(|q| q.pop_front())?;
            let to = match to {
                To::Win(h) => h,
                To::Tab(id) => apps.iter().find(|a| a.index(id).is_some()).map_or(MAIN.get(), |a| a.hwnd),
            };
            let mut list = wins::route(&apps, to, &ev);
            let mut out: Vec<(HWND, Modal)> = Vec::new();
            let Some(last) = list.pop() else {
                if let Ev::ViewReady(_, Ok(c)) = ev {
                    let _ = unsafe { c.Close() }; // its window is gone
                }
                return Some(out);
            };
            let copies: Vec<(usize, Ev)> = list
                .into_iter()
                .filter_map(|i| {
                    Some((i, match &ev {
                        Ev::EnvReady(Ok(e)) => Ev::EnvReady(Ok(e.clone())),
                        Ev::EngineDied => Ev::EngineDied,
                        Ev::SiteMem => Ev::SiteMem,
                        Ev::Ext(ExtEv::Blur(h)) => Ev::Ext(ExtEv::Blur(*h)),
                        _ => return None,
                    }))
                })
                .collect();
            for (i, ev) in copies.into_iter().chain([(last, ev)]) {
                MAIN.set(apps[i].hwnd);
                wins::OTHER_DL.set(apps.iter().enumerate().any(|(j, a)| j != i && a.dl_running()));
                let app = &mut apps[i];
                app.handle(ev);
                // While quitting, messages appear as Windows dialogs because the window is about to close.
                if !app.modals.iter().any(|m| matches!(m, Modal::Destroy | Modal::QuitAll)) {
                    app.flush_modals();
                }
                let hwnd = app.hwnd;
                out.extend(std::mem::take(&mut app.modals).into_iter().map(|m| (hwnd, m)));
                wins::spread(&mut apps, i);
            }
            Some(out)
        });
        let Some(modals) = modals else { return };
        for (hwnd, m) in modals {
            run_modal(hwnd, m);
        }
    }
}

pub fn key_to_cmd(vk: u16) -> Option<Cmd> {
    if VIRTUAL_KEY(vk) == VK_ESCAPE && FULL.with_borrow(|f| f.contains(&unsafe { GetForegroundWindow() })) {
        return Some(Cmd::Unfull);
    }
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    map_key(vk, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU))
}

fn map_key(vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<Cmd> {
    use Cmd::*;
    let v = VIRTUAL_KEY(vk);
    Some(match (ctrl, shift, alt) {
        (true, false, false) => match v {
            VK_T | VK_N => NewTab,
            VK_W | VK_F4 => CloseTab,
            VK_L => FocusUrl,
            VK_K => Palette,
            VK_S => SavePage,
            VK_R => Reload,
            VK_D => Star,
            VK_H => History,
            VK_J => Downloads,
            VK_TAB | VK_NEXT => NextTab,
            VK_PRIOR => PrevTab,
            _ if (0x31..=0x39).contains(&vk) => TabN((vk - 0x31) as usize),
            _ => return None,
        },
        (true, true, false) => match v {
            VK_T => Reopen,
            VK_N => Private,
            VK_B => ToggleBar,
            VK_O => Bookmarks,
            VK_E => Burn,
            VK_M => DarkWeb,
            VK_D => Douse,
            VK_OEM_COMMA => SideTabs,
            VK_TAB => PrevTab,
            _ => return None,
        },
        (false, false, true) => match v {
            VK_LEFT => Back,
            VK_RIGHT => Forward,
            VK_HOME => Home,
            VK_D => FocusUrl,
            VK_P => Pip,
            VK_T => Translate,
            _ => return None,
        },
        (false, false, false) => match v {
            VK_F5 => Reload,
            VK_F6 => FocusUrl,
            VK_F11 => Fullscreen,
            _ => return None,
        },
        _ => return None,
    })
}

impl App {
    pub fn new(hwnd: HWND, edit: HWND, popup: HWND, menu: HWND, dir: PathBuf, private: bool, detached: bool, dpi: u32) -> Self {
        let mut set: Settings = load(&dir, "pengaturan.json").unwrap_or_default();
        set.sleep_secs = set.sleep_secs.clamp(5, 3600);
        set.burn_min = set.burn_min.clamp(1, 240);
        set.engine = set.engine.min(ENGINES.len() - 1);
        engine::ADBLOCK.set(set.adblock);
        engine::STILL.set(set.no_autoplay);
        engine::DARK_WEB.set(set.dark_web);
        let marks = load(&dir, "bookmark.json").unwrap_or_else(|| {
            [("Google", "https://www.google.com/"), ("YouTube", "https://www.youtube.com/"), ("Gmail", "https://mail.google.com/")]
                .map(|(t, u)| Bookmark { url: u.into(), title: t.into(), ..Default::default() })
                .to_vec()
        });
        let tog = [set.adblock, set.bookmark_bar, set.restore, set.live_wall, set.updates, set.side_tabs, set.ram_cache, set.drive_sync, set.bar_home, set.side_slim, set.compact, set.mark_icons, set.no_autoplay, set.dark_web, set.ram_strict, set.game_mode, set.recall].map(|b| b as u8 as f32);
        let (recall_tx, recall_rx) = std::sync::mpsc::channel();
        let (ext_tx, ext_rx) = std::sync::mpsc::channel();
        let (tr_tx, tr_rx) = std::sync::mpsc::channel();
        let (media_tx, media_rx) = std::sync::mpsc::channel();
        let (sugg_tx, sugg_rx) = std::sync::mpsc::channel();
        let mut app = Self {
            hwnd, edit, popup, private, set, marks,
            mark_dir: String::new(),
            mark_for: 0,
            last_row: std::cell::Cell::new((i32::MIN, 0)),
            history: if private { vec![] } else { load(&dir, "riwayat.json").unwrap_or_default() },
            dir,
            history_dirty: false,
            saved_session: String::new(),
            save_warned: false,
            env: None,
            env_creating: false,
            last_death: None,
            tabs: vec![],
            active: 0,
            closed: vec![],
            icons: HashMap::new(),
            icons_asked: Default::default(),
            fav_bytes: HashMap::new(),
            groups: Vec::new(),
            modals: vec![],
            dpi: dpi as i32,
            fonts: Fonts::new(dpi as i32),
            dark: true,
            edit_brush: HBRUSH::default(),
            hits: vec![],
            hover: None,
            pressed: None,
            held: RECT::default(),
            dragged: false,
            press_at: (0, 0),
            detached,
            copied: false,
            tab_w: 1,
            scroll: 0,
            typed: false,
            shown_url: (0, "\0".into()),
            sugg: vec![],
            sugg_sel: -1,
            sugg_web: Default::default(),
            sugg_sent: None,
            sugg_failed: String::new(),
            minimized: false,
            page_full: false,
            user_full: false,
            windowed: None,
            wall: None,
            painting: None,
            mem: vec![],
            minute: 99,
            content: RECT::default(),
            menu,
            pop: None,
            pop_closed: None,
            anim: HashMap::new(),
            tog,
            side_hot: false,
            side_open: false,
            side_scroll: 0,
            offer_w: 0,
            side_seen: 0,
            place: None,
            is_default: false,
            spin: 0.0,
            anim_ms: 0,
            section: 0,
            scroll_max: 0,
            thumbs: vec![],
            own_thumb: None,
            doused: None,
            lava: 0,
            peek: false,
            timers: (false, false),
            dls: vec![],
            intro: None,
            account: None,
            photo: None,
            login: None,
            refresh: None,
            syncing: None,
            synced_at: 0,
            sync_hash: 0,
            sync_state: 0,
            last_sync: None,
            news: None,
            fetching: false,
            fetched: Default::default(),
            upd_state: UpdateState::Idle,
            upd: None,
            asked: None,
            exts: vec![],
            ext_pop: None, grab: String::new(), lean: false,
            ext_busy: None,
            ext_synced: false,
            ext_asked: None,
            ext_tx,
            ext_rx,
            tr_tx,
            tr_rx,
            media_tx,
            media_rx,
            found: Vec::new(),
            tool_busy: false,
            sugg_tx,
            sugg_rx,
            warm_view: None,
            warm_creating: false,
            gaming: false,
            recall_q: String::new(),
            recall_hits: vec![],
            recall_busy: false,
            recall_tx,
            recall_rx,
            dns_warmed: Default::default(),
        };
        lang::set(app.set.lang);
        engine::set_translate_cfg(&app.set.tr_lang, app.set.tr_quick);
        app.load_dls();
        // Another window of this process means the web engine is already running with these extensions.
        app.load_exts(!detached);
        app.load_icons();
        app.load_account();
        app.load_sync();
        if !detached {
            app.start_sync();
        }
        app.mem = engine::memory_report(None);
        app.set_edit_font();
        app.apply_mode();
        app
    }

    pub fn start(&mut self, url: Option<String>) {
        let sess = if self.private || self.detached {
            None
        } else {
            let desk = desk::begin(&self.dir, self.set.restore);
            self.place = desk.as_ref().and_then(|d| d.place);
            desk.map(|d| d.tabs).or_else(|| if self.set.restore { load(&self.dir, "sesi.json") } else { None })
        };
        self.start_with(sess, url);
        // Pre-warm WebView2 & spare controller right after the first Win32 frame paints (~80 ms).
        unsafe { SetTimer(Some(self.hwnd), 7, 80, None) };
    }

    /// Add the tabs of a saved session after the ones that are already open.
    fn add_session(&mut self, s: Session) {
        let old = self.tabs.len();
        for t in &s.tabs {
            let i = self.add_tab(&t.url, &t.title);
            self.tabs[i].pinned = t.pinned;
            self.tabs[i].group = if t.group as usize <= s.groups.len() { t.group } else { 0 };
        }
        self.groups = s.groups;
        self.active = (old + s.active).min(self.tabs.len().saturating_sub(1));
    }

    /// Replace everything in this window with the tabs of a desk.
    fn use_session(&mut self, s: Session) {
        self.close_pop();
        self.hide_suggest();
        if self.user_full {
            self.set_full(false);
        }
        self.dl_guard(None);
        let old = self.tabs.len();
        self.add_session(s);
        if self.tabs.len() == old {
            self.add_tab("levser://home", "");
            self.active = old;
        }
        self.tabs.drain(..old);
        self.active -= old;
        self.pressed = None;
        self.dragged = false;
        self.hover = None;
        self.hits.clear();
        self.activate(self.active);
        self.drive();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn start_with(&mut self, sess: Option<Session>, url: Option<String>) {
        if let Some(s) = sess {
            self.add_session(s);
        }
        if let Some(u) = url {
            self.add_tab(&store::resolve_with_custom(&u, self.set.engine, &self.set.custom_engine), "");
            self.active = self.tabs.len() - 1;
        }
        if self.tabs.is_empty() {
            let own = self.ext_newtab().filter(|_| self.set.welcomed);
            self.add_tab(own.as_deref().unwrap_or("levser://home"), "");
        }
        self.activate(self.active);
        if !self.private && !self.detached && !self.set.welcomed {
            self.intro_start();
        }
        self.sync();
        self.drive();
    }

    /// Background warmup: boots WebView2 environment off the critical path, then pre-creates 1 spare hidden `View`
    /// so the very first search or new-tab navigation starts in <2 ms instead of waiting ~700 ms.
    fn warm_step(&mut self) {
        let _ = unsafe { KillTimer(Some(self.hwnd), 7) };
        if self.minimized || self.intro.is_some() || self.gaming && self.env.is_some() {
            return;
        }
        if self.env.is_none() {
            if !self.env_creating {
                self.env_creating = true;
                if let Err(e) = self.start_env() {
                    self.env_failed(&e);
                }
            }
            return;
        }
        if !self.private && self.warm_view.is_none() && !self.warm_creating {
            if let Some(env) = &self.env {
                if engine::create_view(env, self.hwnd, engine::WARM_ID, false).is_ok() {
                    self.warm_creating = true;
                }
            }
        }
    }

    /// Speculatively warm the OS DNS cache for `host` while the user is typing a search or URL.
    fn warm_dns(&mut self, host: &str) {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() || !h.contains('.') || h.contains(char::is_whitespace) {
            return;
        }
        if self.dns_warmed.len() >= 128 {
            self.dns_warmed.clear();
        }
        if self.dns_warmed.insert(h.clone()) {
            std::thread::spawn(move || {
                use std::net::ToSocketAddrs;
                let _ = (h.as_str(), 443).to_socket_addrs();
            });
        }
    }

    fn s(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }
    fn col(&self) -> Colors {
        colors(self.set.accent, self.dark, self.black())
    }
    fn black(&self) -> bool {
        self.set.mode == 3
    }
    /// Apply the dark or light theme according to the settings or Windows.
    fn apply_mode(&mut self) {
        self.dark = match self.set.mode {
            1 | 3 => true,
            2 => false,
            _ => crate::system_dark(),
        };
        unsafe {
            let brush = CreateSolidBrush(cr(self.col().field));
            let old = std::mem::replace(&mut self.edit_brush, brush);
            EDIT_COLORS.set((cr(self.col().text), cr(self.col().field), self.edit_brush));
            let _ = DeleteObject(old.into());
            engine::LOOK.set((self.dark, self.col().page));
            crate::inspeksi::colors(self.dark, self.col().bar, self.col().text);
            for v in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
                v.scheme();
            }
            self.sync_translate_cfg();
            crate::frame_mode(self.hwnd, self.dark, self.col().bar);
            crate::menu_mode(self.dark);
            let _ = SetWindowTheme(self.edit, if self.dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, None);
            let _ = InvalidateRect(Some(self.edit), None, true);
        }
    }
    /// Memory of all processes, in MB.
    fn mem_total(&self) -> u64 {
        self.mem.iter().map(|m| m.1).sum::<u64>() / 1_048_576
    }
    /// Memory use relative to the limit, 0 to 1.
    fn heat(&self) -> f32 {
        let limit = if self.set.mem_limit == 0 { 800 } else { self.set.mem_limit };
        (self.mem_total() as f32 / limit as f32).clamp(0.0, 1.0)
    }
    /// Add a site to the list that is never put to sleep.
    fn keep_awake(&mut self, text: &str) {
        if let Some(d) = store::site_of(text) {
            if !self.set.awake.contains(&d) && self.set.awake.len() < ui::AWAKE_MAX {
                self.set.awake.push(d);
            }
        }
    }
    fn sleepable(&self) -> usize {
        self.tabs.iter().filter(|t| t.can_sleep(&self.set.awake)).count()
    }
    /// What is on the tab bar at a point: 0 = not the tab bar, 1 = empty (for moving the window), 2 = the maximize
    /// button, 3 = another button.
    pub fn strip_at(&self, x: i32, y: i32) -> u8 {
        // In full screen the window is not moved or resized; every click belongs to the application.
        if self.full() || y >= self.s(if self.set.side_tabs { 48 } else { 40 }) - self.trim() {
            return 0;
        }
        match self.find(x, y) {
            None => 1,
            Some(Hit::Max) => 2,
            Some(_) => 3,
        }
    }
    fn set_edit_font(&self) {
        unsafe {
            SendMessageW(self.edit, WM_SETFONT, Some(WPARAM(self.fonts.bold.0 .0 as usize)), Some(LPARAM(1)));
        }
    }
    fn index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }
    fn cur(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    fn full(&self) -> bool {
        self.page_full || self.user_full
    }
    /// The toolbar is hidden: full screen without peeking, or during the welcome screens.
    fn bar_hidden(&self) -> bool {
        self.intro.is_some() || self.full() && !self.peek
    }
    fn chrome_h(&self) -> i32 {
        if self.bar_hidden() {
            0
        } else {
            self.base_h() + if self.bar_on() { self.s(if self.set.compact { 29 } else { 32 }) } else { 0 } + if self.news.is_some() { self.s(NOTICE) } else { 0 }
        }
    }

    /// Apply the autoplay choice to every tab, starting with the next page.
    fn sync_still(&self) {
        engine::STILL.set(self.set.no_autoplay);
        self.tabs.iter().filter_map(|t| t.view.as_ref()).for_each(|v| v.still_script());
    }

    fn sync_translate_cfg(&self) {
        engine::set_translate_cfg(&self.set.tr_lang, self.set.tr_quick);
        for v in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
            v.translate_cfg();
        }
    }

    fn bar_on(&self) -> bool {
        self.set.bookmark_bar && !self.marks.is_empty() && (!self.set.bar_home || self.tabs[self.active].page == Page::Home)
    }

    /// With vertical tabs, the toolbar moves up into the place of the tab bar.
    fn lift(&self) -> i32 {
        if self.set.side_tabs { self.s(40) } else { 0 }
    }
    /// How much is trimmed above the toolbar in compact mode.
    fn trim(&self) -> i32 {
        match (self.set.compact, self.set.side_tabs) {
            (false, _) => 0,
            (true, false) => self.s(9),
            (true, true) => self.s(2),
        }
    }
    /// Top edge of the toolbar buttons.
    fn tool_y(&self) -> i32 {
        self.s(47) - self.lift() - self.trim()
    }
    /// Height of the tab bar and toolbar, without the bookmarks bar.
    fn base_h(&self) -> i32 {
        self.tool_y() + self.s(if self.set.compact { 38 } else { 41 })
    }
    /// Width of the side tab bar. In narrow windows only its icons.
    fn side_w(&self, w: i32) -> i32 {
        match self.set.side_tabs && !self.bar_hidden() {
            false => 0,
            true if self.set.side_slim || w < self.s(760) => self.s(60),
            true => self.s(224),
        }
    }

    /// The cursor entered or left the compact side tabs. Delayed briefly to avoid flicker.
    fn side_hover(&mut self, on: bool) {
        let on = on && self.set.side_slim && self.set.side_tabs;
        if on != self.side_hot {
            self.side_hot = on;
            unsafe { SetTimer(Some(self.hwnd), 5, if on { 140 } else { 260 }, None) };
        }
    }

    /// Window position from the last session.
    pub fn saved_place(&mut self) -> Option<Place> {
        // The place in an open desk goes first; see `start`.
        self.place = self.place.or_else(|| load(&self.dir, "jendela.json"));
        self.place
    }
    fn place_now(&self) -> Option<Place> {
        let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // In full screen, the position from before it is the one remembered.
        match &self.windowed {
            Some((_, w)) => wp = *w,
            None if unsafe { GetWindowPlacement(self.hwnd, &mut wp) }.is_err() => return None,
            None => {}
        }
        let show = SHOW_WINDOW_CMD(wp.showCmd as i32);
        let big = show == SW_SHOWMAXIMIZED || show == SW_SHOWMINIMIZED && wp.flags.contains(WPF_RESTORETOMAXIMIZED);
        let r = wp.rcNormalPosition;
        Some(Place(r.left, r.top, r.right, r.bottom, big))
    }
    fn save_place(&mut self) {
        let p = self.place_now();
        if p.is_some() && p != self.place && Self::store(&self.dir, &mut self.save_warned, &mut self.modals, "jendela.json", &p) {
            self.place = p;
        }
    }

    // ---- tabs ----

    fn add_tab(&mut self, url: &str, title: &str) -> usize {
        let internal = url.starts_with("levser://") || url.starts_with("madify://");
        let id = NEXT_ID.replace(NEXT_ID.get() + 1);
        let blank = self.ext_newtab().filter(|u| u == url).unwrap_or_default();
        let title = if blank.is_empty() { title } else { tr("Tab baru") };
        self.tabs.push(Tab {
            id, blank, opener: 0, readable: false, media: Vec::new(), media_wait: 0, grab: 0, blob: false,
            page: if internal { Page::from_url(url) } else { Page::Web },
            url: if internal { String::new() } else { url.into() },
            title: if internal { String::new() } else if title.is_empty() { host_of(url).into() } else { title.into() },
            icon: self.icons.get(host_of(url)).cloned(),
            view: None, creating: false, shown: false, err: None, loading: false, back: false, fwd: false,
            audio: false, muted: false, downloads: 0, seen: Instant::now(), pip: false, burn: None, look: 0, pinned: false, group: 0,
            translated: false, translating: false, tidy: 0, tidied: None,
        });
        self.tabs.len() - 1
    }

    fn activate(&mut self, i: usize) {
        let i = i.min(self.tabs.len() - 1);
        self.cur().seen = Instant::now();
        self.active = i;
        if self.tabs[i].group != 0 {
            if let Some(g) = self.groups.get_mut(self.tabs[i].group as usize - 1) {
                g.collapsed = false;
            }
        }
        self.scroll = 0;
        self.typed = false;
        self.page_full = false;
        self.hide_suggest();
        self.cur().seen = Instant::now();
        self.entered_page();
        self.focus_content();
    }

    fn entered_page(&mut self) {
        match self.cur().page {
            Page::Web => self.ensure_view(self.active),
            Page::Memory => {
                self.mem = engine::memory_report(self.env.as_ref());
                engine::ask_site_memory(self.env.as_ref());
            }
            _ => {}
        }
    }

    fn focus_content(&mut self) {
        self.sync();
        if wins::hold_focus(self.hwnd) {
            return;
        }
        match (self.cur().page, &self.tabs[self.active].view) {
            (Page::Web, Some(v)) => v.focus(),
            (Page::Home, _) => self.focus_url(),
            _ => unsafe {
                let _ = SetFocus(Some(self.hwnd));
            },
        }
    }

    fn focus_url(&mut self) {
        unsafe {
            let _ = SetFocus(Some(self.edit));
            SendMessageW(self.edit, 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    fn ensure_view(&mut self, i: usize) {
        if self.tabs[i].view.is_some() || self.tabs[i].creating {
            return;
        }
        // Instant hot-path: claim our pre-warmed spare `View` in 0 ms for normal tabs!
        if !self.private && self.tabs[i].burn.is_none() {
            if let Some(v) = self.warm_view.take() {
                let web = self.web_rect();
                let id = self.tabs[i].id;
                v.rebind(id);
                crate::inspeksi::watch(v.process());
                if !self.set.downloads.is_empty() {
                    v.download_dir(&self.set.downloads);
                }
                v.bounds(web);
                let t = &mut self.tabs[i];
                v.mute(t.muted);
                let url = t.url.clone();
                t.creating = false;
                t.shown = false;
                t.loading = true;
                t.view = Some(v);
                if !std::mem::replace(&mut self.ext_synced, true) || self.has_stale() {
                    self.sync_exts();
                }
                self.arm_scripts();
                if let Some(v) = &self.tabs[i].view {
                    v.first(id, &url);
                }
                // Replenish the spare view quietly in the background after navigation kicks off.
                unsafe { SetTimer(Some(self.hwnd), 7, 220, None) };
                return;
            }
        }
        self.tabs[i].creating = true;
        self.tabs[i].loading = true;
        if let Some(env) = &self.env {
            if let Err(e) = engine::create_view(env, self.hwnd, self.tabs[i].id, self.private || self.tabs[i].burn.is_some()) {
                self.view_failed(i, &e);
            }
        } else if !self.env_creating {
            self.env_creating = true;
            if let Err(e) = self.start_env() {
                self.env_failed(&e);
            }
        }
    }

    /// Stop the web engine and start it again so that the DNS choice is used. Other tabs load when opened.
    fn restart_engine(&mut self) {
        if self.dl_running() || wins::OTHER_DL.get() {
            self.modals.push(Modal::Msg(tr("Tunggu unduhan selesai dulu, lalu coba lagi.").into()));
            return;
        }
        let pid = self.tabs.iter().filter_map(|t| t.view.as_ref()).chain(&self.warm_view).next().map_or(0, |v| v.process());
        self.drop_engine();
        wins::share(wins::ENGINE); // it only stops once every window lets go of it
        // New settings are refused while the old engine process is still alive.
        self.ext_job(move || {
            engine::wait_exit(pid, 5000);
            Some(crate::crx::Msg::EngineOff)
        });
    }

    /// Close every page of this window and wait for a new web engine.
    fn drop_engine(&mut self) {
        self.dl_guard(None);
        for t in &mut self.tabs {
            t.view = None;
            t.downloads = 0;
            t.creating = false;
            t.shown = false;
            t.loading = false;
            t.audio = false;
        }
        self.ext_pop = None;
        self.ext_synced = false;
        self.warm_view = None;
        self.warm_creating = false;
        self.page_full = false;
        self.env = None;
        self.env_creating = true;
    }

    pub(super) fn engine_off(&mut self) {
        if let Err(e) = self.start_env() {
            self.env_failed(&e);
        } else if !self.private && (self.grab != self.want_grab() || self.lean != self.set.ram_cache) {
            self.modals.push(Modal::Msg(tr("Setelan mesin web belum berlaku karena jendela privat masih terbuka. Tutup jendela privat, lalu buka ulang Levser.").into()));
        }
    }

    /// Start the web engine. Private and normal windows share one engine, and WebView2 hangs without an error when
    /// their settings differ. So the old permissions stay in use for as long as that engine is alive.
    fn start_env(&mut self) -> windows::core::Result<()> {
        let used = load::<(String, bool)>(&self.dir, "setelan-mesin.json").unwrap_or_default();
        let want = if self.private || engine::running(&self.dir) { used.clone() } else { (self.want_grab(), self.set.ram_cache) };
        (self.grab, self.lean) = want.clone();
        if want != used {
            Self::store(&self.dir, &mut self.save_warned, &mut self.modals, "setelan-mesin.json", &want);
        }
        engine::create_env(&self.dir, &self.dns_url(), &self.grab, self.lean)
    }

    // ---- updates ----

    /// Run update work on another thread; the result arrives through WM_UPDATE.
    fn update_job(&mut self, f: impl FnOnce() -> Option<update::Msg> + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.upd = Some(rx);
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            if let Some(m) = f() {
                let _ = tx.send(m);
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_UPDATE, WPARAM(0), LPARAM(0)) };
            }
        });
    }

    /// Ask for a new version shortly after opening, then every six hours.
    fn ask_update(&mut self) {
        let due = self.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(6 * 3600));
        // The Store version is updated by the Microsoft Store.
        if self.private || !self.set.updates || !due || self.fetching || crate::store::package().is_some() {
            return;
        }
        self.asked = Some(Instant::now());
        if let Some((api, trusted)) = update::source() {
            self.update_job(move || update::check(&api, &trusted).map(update::Msg::News));
        }
    }

    /// Manual check triggered by the user from Settings or Ctrl+K Command Palette.
    pub(super) fn check_update_now(&mut self) {
        if self.fetching || matches!(self.upd_state, UpdateState::Checking) || crate::store::package().is_some() {
            return;
        }
        self.asked = Some(Instant::now());
        if let Some((api, trusted)) = update::source() {
            self.upd_state = UpdateState::Checking;
            self.update_job(move || Some(update::check_manual(&api, &trusted)));
        } else {
            self.upd_state = UpdateState::Error("Update repository not configured".into());
        }
    }

    fn upgrade(&mut self) {
        let (Some(n), false) = (self.news.clone(), self.fetching) else { return };
        if self.dl_running() || wins::OTHER_DL.get() {
            self.modals.push(Modal::Msg(tr("Tunggu unduhan selesai dulu, lalu coba lagi.").into()));
            return;
        }
        let Some((api, trusted)) = update::source() else { return };
        self.fetching = true;
        self.upd_state = UpdateState::Idle;
        self.fetched.store(0, std::sync::atomic::Ordering::Relaxed);
        let (dir, part, hwnd) = (std::env::temp_dir().join("Levser-Update"), self.fetched.clone(), self.hwnd.0 as isize);
        self.update_job(move || {
            Some(update::get(&api, &trusted, &n, &dir, &update::WAITS, |p| {
                part.store(p, std::sync::atomic::Ordering::Relaxed);
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_UPDATE, WPARAM(0), LPARAM(0)) }; // paint it
            }))
        });
    }

    /// "Downloading… 42%"
    pub(super) fn fetch_label(&self) -> String {
        match self.fetched.load(std::sync::atomic::Ordering::Relaxed) {
            0 => tr("Mengunduh…").into(),
            p => format!("{} {p}%", tr("Mengunduh…")),
        }
    }

    /// The installer waits for Levser to close, replaces this exe, then opens it again.
    fn install_update(&mut self, setup: PathBuf) {
        let r = std::env::current_exe().and_then(|e| std::process::Command::new(setup).arg("--update").arg(e).spawn());
        match r {
            Ok(_) => self.modals.push(Modal::QuitAll),
            Err(e) => self.update_failed(e.to_string()),
        }
    }

    fn update_failed(&mut self, e: String) {
        self.upd_state = UpdateState::Error(e.clone());
        self.modals.push(Modal::Msg(format!("{}\n\n{e}", tr("Pembaruan gagal. Coba lagi nanti."))));
    }

    /// Ask the private windows and other profiles to close, then install.
    fn close_others(&mut self, setup: PathBuf) {
        self.fetching = true;
        self.update_job(move || {
            wins::ask_others_to_close();
            let end = Instant::now() + Duration::from_secs(15);
            while wins::others_open() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(150));
            }
            Some(update::Msg::Closed(!wins::others_open(), setup))
        });
    }

    fn update_msg(&mut self) {
        let Some(m) = self.upd.as_ref().and_then(|r| r.try_recv().ok()) else { return };
        match m {
            update::Msg::News(n) => {
                self.upd_state = UpdateState::Idle;
                self.news = Some(n);
            }
            update::Msg::UpToDate(v) => {
                self.fetching = false;
                self.news = None;
                self.upd_state = UpdateState::UpToDate(v);
            }
            update::Msg::CheckFailed(e) => {
                self.upd_state = UpdateState::Error(e);
            }
            update::Msg::Ready(setup) => {
                self.fetching = false;
                if wins::others_open() {
                    self.modals.push(Modal::AskUpdate(setup));
                } else {
                    self.install_update(setup);
                }
            }
            update::Msg::Closed(all, setup) => {
                self.fetching = false;
                if all {
                    self.install_update(setup);
                } else {
                    self.modals.push(Modal::AskUpdate(setup));
                }
            }
            update::Msg::Failed(e) => {
                self.fetching = false;
                self.update_failed(e);
            }
        }
    }

    fn view_failed(&mut self, i: usize, e: &windows::core::Error) {
        self.tabs[i].creating = false;
        self.tabs[i].loading = false;
        self.modals.push(Modal::Msg(format!("{}\n\n{e}", tr("Halaman tidak bisa dibuka."))));
    }

    fn env_failed(&mut self, e: &windows::core::Error) {
        self.env_creating = false;
        for t in &mut self.tabs {
            t.creating = false;
            t.loading = false;
        }
        self.modals.push(Modal::Msg(format!(
            "{}\n\n{e}",
            tr("Mesin web (WebView2 Runtime) tidak bisa dijalankan. Pastikan sudah terpasang dan disk tidak penuh.")
        )));
    }

    fn open_new(&mut self, url: &str) {
        self.open_with(url, None);
    }

    fn open_with(&mut self, url: &str, burn: Option<Instant>) {
        let i = self.add_tab(url, "");
        self.tabs[i].burn = burn;
        // Place it next to the active tab, like other browsers.
        let t = self.tabs.remove(i);
        let at = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        self.tabs.insert(at, t);
        self.activate(at);
    }

    /// Links from the same tab line up in the order they were opened.
    fn open_back(&mut self, from: u64, url: &str) {
        let Some(own) = self.index(from) else { return };
        let i = self.add_tab(url, "");
        let mut t = self.tabs.remove(i);
        (t.burn, t.opener) = (self.tabs[own].burn, from);
        let mut at = own + 1;
        while self.tabs.get(at).is_some_and(|t| t.opener == from) {
            at += 1;
        }
        self.tabs.insert(at, t);
        if at <= self.active {
            self.active += 1;
        }
        self.ensure_view(at);
    }

    fn navigate(&mut self, url: &str) {
        self.typed = false;
        self.hide_suggest();
        self.scroll = 0;
        let low = url.to_ascii_lowercase();
        if low.starts_with("levser://") || low.starts_with("madify://") {
            self.cur().page = Page::from_url(url);
            self.entered_page();
        } else {
            let icon = self.icons.get(host_of(url)).cloned();
            let t = self.cur();
            t.page = Page::Web;
            t.url = url.into();
            t.title = host_of(url).into();
            t.icon = icon;
            t.loading = true;
            t.err = None;
            match &t.view {
                Some(v) => {
                    if !v.go(url) {
                        t.loading = false;
                        self.modals.push(Modal::Msg(format!("{}\n{url}", tr("Alamat tidak valid:"))));
                    }
                }
                None => self.ensure_view(self.active),
            }
        }
        self.focus_content();
    }

    fn open_page(&mut self, p: Page) {
        let url = p.info().map_or("levser://home", |x| x.1);
        if let Some(i) = self.tabs.iter().position(|t| t.page == p) {
            self.activate(i);
        } else if self.cur().page == Page::Home && self.cur().view.is_none() && self.cur().burn.is_none() {
            self.navigate(url);
        } else {
            self.open_new(url);
        }
    }

    /// The same button closes its page again when it is showing.
    fn toggle_page(&mut self, p: Page) {
        if self.cur().page == p && self.tabs.len() > 1 {
            self.close(self.active, false);
        } else {
            self.open_page(p);
        }
    }

    fn close(&mut self, i: usize, force: bool) {
        if !force && self.dl_busy(Some(self.tabs[i].id)) {
            self.modals.push(Modal::ConfirmClose(self.tabs[i].id));
            return;
        }
        if self.tabs.len() == 1 {
            self.quit();
            return;
        }
        self.dl_guard(Some(self.tabs[i].id));
        let t = self.tabs.remove(i);
        if t.page == Page::Web && t.burn.is_none() {
            self.closed.push((t.url.clone(), t.title.clone()));
            if self.closed.len() > 25 {
                self.closed.remove(0);
            }
        }
        drop(t);
        if i == self.active {
            self.active = i.min(self.tabs.len() - 1);
            self.activate(self.active);
        } else if i < self.active {
            self.active -= 1;
        }
    }

    /// Run a media lookup in the background; its answer arrives as `Ev::MediaMsg`.
    fn media_probe(&self, id: u64, of: String, look: impl FnOnce() -> Vec<crate::media::MediaItem> + Send + 'static) {
        let (tx, hwnd) = (self.media_tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = tx.send((id, of, look()));
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_MEDIA, WPARAM(0), LPARAM(0)) };
        });
    }

    /// Start with a pasted link: a file is downloaded, a page is opened and searched.
    fn grab(&mut self, text: &str) {
        let Some(url) = crate::media::find_link(text) else {
            return self.modals.push(Modal::Msg(tr("Itu bukan tautan yang lengkap. Salin alamat video atau gambarnya, lalu tempel di sini.").into()));
        };
        if crate::media::in_pieces(&url) {
            return self.ask_tool(&url);
        }
        if let Some(item) = crate::media::direct(&url) {
            return self.handle(Ev::MediaDl(item));
        }
        if self.cur().page != Page::Web || self.cur().url != url {
            // A link pasted in an Ember tab leaves no more traces than the tab itself.
            let burn = self.cur().burn;
            self.open_with(&url, burn);
        }
        self.cur().grab = GRAB_LOOKS;
        unsafe { SetTimer(Some(self.hwnd), 8, 700, None) };
    }

    /// Ask yt-dlp about an address. It has to be fetched first, with the user's consent.
    fn ask_tool(&mut self, url: &str) {
        if self.tool_busy {
            return;
        }
        if crate::media::in_pieces(url) && !crate::media::one_video(url) {
            self.modals.push(Modal::Msg(tr("Ini bukan tautan ke satu video. Buka videonya dulu, atau tempel tautannya.").into()));
        } else if crate::ytdlp::find().is_some() {
            self.run_tool(url.into(), false);
        } else {
            self.modals.push(Modal::AskTool(url.into()));
        }
    }

    fn run_tool(&mut self, url: String, fetch: bool) {
        self.tool_busy = true;
        let (tx, hwnd) = (self.media_tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let r = if fetch { crate::ytdlp::install() } else { Ok(()) }.and_then(|_| crate::ytdlp::read(&url));
            let _ = tx.send(match r {
                Ok(items) => (TOOL_ID, String::new(), items),
                Err(e) => (TOOL_ID, e, Vec::new()),
            });
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_MEDIA, WPARAM(0), LPARAM(0)) };
        });
    }

    /// Open the media menu once every answer is in, if the user is still on that tab.
    fn media_ready(&mut self, id: u64) {
        let t = &mut self.tabs[self.active];
        if t.id == id && t.media_wait == 0 && t.page == Page::Web {
            let named = t.media.iter().any(|m| m.kind != crate::media::Kind::Image);
            let pasted = t.grab > 0;
            if pasted {
                // Pictures are there long before a video is, so they have to wait for it a little.
                let found = named || (t.blob || !t.media.is_empty()) && t.grab < GRAB_LOOKS - 6;
                if !found && t.grab > 1 {
                    return;
                }
                t.grab = 0;
            }
            if !named && (t.blob || pasted && t.media.is_empty()) {
                let url = t.url.clone();
                return self.ask_tool(&url);
            }
            self.modals.push(if t.media.is_empty() {
                Modal::Msg(tr("Tidak ada media yang terdeteksi di halaman ini.").into())
            } else {
                Modal::MediaMenu
            });
        }
    }

    fn quit(&mut self) {
        if self.dl_busy(None) {
            self.modals.push(Modal::ConfirmQuit);
        } else {
            self.handle(Ev::ForceQuit);
        }
    }

    // ---- storage ----

    fn store<T: serde::Serialize + ?Sized>(dir: &std::path::Path, warned: &mut bool, modals: &mut Vec<Modal>, name: &str, v: &T) -> bool {
        let ok = store::save(dir, name, v);
        if !ok && !*warned {
            *warned = true;
            modals.push(Modal::Msg(tr("Data Levser gagal disimpan. Periksa ruang kosong di disk.").into()));
        }
        ok
    }
    fn save_settings(&mut self) {
        wins::share(wins::SETTINGS);
        if !self.private {
            Self::store(&self.dir, &mut self.save_warned, &mut self.modals, "pengaturan.json", &self.set);
        }
    }
    fn save_marks(&mut self) {
        wins::share(wins::MARKS);
        if !self.private {
            Self::store(&self.dir, &mut self.save_warned, &mut self.modals, "bookmark.json", &self.marks);
        }
    }
    /// Rearrange the tabs: pinned ones to the left, then grouped by color, with the rest following. Drops empty
    /// groups and renumbers the ids by order of appearance.
    fn regroup(&mut self) {
        let mut map = [0u8; 256];
        let mut newg: Vec<store::Group> = Vec::new();
        for t in &self.tabs {
            let g = t.group as usize;
            if g != 0 && map[g] == 0 {
                if let Some(info) = self.groups.get(g - 1) {
                    newg.push(info.clone());
                    map[g] = newg.len() as u8;
                }
            }
        }
        for t in &mut self.tabs {
            if t.group != 0 {
                t.group = map[t.group as usize];
            }
        }
        self.groups = newg;
    }

    fn reorder(&mut self) {
        self.regroup();
        let aid = self.tabs[self.active].id;
        let mut order: Vec<usize> = (0..self.tabs.len()).collect();
        // A group gathers where its first tab is; tabs without a group keep their order.
        let first = |g: u8| self.tabs.iter().position(|t| t.group == g).unwrap_or(0);
        order.sort_by_key(|&i| (!self.tabs[i].pinned, if self.tabs[i].group == 0 { i } else { first(self.tabs[i].group) }));
        if order.iter().enumerate().all(|(n, &i)| n == i) {
            return;
        }
        let mut old: Vec<Option<Tab>> = self.tabs.drain(..).map(Some).collect();
        self.tabs = order.into_iter().map(|i| old[i].take().unwrap()).collect();
        self.active = self.index(aid).unwrap_or(0);
    }

    fn save_all(&mut self) {
        if self.private {
            return;
        }
        if self.history_dirty {
            self.history_dirty =
                !Self::store(&self.dir, &mut self.save_warned, &mut self.modals, "riwayat.json", &self.history);
        }
        // Detached secondary windows share bookmarks & history, but never clobber the main window's session or placement.
        if self.detached {
            return;
        }
        self.save_place();
        let s = self.session();
        let raw = serde_json::to_string(&s).unwrap_or_default();
        if raw != self.saved_session
            && Self::store(&self.dir, &mut self.save_warned, &mut self.modals, "sesi.json", &s)
        {
            self.saved_session = raw;
        }
    }

    /// The tabs of this window for saving. Ember tabs are never written to disk.
    fn session(&self) -> Session {
        Session {
            tabs: self
                .tabs
                .iter()
                .filter(|t| t.burn.is_none())
                .map(|t| store::SavedTab {
                    url: t.page.info().map_or(t.url.clone(), |p| p.1.into()),
                    title: t.title.clone(),
                    pinned: t.pinned,
                    group: t.group,
                })
                .collect(),
            active: self.tabs[..self.active].iter().filter(|t| t.burn.is_none()).count(),
            groups: self.groups.clone(),
        }
    }

    /// Load the saved bookmark logos, then fetch missing or outdated ones from their sites.
    pub(super) fn load_icons(&mut self) {
        if self.private {
            return;
        }
        self.read_icons();
        let mut want: Vec<String> = Vec::new();
        for b in self.marks.iter().filter(|b| b.url.starts_with("http")) {
            let host = host_of(&b.url);
            if icon::stale(&self.dir, host) && self.icons_asked.insert(host.to_string()) {
                want.push(b.url.clone());
            }
        }
        if want.is_empty() {
            return;
        }
        let (dir, tx, hwnd) = (self.dir.clone(), self.ext_tx.clone(), self.hwnd.0 as isize);
        let next = std::sync::Arc::new((want, std::sync::atomic::AtomicUsize::new(0)));
        for _ in 0..next.0.len().min(3) {
            let (dir, tx, next) = (dir.clone(), tx.clone(), next.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1)); // the first page goes first
                while let Some(url) = next.0.get(next.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    if icon::fetch(&dir, url) && tx.send(crate::crx::Msg::Icon(host_of(url).to_string())).is_ok() {
                        let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_EXT, WPARAM(0), LPARAM(0)) };
                    }
                }
            });
        }
    }

    pub(super) fn read_icons(&mut self) {
        let hosts: std::collections::HashSet<String> = self.marks.iter().map(|b| host_of(&b.url).to_string()).collect();
        for h in hosts {
            if !self.icons.contains_key(&h) {
                if let Some(img) = std::fs::read(store::icon_file(&self.dir, &h)).ok().and_then(|b| Image::from_bytes(&b)) {
                    self.icons.insert(h, Rc::new(img));
                }
            }
        }
    }

    /// The history changed: save it later, and show it in the other windows.
    fn touch_history(&mut self) {
        self.history_dirty = true;
        wins::share(wins::HISTORY);
    }

    fn visit(&mut self, i: usize) {
        let t = &self.tabs[i];
        if self.private || t.burn.is_some() || !t.url.starts_with("http") {
            return;
        }
        if self.history.last().is_some_and(|v| v.url == t.url) {
            return;
        }
        self.history.push(Visit { url: t.url.clone(), title: t.title.clone(), time: now() });
        if self.history.len() > HISTORY_MAX {
            let n = self.history.len() - HISTORY_MAX;
            self.history.drain(..n);
        }
        self.touch_history();
    }

    // ---- events ----

    fn handle(&mut self, ev: Ev) {
        let is_anim = matches!(ev, Ev::Anim);
        let mut paint = true;
        match ev {
            Ev::EnvReady(Ok(env)) => {
                self.env_creating = false;
                self.env = Some(env);
                for i in 0..self.tabs.len() {
                    if std::mem::take(&mut self.tabs[i].creating) {
                        self.ensure_view(i);
                    }
                }
                if !self.private && self.warm_view.is_none() && !self.warm_creating {
                    unsafe { SetTimer(Some(self.hwnd), 7, 100, None) };
                }
            }
            Ev::EnvReady(Err(e)) => self.env_failed(&e),
            Ev::ViewReady(id, r) => self.view_ready(id, r),
            Ev::EngineDied => {
                if self.env.take().is_some() {
                    self.ext_pop = None;
                    self.ext_synced = false;
                    self.warm_view = None;
                    self.warm_creating = false;
                    for t in &mut self.tabs {
                        t.view = None;
                        t.creating = false;
                        t.shown = false;
                        t.loading = false;
                        t.downloads = 0;
                        t.audio = false;
                        t.translated = false;
                        t.translating = false;
                    }
                    self.page_full = false;
                    let again = self.last_death.is_some_and(|d| d.elapsed() < Duration::from_secs(20));
                    self.last_death = Some(Instant::now());
                    if again {
                        self.cur().page = Page::Home;
                        self.modals.push(Modal::Msg(tr("Mesin web berhenti berulang kali. Tab dikembalikan ke home page.").into()));
                    } else {
                        self.entered_page();
                    }
                }
            }
            Ev::Title(id, t) => {
                if let Some(i) = self.index(id) {
                    let url = self.tabs[i].url.clone();
                    let burn = self.tabs[i].burn.is_some();
                    if let Some(v) = self.history.iter_mut().rev().take(20).find(|v| !burn && v.url == url) {
                        v.title = t.clone();
                        self.history_dirty = true;
                        wins::share(wins::HISTORY);
                    }
                    self.tabs[i].title = t;
                }
            }
            Ev::Source(id, url, new_doc) => {
                if let Some(i) = self.index(id) {
                    if host_of(&url) != host_of(&self.tabs[i].url) {
                        self.tabs[i].icon = self.icons.get(host_of(&url)).cloned();
                    }
                    // Sites such as YouTube change pages without reloading.
                    let t = &mut self.tabs[i];
                    if !new_doc && t.tidy == 0 && url != t.url && t.tidied.is_none_or(|a| a.elapsed() > Duration::from_secs(60)) {
                        t.tidy = 3;
                    }
                    if self.tabs[i].url != url {
                        self.tabs[i].look = 0;
                    }
                    self.tabs[i].url = url;
                    if !new_doc {
                        self.visit(i);
                    }
                }
            }
            Ev::Loading(id) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].loading = true;
                    self.tabs[i].err = None;
                    self.tabs[i].pip = false;
                    self.tabs[i].readable = false;
                    self.tabs[i].forget_media();
                }
            }
            Ev::First(id) => {
                if let Some(t) = self.index(id).map(|i| &self.tabs[i]) {
                    if let Some(v) = &t.view {
                        v.go(&t.url);
                    }
                }
            }
            Ev::Loaded(engine::POP_ID, ..) => self.ext_loaded(),
            Ev::Loaded(id, ok, code) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].loading = false;
                    self.tabs[i].err = if ok { None } else { engine::why_failed(code) };
                    if ok {
                        self.tabs[i].tidy = 2;
                        self.visit(i);
                        if let Some(v) = self.tabs[i].view.as_ref().filter(|_| self.tabs[i].url.starts_with("http")) {
                            v.ask_readable(id);
                        }
                    }
                }
            }
            Ev::Nav(id, b, f) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].back = b;
                    self.tabs[i].fwd = f;
                }
            }
            Ev::Favicon(id, img, bytes) => {
                if let Some(i) = self.index(id) {
                    let host = host_of(&self.tabs[i].url).to_string();
                    let img = img.map(Rc::new);
                    let marked = self.marks.iter().any(|b| host_of(&b.url) == host);
                    // A sharper bookmark logo is not replaced by the small one from the page.
                    let sharper = marked && matches!((self.icons.get(&host), &img), (Some(a), Some(b)) if a.size().0 > b.size().0);
                    if let Some(m) = &img {
                        if self.icons.len() > 200 {
                            let marks = &self.marks;
                            self.icons.retain(|h, _| marks.iter().any(|b| host_of(&b.url) == h));
                        }
                        if !sharper {
                            self.icons.insert(host.clone(), m.clone());
                        }
                    }
                    // Save the site's logo so that bookmarks keep it after Levser is reopened.
                    if !self.private && !bytes.is_empty() {
                        if marked && !sharper {
                            let _ = std::fs::write(store::icon_file(&self.dir, &host), &bytes);
                        }
                        if self.fav_bytes.len() > 60 {
                            self.fav_bytes.clear();
                        }
                        self.fav_bytes.insert(host, bytes);
                    }
                    self.tabs[i].icon = img;
                }
            }
            Ev::Audio(id, on) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].audio = on;
                    self.tabs[i].seen = Instant::now();
                }
            }
            Ev::Download(id, d) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].downloads = (self.tabs[i].downloads + d).max(0);
                }
                self.dl_poll();
            }
            Ev::PageFullscreen(id, on) => {
                if self.tabs[self.active].id == id {
                    self.page_full = on;
                }
            }
            Ev::OpenTab(id, u) => {
                // Links from an Ember tab stay in one, with the same time left.
                let burn = self.index(id).and_then(|i| self.tabs[i].burn);
                self.open_with(&u, burn);
            }
            Ev::OpenBack(id, u) => self.open_back(id, &u),
            Ev::Search(id, t) => {
                let u = store::search_with_custom(&t, self.set.engine, &self.set.custom_engine);
                self.handle(Ev::OpenTab(id, u));
            }
            Ev::TrSelection(_id, text) => {
                let target = self.set.tr_lang.clone();
                let (tx, hwnd) = (self.tr_tx.clone(), self.hwnd.0 as isize);
                std::thread::spawn(move || {
                    let msg = match crate::translate::translate_quick(&text, &target, true) {
                        Ok(res) => {
                            let mut out = format!("{} → {}\n\n{}", res.src.to_uppercase(), res.tl.to_uppercase(), res.text);
                            if !res.phonetic.is_empty() {
                                out.push_str(&format!("\n/{}/", res.phonetic));
                            }
                            for d in res.dict.iter().take(2) {
                                out.push_str(&format!("\n\n[{}] {}", d.pos, d.terms.join(", ")));
                            }
                            out
                        }
                        Err(_) => tr("Terjemahan gagal.").to_string(),
                    };
                    let _ = tx.send((u64::MAX, msg));
                    let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_TRANSLATE, WPARAM(0), LPARAM(0)) };
                });
                paint = false;
            }
            Ev::PageHtml(title, html) => {
                self.modals.push(Modal::SavePage(title, html));
                paint = false;
            }
            Ev::PageSaved(res) => {
                let m = match res {
                    Ok(p) => trf("Halaman disimpan ke {}", &[&p.display()]),
                    Err(e) => format!("{}\n\n{e}", tr("Halaman gagal disimpan.")),
                };
                self.modals.push(Modal::Msg(m));
            }
            Ev::ToggleDarkWeb => {
                self.set.dark_web = !self.set.dark_web;
                engine::DARK_WEB.set(self.set.dark_web);
                for v in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
                    v.apply_dark_web(self.set.dark_web);
                }
                self.save_settings();
            }
            Ev::Readable(id, yes) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].readable = yes && self.tabs[i].page == Page::Web;
                }
            }
            Ev::UrlCom => match store::dotcom(&self.edit_text()) {
                Some(u) => self.navigate(&u),
                None => self.handle(Ev::UrlEnter),
            },
            Ev::MarkRename(i) => {
                if let Some(t) = self.marks.get(i).map(|m| m.title.clone()) {
                    self.mark_for = i;
                    self.open_name(ui::MARK_NAME, &t);
                }
            }
            Ev::CloseTab(engine::POP_ID) => self.ext_pop = None,
            Ev::CloseTab(id) => {
                if let Some(i) = self.index(id) {
                    self.close(i, false);
                }
            }
            Ev::ForceClose(id) => {
                if let Some(i) = self.index(id) {
                    self.close(i, true);
                }
            }
            Ev::CloseOthers(id) => {
                if let Some(i) = self.index(id) {
                    self.activate(i);
                    // Tabs that are downloading are not closed along with the others.
                    self.tabs.retain(|t| t.id == id || t.downloads > 0);
                    self.active = self.index(id).unwrap_or(0);
                }
            }
            Ev::CloseRight(id) => {
                if let Some(pos) = self.index(id) {
                    let active_id = self.tabs[self.active].id;
                    let mut keep = Vec::with_capacity(self.tabs.len());
                    for (idx, t) in self.tabs.drain(..).enumerate() {
                        if idx <= pos || t.pinned || t.downloads > 0 {
                            keep.push(t);
                        } else if t.page == Page::Web && t.burn.is_none() {
                            self.closed.push((t.url.clone(), t.title.clone()));
                            if self.closed.len() > 25 {
                                self.closed.remove(0);
                            }
                        }
                    }
                    self.tabs = keep;
                    let next = self.index(active_id).or_else(|| self.index(id)).unwrap_or(0);
                    self.activate(next);
                }
            }
            Ev::CloseLeft(id) => {
                if let Some(pos) = self.index(id) {
                    let active_id = self.tabs[self.active].id;
                    let mut keep = Vec::with_capacity(self.tabs.len());
                    for (idx, t) in self.tabs.drain(..).enumerate() {
                        if idx >= pos || t.pinned || t.downloads > 0 {
                            keep.push(t);
                        } else if t.page == Page::Web && t.burn.is_none() {
                            self.closed.push((t.url.clone(), t.title.clone()));
                            if self.closed.len() > 25 {
                                self.closed.remove(0);
                            }
                        }
                    }
                    self.tabs = keep;
                    let next = self.index(active_id).or_else(|| self.index(id)).unwrap_or(0);
                    self.activate(next);
                }
            }
            Ev::Duplicate(id) => {
                if let Some(i) = self.index(id) {
                    let t = &self.tabs[i];
                    let u = t.page.info().map_or(t.url.clone(), |p| p.1.into());
                    let burn = t.burn;
                    self.open_with(&u, burn);
                }
            }
            Ev::DetachTab(id) => self.modals.push(Modal::Tear(id, None)),
            Ev::Mute(id) => {
                if let Some(i) = self.index(id) {
                    let t = &mut self.tabs[i];
                    t.muted = !t.muted;
                    if let Some(v) = &t.view {
                        v.mute(t.muted);
                    }
                }
            }
            Ev::GroupMenu(id) => {
                if self.index(id).is_some() {
                    self.modals.push(Modal::GroupMenu(id));
                }
            }
            Ev::Pin(id) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].pinned = !self.tabs[i].pinned;
                    if self.tabs[i].pinned {
                        self.tabs[i].group = 0;
                    }
                    self.reorder();
                    self.save_all();
                }
            }
            Ev::Group(id, g) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].group = if self.tabs[i].group == g { 0 } else { g };
                    if self.tabs[i].group != 0 {
                        self.tabs[i].pinned = false;
                    }
                    self.reorder();
                    self.save_all();
                }
            }
            Ev::NewGroup(id) => {
                if let Some(i) = self.index(id) {
                    let color = (self.groups.len() % 6) as u8 + 1;
                    let name = trf("Grup {}", &[&(self.groups.len() + 1)]);
                    self.groups.push(store::Group { color, name, collapsed: false });
                    self.tabs[i].group = self.groups.len() as u8;
                    self.tabs[i].pinned = false;
                    self.reorder();
                    self.save_all();
                }
            }
            Ev::Recolor(g, c) => {
                if let Some(info) = self.groups.get_mut(g as usize - 1) {
                    info.color = c;
                    self.save_all();
                }
            }
            Ev::Collapse(g) => {
                let collapsing = self.groups.get(g as usize - 1).is_some_and(|i| !i.collapsed);
                if collapsing && self.tabs[self.active].group == g {
                    match (0..self.tabs.len()).find(|&j| self.tabs[j].group != g) {
                        Some(j) => self.activate(j),
                        None => return,
                    }
                }
                if let Some(info) = self.groups.get_mut(g as usize - 1) {
                    info.collapsed = collapsing;
                    self.save_all();
                }
            }
            Ev::RenameGroup(g) => self.open_rename(g),
            Ev::ProfileMenu => self.modals.push(Modal::ProfileMenu),
            Ev::SwitchProfile(name) => self.switch_profile(&name),
            Ev::NewProfile => self.open_new_profile(),
            Ev::OpenMark(u) => self.navigate(&u),
            Ev::MarkDir(f) => {
                self.mark_dir = f;
                self.scroll = 0;
                self.open_page(Page::Bookmarks);
            }
            Ev::MoveMenu(i) => self.modals.push(Modal::MoveMenu(i)),
            Ev::MoveMark(i, f) => {
                if self.marks.get(i).is_some_and(|m| m.folder != f) {
                    store::move_mark(&mut self.marks, i, f);
                    self.save_marks();
                }
            }
            Ev::FolderNew(i) => {
                self.mark_for = i;
                self.open_name(ui::FOLDER_NEW, "");
            }
            Ev::FolderRename(i) => {
                if let Some(f) = self.marks.get(i).map(|m| m.folder.clone()) {
                    self.mark_for = i;
                    self.open_name(ui::FOLDER_NAME, &f);
                }
            }
            Ev::FolderOpen(f) => {
                // Limited so that a large folder does not open hundreds of tabs at once.
                let l: Vec<String> = self.marks.iter().filter(|m| m.folder == f).take(20).map(|m| m.url.clone()).collect();
                l.iter().for_each(|u| self.open_new(u));
            }
            Ev::FolderFree(f) => {
                self.marks.iter_mut().filter(|m| m.folder == f).for_each(|m| m.folder.clear());
                self.save_marks();
            }
            Ev::FolderAsk(f) => self.modals.push(Modal::AskFolder(f)),
            Ev::FolderDel(f) => {
                self.marks.retain(|m| m.folder != f);
                self.save_marks();
            }
            Ev::DelBookmark(i) => {
                if i < self.marks.len() {
                    self.marks.remove(i);
                    self.save_marks();
                }
            }
            Ev::DelHistory(i) => {
                let n = self.history.len();
                if i < n {
                    let v = self.history.remove(n - 1 - i);
                    self.forget_read(Some(v.url));
                    self.touch_history();
                    self.save_all();
                }
            }
            Ev::Wallpaper(w) => {
                self.set.wallpaper = w;
                self.wall = None;
                self.save_settings();
            }
            Ev::PickedImage(p) => self.use_image(p),
            Ev::ClearHistory => {
                self.history.clear();
                self.forget_read(None);
                crate::bill::forget();
                self.touch_history();
                self.closed.clear();
                self.sugg_web.clear();
                self.scroll = 0;
                self.save_all();
            }
            Ev::ClearData => match self.tabs.iter().filter(|t| t.burn.is_none()).find_map(|t| t.view.as_ref()) {
                Some(v) => {
                    v.clear_data();
                    self.modals.push(Modal::Msg(tr("Cookie, cache, dan data situs dihapus.").into()));
                }
                None => self.modals.push(Modal::Msg(tr("Buka satu situs dulu, lalu coba lagi. Mesin web sedang tidak menyala.").into())),
            },
            Ev::Cmd(c) => self.command(c),
            Ev::Say(t) => self.modals.push(Modal::Msg(t)),
            Ev::DeskOpen(n) => self.modals.push(Modal::DeskOpen(n)),
            Ev::DeskSave => self.open_name(ui::DESK_NEW, &desk::current(&self.dir)),
            Ev::DeskDelMenu => self.modals.push(Modal::DeskDelMenu),
            Ev::DeskAsk(n) => self.modals.push(Modal::AskDesk(n)),
            Ev::DeskDel(n) => desk::delete(&self.dir, &n),
            Ev::SiteMem => {
                paint = self.cur().page == Page::Memory;
                self.repaint_bill();
            }
            Ev::PageText(id, url, text) => {
                paint = false;
                // Things may have changed while the page answered.
                let ok = self.index(id).is_some_and(|i| self.tabs[i].burn.is_none() && self.tabs[i].url == url);
                if let (true, Some(text)) = (ok && self.set.recall && !self.private && crate::recall::wanted(&url), crate::recall::clean(&text)) {
                    let title = self.index(id).map(|i| self.tabs[i].title.clone()).unwrap_or_default();
                    let (dir, p) = (self.dir.clone(), crate::recall::Page { url, title, time: now(), text });
                    std::thread::spawn(move || crate::recall::add(&dir, &p));
                }
            }
            Ev::RecallOn => {
                self.set.recall = true;
                self.save_settings();
                self.modals.push(Modal::Msg(tr("Mulai sekarang Levser mengingat isi halaman yang kamu baca. Cari lagi lewat Ctrl+K kapan saja.").into()));
            }
            Ev::RecallClear => self.forget_read(None),
            Ev::RecallMsg => {
                while let Ok((q, hits)) = self.recall_rx.try_recv() {
                    if q == self.recall_q {
                        self.recall_hits = hits;
                        self.recall_busy = false;
                    }
                }
            }
            Ev::Companion(i) => self.open_companion(i),
            Ev::Go(t) => {
                let u = store::resolve_with_custom(&t, self.set.engine, &self.set.custom_engine);
                self.open_new(&u);
            }
            Ev::Size(min) => {
                self.minimized = min;
                self.cur().seen = Instant::now();
                self.hide_suggest();
                // The window was minimized: nothing is visible, so put the tabs to sleep at once and release their
                // memory, which keeps Levser light while working in other applications. sync() first so that the
                // view is hidden (required by TrySuspend), only then suspend.
                if min {
                    self.sync();
                    self.sleep_all_now();
                } else {
                    self.ext_msg(); // installations that finished while the window was minimized
                    if !self.private && self.warm_view.is_none() && !self.warm_creating {
                        unsafe { SetTimer(Some(self.hwnd), 7, 150, None) };
                    }
                }
            }
            Ev::Moved => {
                self.hide_suggest();
                if let Some(v) = &self.cur().view {
                    v.moved();
                }
                paint = false;
            }
            Ev::Dpi(d) => {
                self.dpi = d as i32;
                self.fonts = Fonts::new(self.dpi);
                self.set_edit_font();
            }
            Ev::Focus => {
                // The user may have just returned from Windows settings.
                self.is_default = crate::shell::is_default();
                // A menu opened by choosing something in the previous one must keep the focus, or it closes at once.
                if self.cur().page == Page::Web && !self.minimized && self.pop.is_none() && !wins::hold_focus(self.hwnd) {
                    if let Some(v) = &self.cur().view {
                        v.focus();
                    }
                }
                paint = false;
            }
            Ev::Save => {
                self.save_all();
                self.modals.push(Modal::DeskKeep);
            }
            Ev::Tick => {
                self.ask_update();
                self.refresh_exts();
                paint = self.tick();
            }
            Ev::Update => self.update_msg(),
            Ev::UpdateOver(setup) => self.close_others(setup),
            Ev::SceneReady => {
                if let Some((key, w, h, px)) = self.painting.take().and_then(|r| r.try_recv().ok()) {
                    let dc = unsafe { GetDC(Some(self.hwnd)) };
                    self.wall = Some((key, Surface::from_pixels(dc, &px, w, h)));
                    unsafe { ReleaseDC(Some(self.hwnd), dc) };
                }
                self.mem = engine::memory_report(self.env.as_ref());
            }
            Ev::MouseDown(x, y, b) => self.mouse_down(x, y, b),
            Ev::MouseUp(x, y) => self.mouse_up(x, y),
            Ev::MouseMove(x, y, left) => paint = self.mouse_move(x, y, left),
            Ev::MouseLeave => {
                self.side_hover(false);
                paint = self.hover.take().is_some();
            }
            Ev::Pip(id, on, off) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].pip = on;
                }
                if !on && !off {
                    self.modals.push(Modal::Msg(tr("Tidak ada video yang bisa dipindah di halaman ini. Putar videonya dulu, lalu coba lagi.").into()));
                }
            }
            Ev::Import(f) => self.import(&f),
            Ev::ImportFile => self.modals.push(Modal::ImportFile),
            Ev::ExportMarks(f) => {
                let m = match std::fs::write(&f, crate::shell::to_html(&self.marks)) {
                    Ok(_) => trf("{} bookmark disimpan ke berkas.", &[&self.marks.len()]),
                    Err(e) => format!("{}\n\n{e}", tr("Bookmark gagal disimpan ke berkas.")),
                };
                self.modals.push(Modal::Msg(m));
            }
            Ev::Ext(e) => self.ext_event(e),
            Ev::ExtMsg => self.ext_msg(),
            Ev::InstallCrx(id) => self.fetch_ext(id),
            Ev::TrReq(id, raw) => {
                let v = serde_json::from_str::<serde_json::Value>(&raw).unwrap_or_default();
                if v["kind"] == "state" {
                    if let Some(i) = self.index(id) {
                        self.tabs[i].translated = v["on"] == true;
                        self.tabs[i].translating = v["busy"] == true;
                    }
                } else {
                    let (tx, hwnd) = (self.tr_tx.clone(), self.hwnd.0 as isize);
                    std::thread::spawn(move || {
                        if let Some(reply) = crate::translate::handle_req(&raw) {
                            let _ = tx.send((id, reply));
                            let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_TRANSLATE, WPARAM(0), LPARAM(0)) };
                        }
                    });
                    paint = false;
                }
            }
            Ev::TrMsg => {
                while let Ok((id, reply)) = self.tr_rx.try_recv() {
                    if id == u64::MAX {
                        self.modals.push(Modal::Msg(reply));
                    } else if let Some(v) = self.index(id).and_then(|i| self.tabs[i].view.as_ref()) {
                        v.post_msg(&reply);
                    }
                }
                paint = false;
            }
            Ev::TrPage => {
                let t = &self.tabs[self.active];
                match &t.view {
                    Some(v) if t.page == Page::Web && t.url.starts_with("http") => v.translate_page(&self.set.tr_lang),
                    _ => self.modals.push(Modal::Msg(tr("Buka halaman web dulu untuk memakai fitur ini.").into())),
                }
            }
            Ev::TrRestore => {
                if let Some(v) = self.cur().view.as_ref() {
                    v.translate_restore();
                }
            }
            Ev::TrQuick => {
                self.set.tr_quick = !self.set.tr_quick;
                self.save_settings();
                self.sync_translate_cfg();
            }
            Ev::TrLang(code) => {
                self.set.tr_lang = code;
                self.save_settings();
                self.sync_translate_cfg();
                self.handle(Ev::TrPage);
            }
            Ev::LoadCrx if !self.private => self.modals.push(Modal::LoadCrx),
            Ev::LoadCrx => {}
            Ev::LoadFolder if !self.private => self.modals.push(Modal::LoadFolder),
            Ev::LoadFolder => {}
            Ev::FolderPicked(path) => self.open_ext_folder(path),
            Ev::DownloadDir(path) => {
                self.set.downloads = path.display().to_string();
                self.save_settings();
                if let Some(v) = self.tabs.iter().find_map(|t| t.view.as_ref()) {
                    v.download_dir(&self.set.downloads); // applies to every tab
                }
            }
            Ev::CrxPicked(path) => self.open_crx(path),
            Ev::Wheel(d) if self.over_side() => self.side_scroll -= d * self.s(74) / 120,
            Ev::Wheel(d) => self.scroll = (self.scroll - d * self.s(90) / 120).clamp(0, self.scroll_max),
            Ev::UrlTyped => {
                self.typed = true;
                let q = self.edit_text();
                // Pre-warm WebView2 & DNS while the user is typing so pressing Enter navigates in 0 ms!
                if self.env.is_none() || (!self.private && self.warm_view.is_none() && !self.warm_creating) {
                    unsafe { SetTimer(Some(self.hwnd), 7, 10, None) };
                }
                // The OS resolver is plain DNS, so never use it when the user picked an encrypted (DoH) server.
                if !self.private && self.cur().burn.is_none() && self.dns_url().is_empty() {
                    let target = store::resolve_with_custom(&q, self.set.engine, &self.set.custom_engine);
                    let h = host_of(&target).to_string();
                    self.warm_dns(&h);
                }
                if self.web_suggest_ok(&q) {
                    let known = self.sugg_web.get(self.set.engine, &q).is_some();
                    self.suggest_now(&q, !known);
                    // The first letter asks at once; while typing on, at most every 30 ms.
                    if known {
                        let _ = unsafe { KillTimer(Some(self.hwnd), 6) };
                    } else if self.sugg_sent.is_none_or(|t| t.elapsed() > Duration::from_millis(30)) {
                        self.ask_suggest(q);
                    } else {
                        unsafe { SetTimer(Some(self.hwnd), 6, 30, None) };
                    }
                } else {
                    self.sugg = suggest(&q, &self.marks, &self.history, 7);
                    self.sugg_sel = -1;
                    self.show_suggest();
                    let _ = unsafe { KillTimer(Some(self.hwnd), 6) };
                }
                paint = false;
            }
            Ev::SuggestTick => {
                let _ = unsafe { KillTimer(Some(self.hwnd), 6) };
                let q = self.edit_text();
                if self.typed && unsafe { GetFocus() } == self.edit && self.web_suggest_ok(&q) {
                    self.ask_suggest(q);
                }
                paint = false;
            }
            Ev::SuggestMsg => {
                let mut got = false;
                while let Ok((engine, q, web)) = self.sugg_rx.try_recv() {
                    // An answer to an earlier text also helps: it may already contain what is being typed.
                    got |= engine == self.set.engine;
                    if web.is_empty() {
                        self.sugg_failed = q;
                    } else {
                        self.sugg_web.put(engine, &q, web);
                    }
                }
                let q = self.edit_text();
                // Not while the user walks through the list with the arrow keys.
                if got && self.typed && !self.sugg.is_empty() && self.sugg_sel < 0 && unsafe { GetFocus() } == self.edit && self.web_suggest_ok(&q) {
                    let wait = self.sugg_web.get(self.set.engine, &q).is_none() && self.sugg_failed != q;
                    self.suggest_now(&q, wait);
                }
                paint = false;
            }
            Ev::UrlEnter => {
                let t = self.edit_text();
                if !t.trim().is_empty() {
                    if !self.typed_dns(&t) {
                        let u = store::resolve_with_custom(&t, self.set.engine, &self.set.custom_engine);
                        self.navigate(&u);
                    }
                }
            }
            Ev::EditMenu => {
                if unsafe { GetFocus() } != self.edit {
                    self.focus_url();
                }
                self.modals.push(Modal::EditMenu);
            }
            Ev::MediaFound(id, item) => {
                if let Some(i) = self.index(id) {
                    crate::media::merge_item(&mut self.tabs[i].media, item);
                }
            }
            Ev::MediaPage(id, v) => {
                let Some(i) = self.index(id) else { return };
                let t = &mut self.tabs[i];
                t.media_wait = t.media_wait.saturating_sub(1);
                let (title, ua, items) = crate::media::parse_page(&v);
                let url = t.url.clone();
                t.blob = items.iter().any(|d| d.kind != crate::media::Kind::Image && !d.src.starts_with("http"));
                crate::media::enrich_from_dom(&mut t.media, if title.is_empty() { &t.title } else { &title }, &ua, &items, &url);
                for m in t.media.iter_mut().filter(|m| m.kind == crate::media::Kind::Hls && !m.probed).take(4) {
                    let Some(v) = &t.view else { break };
                    m.probed = true;
                    t.media_wait += 1;
                    let item = m.clone();
                    v.cookies_for(&m.url, move |cookie| post(Ev::MediaProbe(id, item, cookie)));
                }
                self.media_ready(id);
            }
            Ev::MediaProbe(id, item, cookie) => {
                self.media_probe(id, item.canonical.clone(), move || crate::media::probe_hls(&item, &cookie));
            }
            Ev::MediaMsg => {
                while let Ok((id, of, items)) = self.media_rx.try_recv() {
                    if id == TOOL_ID {
                        self.tool_busy = false;
                        self.found = items;
                        self.modals.push(if self.found.is_empty() { Modal::Msg(format!("{}\n\n{of}", tr("Videonya tidak bisa dibaca."))) } else { Modal::FoundMenu });
                        continue;
                    }
                    let Some(i) = self.index(id) else { continue };
                    let t = &mut self.tabs[i];
                    // The tab moved to another page while this was being read.
                    if t.media_wait == 0 {
                        continue;
                    }
                    t.media_wait -= 1;
                    let Some(at) = t.media.iter().position(|m| m.canonical == of) else { continue };
                    // The playlist makes room for the qualities it lists.
                    t.media.remove(at);
                    items.into_iter().for_each(|m| crate::media::merge_item(&mut t.media, m));
                    self.media_ready(id);
                }
            }
            Ev::Grab(text) => self.grab(&text),
            Ev::ToolGet(url) => self.run_tool(url, true),
            Ev::GrabTick => {
                if self.tabs.iter().all(|t| t.grab == 0) {
                    let _ = unsafe { KillTimer(Some(self.hwnd), 8) };
                }
                let t = &mut self.tabs[self.active];
                if t.grab > 0 && t.err.is_some() {
                    t.grab = 0; // the page itself says what went wrong
                }
                if t.grab > 0 && t.media_wait == 0 && t.page == Page::Web {
                    if crate::media::in_pieces(&t.url) {
                        t.grab = 0;
                        let url = t.url.clone();
                        self.ask_tool(&url);
                    } else if let Some(v) = &t.view {
                        t.grab = (t.grab - 1).max(1);
                        t.media_wait = 1;
                        v.ask_media(t.id);
                    }
                }
                paint = false;
            }
            Ev::MediaDl(item) => {
                let t = &self.tabs[self.active];
                let keep = !self.private && t.burn.is_none();
                match &t.view {
                    Some(v) => {
                        let url = item.url.clone();
                        v.cookies_for(&url, move |cookie| post(Ev::MediaGo(item, cookie, keep)));
                    }
                    None => self.dl_media(item, String::new(), keep),
                }
            }
            Ev::MediaGo(item, cookie, keep) => self.dl_media(item, cookie, keep),
            Ev::Tool(i) => {
                self.set.tools = if i == ui::TOOL_RESET { store::TOOLS_DEFAULT } else { self.set.tools ^ 1 << i };
                self.save_settings();
            }
            Ev::HomePart(i) => {
                self.set.home = if i == ui::TOOL_RESET { store::HOME_DEFAULT } else { self.set.home ^ 1 << i };
                self.save_settings();
            }
            Ev::Awake(url) => {
                if store::on_site(&self.set.awake, &url) {
                    self.set.awake.retain(|d| !store::on_site(std::slice::from_ref(d), &url));
                } else {
                    self.keep_awake(&url);
                }
                self.save_settings();
            }
            Ev::EditDo(m) => unsafe {
                let _ = SetFocus(Some(self.edit));
                // Sent through the queue: the box answers with EN_CHANGE, which needs this App.
                let all = m == 0x00B1; // EM_SETSEL
                let _ = PostMessageW(Some(self.edit), m, WPARAM(0), LPARAM(if all { -1 } else { 0 }));
            },
            Ev::PasteGo => {
                let t = store::one_line(&crate::clip_text(self.hwnd));
                if !t.is_empty() {
                    self.set_edit(&t);
                    self.typed = true;
                    self.handle(Ev::UrlEnter);
                }
            }
            Ev::UrlEsc => {
                if self.sugg.is_empty() {
                    self.typed = false;
                    self.shown_url.1 = "\0".into();
                    self.sync();
                    if self.cur().page != Page::Home {
                        self.focus_content();
                    }
                }
                self.hide_suggest();
            }
            Ev::UrlArrow(d) => {
                if !self.sugg.is_empty() {
                    let n = self.sugg.len() as i32;
                    self.sugg_sel = if self.sugg_sel < 0 && d < 0 { n - 1 } else { (self.sugg_sel + d).rem_euclid(n) };
                    let item = &self.sugg[self.sugg_sel as usize];
                    let text = if item.folder == store::SEARCH_SUGGEST { item.title.clone() } else { item.url.clone() };
                    self.set_edit(&text);
                    let wlen = text.encode_utf16().count();
                    unsafe {
                        SendMessageW(self.edit, 0x00B1, Some(WPARAM(wlen)), Some(LPARAM(wlen as isize)));
                        let _ = InvalidateRect(Some(self.popup), None, false);
                    }
                }
                paint = false;
            }
            Ev::UrlBlur => self.hide_suggest(),
            Ev::SuggestHover(y) => {
                if !self.sugg.is_empty() {
                    let i = ((y - self.s(4)) / self.s(38)).clamp(0, self.sugg.len() as i32 - 1);
                    if i != self.sugg_sel {
                        self.sugg_sel = i;
                        let _ = unsafe { InvalidateRect(Some(self.popup), None, false) };
                    }
                }
                paint = false;
            }
            Ev::SuggestClick(y) => {
                let i = ((y - self.s(4)) / self.s(38)).max(0) as usize;
                if let Some(b) = self.sugg.get(i) {
                    let own = b.folder == store::SEARCH_SUGGEST; // the user's own search engine, when there is one
                    let u = if own { store::search_with_custom(&b.title, self.set.engine, &self.set.custom_engine) } else { b.url.clone() };
                    self.navigate(&u);
                }
            }
            Ev::DlNew(id, op) => {
                self.dl_new(id, op);
                // A download link is not a page: the address returns to the page being shown.
                if let Some(i) = self.index(id) {
                    let src = self.tabs[i].view.as_ref().map(|v| v.source()).unwrap_or_default();
                    if src.starts_with("http") || src.starts_with("file") {
                        self.tabs[i].url = src;
                    } else {
                        self.tabs[i].page = Page::Downloads;
                    }
                }
            }
            Ev::SideTick => {
                let _ = unsafe { KillTimer(Some(self.hwnd), 5) };
                paint = self.side_open != self.side_hot;
                self.side_open = self.side_hot;
            }
            Ev::WebBack(x, y) => {
                // While the tab has history, the web engine goes back. Once it runs out, do the same as the Back
                // button.
                let a = self.content;
                let t = &self.tabs[self.active];
                let inside = x >= a.left && x < a.right && y >= a.top && y < a.bottom;
                if inside && t.page == Page::Web && !t.back && !t.creating {
                    self.command(Cmd::Back);
                }
            }
            Ev::DlTick => {
                self.dl_poll();
                paint = !self.minimized;
            }
            Ev::LoginDone => self.login_done(),
            Ev::SyncDone => self.sync_done(),
            Ev::Dom(id) => {
                if let Some(i) = self.index(id) {
                    self.tabs[i].translated = false;
                    self.tabs[i].translating = false;
                }
                if let Some(v) = self.index(id).and_then(|i| self.tabs[i].view.as_ref()) {
                    v.paper(0xffffff);
                }
                paint = false;
            }
            Ev::Peek => {
                let mut p = POINT::default();
                let mut r = RECT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(self.hwnd, &mut p);
                    let _ = GetClientRect(self.hwnd, &mut r);
                }
                let typing = unsafe { GetFocus() } == self.edit;
                let inside = p.x >= 0 && p.x < r.right;
                let want = inside && p.y >= 0 && (p.y <= 1 || self.peek && p.y < self.chrome_h() + self.s(24))
                    || self.peek && (typing || self.pop.is_some());
                paint = want != self.peek;
                self.peek = want;
            }
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                VK_RIGHT if lang::rtl() => self.intro_go(1),
                VK_RETURN | VK_RIGHT => self.intro_go(0),
                VK_LEFT => self.intro_go(!lang::rtl() as _),
                _ => paint = false,
            },
            Ev::WarmTick => {
                self.warm_step();
                paint = false;
            }
            Ev::Anim => self.step(),
            Ev::Theme => {
                paint = self.set.mode == 0 && crate::system_dark() != self.dark;
                if paint {
                    self.apply_mode();
                }
            }
            Ev::Douse => {
                let mut n = 0;
                for t in self.tabs.iter_mut().filter(|t| t.can_sleep(&self.set.awake)) {
                    if let Some(v) = &mut t.view {
                        v.suspend();
                        n += 1;
                    }
                }
                engine::trim_memory(self.env.as_ref());
                self.doused = Some((self.mem_total(), if n == 0 { Some(0) } else { None }, Instant::now()));
            }
            Ev::Section(i) => {
                self.section = i;
                self.open_page(Page::Settings);
            }
            Ev::Refuel(id) => {
                let end = self.fuse();
                if let Some(i) = self.index(id) {
                    self.tabs[i].burn = Some(end);
                }
            }
            Ev::PickImage => self.modals.push(Modal::PickImage),
            Ev::ForceQuit => {
                self.dl_guard(None);
                self.save_all();
                self.keep_orphans();
                self.modals.push(Modal::Destroy);
                return;
            }
            Ev::PopMove(x, y) => {
                self.pop_move(x, y);
                paint = false;
            }
            Ev::PopClick(x, y) => self.pop_click(x, y),
            Ev::PopKey(k) => {
                self.pop_key(k);
                paint = false;
            }
            Ev::PopTyped => {
                self.pop_typed();
                paint = false;
            }
            Ev::PopBlur => {
                // Ignore stale news when another menu is already open. A question does not disappear just because
                // the user switched to another application.
                let fg = unsafe { GetForegroundWindow() };
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
                let away = pid != std::process::id();
                if fg != self.menu && !(away && self.asking()) {
                    self.close_pop();
                }
                paint = false;
            }
        }
        if !is_anim {
            self.sync();
        }
        self.drive();
        if paint {
            let web_on = self.tabs.get(self.active).is_some_and(|t| t.page == Page::Web && t.shown && t.err.is_none());
            if is_anim && web_on && self.content.left == 0 {
                let top_rect = RECT { left: 0, top: 0, right: self.client_w(), bottom: self.chrome_h() };
                let _ = unsafe { InvalidateRect(Some(self.hwnd), Some(&top_rect), false) };
            } else {
                let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
            }
        }
    }

    /// Turn the animation timer on or off as needed.
    fn drive(&mut self) {
        self.side_timers();
        let ms = match self.moving() {
            false => 0,
            true if self.easing() => 15,
            true => 33, // only the loading circle: 30 frames per second is enough
        };
        if ms != self.anim_ms {
            self.anim_ms = ms;
            unsafe {
                if ms == 0 {
                    let _ = KillTimer(Some(self.hwnd), 2);
                } else {
                    SetTimer(Some(self.hwnd), 2, ms, None);
                }
            }
        }
    }

    /// Timers that only run when needed: downloads (3) and peeking in full screen (4).
    fn side_timers(&mut self) {
        let want = (self.dl_running(), self.user_full);
        for (id, ms, on, was) in [(3, 250, want.0, self.timers.0), (4, 120, want.1, self.timers.1)] {
            unsafe {
                if on && !was {
                    SetTimer(Some(self.hwnd), id, ms, None);
                } else if was && !on {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
            }
        }
        self.timers = want;
    }

    fn fuse(&self) -> Instant {
        Instant::now() + Duration::from_secs(self.set.burn_min * 60)
    }

    fn view_ready(&mut self, id: u64, r: windows::core::Result<ICoreWebView2Controller>) {
        if id == engine::WARM_ID {
            self.warm_creating = false;
            let (Ok(ctl), Some(env)) = (r, &self.env) else { return };
            if self.private || self.minimized || self.warm_view.is_some() {
                let _ = unsafe { ctl.Close() };
                return;
            }
            if let Ok(mut v) = View::new(ctl, env, engine::WARM_ID) {
                v.show(false);
                self.warm_view = Some(v);
                if !std::mem::replace(&mut self.ext_synced, true) || self.has_stale() {
                    self.sync_exts();
                } else {
                    self.arm_scripts();
                }
            }
            return;
        }
        let i = self.index(id);
        let ctl = match r {
            Ok(c) if id == engine::POP_ID => return self.ext_view(c),
            Ok(c) => c,
            Err(e) => {
                if let Some(i) = i {
                    self.view_failed(i, &e);
                }
                return;
            }
        };
        let (Some(i), Some(env)) = (i, &self.env) else {
            let _ = unsafe { ctl.Close() }; // the tab was closed while the engine was still being prepared
            return;
        };
        match View::new(ctl, env, id) {
            Ok(mut v) => {
                let web = self.web_rect();
                crate::inspeksi::watch(v.process());
                if !self.set.downloads.is_empty() {
                    v.download_dir(&self.set.downloads);
                }
                v.reparent(self.hwnd); // the tab may have moved to this window in the meantime
                v.bounds(web);
                v.show(false);
                let t = &mut self.tabs[i];
                v.mute(t.muted);
                let normal = t.burn.is_none();
                let url = t.url.clone();
                t.creating = false;
                t.shown = false;
                t.view = Some(v);
                // Extensions are prepared before the first page loads.
                if normal && (!std::mem::replace(&mut self.ext_synced, true) || self.has_stale()) {
                    self.sync_exts();
                }
                self.arm_scripts();
                let t = &mut self.tabs[i];
                if let Some(v) = &t.view {
                    v.first(id, &url);
                }
                if i == self.active && t.page == Page::Web && unsafe { GetFocus() } != self.edit {
                    self.focus_content();
                }
            }
            Err(e) => self.view_failed(i, &e),
        }
    }

    fn command(&mut self, c: Cmd) {
        if c == Cmd::Reload && self.cur().err.is_some() {
            let u = self.cur().url.clone();
            self.navigate(&u);
            return;
        }
        if self.intro.is_some() && !matches!(c, Cmd::Quit | Cmd::Fullscreen | Cmd::Unfull) {
            return;
        }
        let n = self.tabs.len();
        match c {
            Cmd::NewTab => {
                let own = self.ext_newtab();
                let i = self.add_tab(own.as_deref().unwrap_or("levser://home"), "");
                self.activate(i);
                if own.is_some() {
                    self.focus_url();
                }
            }
            Cmd::Burn => {
                let i = self.add_tab("levser://home", "");
                self.tabs[i].burn = Some(self.fuse());
                self.activate(i);
            }
            Cmd::CloseTab => self.close(self.active, false),
            Cmd::Reopen => {
                if let Some((u, _)) = self.closed.pop() {
                    self.open_new(&u);
                }
            }
            Cmd::NextTab => self.activate((self.active + 1) % n),
            Cmd::PrevTab => self.activate((self.active + n - 1) % n),
            Cmd::TabN(8) => self.activate(n - 1),
            Cmd::TabN(i) => {
                if i < n {
                    self.activate(i);
                }
            }
            Cmd::FocusUrl => {
                if self.user_full {
                    self.user_full = false;
                    self.sync();
                }
                self.focus_url();
            }
            Cmd::Reload => {
                let t = self.cur();
                match (t.page, &t.view) {
                    (Page::Web, Some(v)) if t.loading => v.stop(),
                    (Page::Web, Some(v)) => v.reload(),
                    _ => self.entered_page(),
                }
            }
            Cmd::Back => {
                let t = self.cur();
                if t.page == Page::Web {
                    match &t.view {
                        Some(v) if t.back => v.back(),
                        _ => {
                            t.page = Page::Home;
                            self.focus_content();
                        }
                    }
                } else if t.page != Page::Home {
                    t.page = Page::Home;
                    self.focus_content();
                }
            }
            Cmd::Forward => {
                let t = self.cur();
                if t.page != Page::Web && !t.url.is_empty() {
                    t.page = Page::Web;
                    self.entered_page();
                    self.focus_content();
                } else if let Some(v) = &t.view {
                    v.forward();
                }
            }
            Cmd::Translate => {
                let on = self.tabs[self.active].translated;
                self.handle(if on { Ev::TrRestore } else { Ev::TrPage });
            }
            Cmd::Grab => {
                let clip = crate::media::find_link(&crate::clip_text(self.hwnd)).filter(|u| u.len() < 2000);
                let here = Some(&self.tabs[self.active]).filter(|t| t.page == Page::Web && t.url.starts_with("http")).map(|t| t.url.clone());
                self.open_name(ui::GRAB_LINK, &clip.or(here).unwrap_or_default());
            }
            Cmd::Media => {
                let t = &mut self.tabs[self.active];
                match &t.view {
                    Some(_) if t.media_wait > 0 => {}
                    Some(_) if t.page == Page::Web && crate::media::in_pieces(&t.url) => {
                        let url = t.url.clone();
                        self.ask_tool(&url);
                    }
                    Some(v) if t.page == Page::Web && t.url.starts_with("http") => {
                        t.media_wait = 1;
                        v.ask_media(t.id);
                    }
                    _ => self.modals.push(Modal::Msg(tr("Buka halaman web dulu untuk memakai fitur ini.").into())),
                }
            }
            Cmd::Home => {
                self.cur().page = Page::Home;
                self.typed = false;
                self.focus_content();
            }
            Cmd::Star => {
                let t = &self.tabs[self.active];
                if t.page == Page::Web && !self.private {
                    let b = Bookmark { url: t.url.clone(), title: t.label().into(), ..Default::default() };
                    match self.marks.iter().position(|m| m.url == b.url) {
                        Some(i) => {
                            self.marks.remove(i);
                        }
                        None => {
                            if let Some(bytes) = self.fav_bytes.get(host_of(&b.url)) {
                                let _ = std::fs::write(store::icon_file(&self.dir, host_of(&b.url)), bytes);
                            }
                            self.marks.push(b);
                        }
                    }
                    self.save_marks();
                    self.load_icons();
                }
            }
            Cmd::History => self.open_page(Page::History),
            Cmd::Bookmarks => self.open_page(Page::Bookmarks),
            Cmd::Settings => self.open_page(Page::Settings),
            Cmd::Memory => self.open_page(Page::Memory),
            Cmd::Downloads => self.open_page(Page::Downloads),
            Cmd::Extensions => self.open_page(Page::Extensions),
            Cmd::SideTabs => {
                self.set.side_tabs = !self.set.side_tabs;
                self.save_settings();
            }
            Cmd::Pip | Cmd::Reader | Cmd::Print | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::ZoomReset => {
                let dark = self.dark;
                let t = self.cur();
                match (t.page, &t.view) {
                    (Page::Web, Some(v)) => match c {
                        Cmd::Pip => v.pip(t.id),
                        Cmd::Reader => v.reader(dark),
                        Cmd::Print => v.print(),
                        Cmd::ZoomIn => v.zoom(0.1),
                        Cmd::ZoomOut => v.zoom(-0.1),
                        _ => v.zoom(0.0),
                    },
                    _ => self.modals.push(Modal::Msg(tr("Buka halaman web dulu untuk memakai fitur ini.").into())),
                }
            }
            Cmd::Private => self.modals.push(Modal::Private),
            Cmd::ToggleBar => {
                self.set.bookmark_bar = !self.set.bookmark_bar;
                self.save_settings();
            }
            Cmd::Fullscreen => {
                if self.page_full {
                    return;
                }
                self.set_full(!self.user_full);
            }
            Cmd::Unfull => self.set_full(false),
            Cmd::Quit => self.quit(),
            Cmd::Palette => self.modals.push(Modal::Palette),
            Cmd::SavePage => {
                let t = &self.tabs[self.active];
                match (t.page, &t.view) {
                    (Page::Web, Some(v)) => v.dump_html(t.label().to_string()),
                    _ => self.modals.push(Modal::Msg(tr("Buka halaman web dulu untuk memakai fitur ini.").into())),
                }
            }
            Cmd::DarkWeb => self.handle(Ev::ToggleDarkWeb),
            Cmd::Douse => self.handle(Ev::Douse),
            Cmd::Unique => self.modals.push(Modal::UniqueMenu),
            Cmd::Desks | Cmd::Recall if self.private => self.modals.push(Modal::Msg(tr("Jendela privat tidak menyimpan apa pun, jadi fitur ini tidak tersedia di sini.").into())),
            Cmd::Desks => self.modals.push(Modal::DeskMenu),
            Cmd::Recall if self.set.recall || crate::recall::any(&self.dir) => self.open_name(ui::READ_FIND, &self.recall_q.clone()),
            Cmd::Recall => self.modals.push(Modal::AskRecall),
            Cmd::Phone | Cmd::Bill if self.cur().page != Page::Web || !self.cur().url.starts_with("http") => {
                self.modals.push(Modal::Msg(tr("Buka halaman web dulu untuk memakai fitur ini.").into()))
            }
            Cmd::Phone => self.modals.push(Modal::Phone),
            Cmd::Bill => {
                engine::ask_site_memory(self.env.as_ref());
                self.modals.push(Modal::Bill);
            }
            Cmd::Game => {
                crate::game::toggle();
                self.play();
            }
        }
    }

    /// Follow Game Mode: step aside while it is on, and come back when it is over.
    fn play(&mut self) -> bool {
        let on = crate::game::on();
        if on == self.gaming {
            return false;
        }
        self.gaming = on;
        if on {
            self.sleep_all_now();
            crate::game::step_aside(self.env.as_ref());
        } else {
            crate::game::step_back(self.env.as_ref());
            unsafe { SetTimer(Some(self.hwnd), 7, 220, None) };
        }
        true
    }

    /// Set the memory limit, in MB, and keep to it. 0 = no limit.
    fn set_budget(&mut self, mb: u64) {
        self.set.mem_limit = mb;
        self.set.ram_strict = mb > 0;
        self.save_settings();
        self.tick();
    }

    /// The largest sleeping tab that may be dropped from memory. It loads again when it is opened.
    fn heaviest(&self) -> Option<usize> {
        let free = |t: &Tab| {
            !t.shown && !t.pinned && !t.audio && !t.pip && !t.loading && t.downloads == 0 && t.burn.is_none()
                && t.seen.elapsed() >= Duration::from_secs(10) && !store::on_site(&self.set.awake, &t.url)
        };
        (0..self.tabs.len())
            .filter(|i| *i != self.active && free(&self.tabs[*i]))
            .filter_map(|i| Some((self.tabs[i].view.as_ref().filter(|v| v.suspended)?.memory_used(), self.tabs[i].seen.elapsed(), i)))
            .max()
            .map(|x| x.2)
    }

    /// Search the pages that were read, in the background.
    fn find_read(&mut self, q: String) {
        let q = q.trim().to_string();
        if q.is_empty() || self.private {
            return;
        }
        self.recall_q = q.clone();
        self.recall_hits.clear();
        self.recall_busy = true;
        self.scroll = 0;
        self.open_page(Page::Recall);
        let (dir, tx, hwnd) = (self.dir.clone(), self.recall_tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let hits = crate::recall::search(&dir, &q);
            let _ = tx.send((q, hits));
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_RECALL, WPARAM(0), LPARAM(0)) };
        });
    }

    /// Delete the remembered text of one address, or of all pages.
    fn forget_read(&mut self, url: Option<String>) {
        if url.is_none() {
            self.recall_hits.clear();
        }
        if !self.private && crate::recall::any(&self.dir) {
            let dir = self.dir.clone();
            std::thread::spawn(move || crate::recall::forget(&dir, url.map(|u| vec![u]).as_deref()));
        }
    }

    /// Ask the page in front for its text once it has been on screen for a while.
    fn watch_reading(&mut self) {
        if !self.set.recall || self.private || self.minimized {
            return;
        }
        let t = &mut self.tabs[self.active];
        if t.page != Page::Web || t.burn.is_some() || t.loading || t.err.is_some() || !t.shown || t.look == 255 {
            return;
        }
        t.look += 1;
        if t.look >= 2 {
            t.look = 255;
            if let Some(v) = t.view.as_ref().filter(|_| crate::recall::wanted(&t.url)) {
                v.ask_text(t.id);
            }
        }
    }

    /// Enter or leave full screen. Focus leaves the address box, which gets hidden too, so that F11 and Esc are
    /// still read.
    fn set_full(&mut self, on: bool) {
        self.user_full = on;
        self.peek = false;
        self.sync();
        match (&self.tabs[self.active].view, self.tabs[self.active].page) {
            (Some(v), Page::Web) => v.focus(),
            _ => {
                let _ = unsafe { SetFocus(Some(self.hwnd)) };
            }
        }
    }

    /// Put every tab that may sleep to sleep now (used when the window is minimized). Same rules as `can_sleep`:
    /// tabs that are pinned, audible, in PiP, downloading, or loading keep running.
    fn sleep_all_now(&mut self) {
        self.warm_view = None;
        self.warm_creating = false;
        for t in self.tabs.iter_mut().filter(|t| t.can_sleep(&self.set.awake)) {
            if let Some(v) = &mut t.view {
                v.suspend();
            }
        }
        engine::trim_memory(self.env.as_ref());
    }

    /// Memory saver: put tabs to sleep that are neither visible nor audible.
    fn tick(&mut self) -> bool {
        dl::release_old();
        self.save_all();
        self.maybe_sync();
        if !self.detached && !desk::current(&self.dir).is_empty() {
            self.modals.push(Modal::DeskKeep);
        }
        self.watch_reading();
        let mut changed = self.burn_out();
        crate::game::poll(self.set.game_mode);
        changed |= self.play();
        if !self.minimized {
            let before = self.mem_total();
            self.mem = engine::memory_report(self.env.as_ref());
            changed |= before != self.mem_total();
        }
        // The lava only changes on a clear shift, so that the wallpaper is not repainted back and forth.
        let level = self.heat() * 4.0;
        if (level - self.lava as f32).abs() > 0.65 {
            self.lava = level.round() as i32;
        }
        let total = self.mem_total();
        if let Some((before, saved, at)) = &mut self.doused {
            if saved.is_none() && at.elapsed() > Duration::from_millis(2500) {
                *saved = Some(before.saturating_sub(total));
                changed = true;
            } else if at.elapsed() > Duration::from_secs(12) {
                self.doused = None;
                changed = true;
            }
        }
        let over = self.set.mem_limit > 0 && total > self.set.mem_limit;
        let sleep_secs = if over || self.gaming { self.set.sleep_secs.min(5) } else { self.set.sleep_secs };
        let (sleep, drop_after) = (Duration::from_secs(sleep_secs), Duration::from_secs(self.set.discard_min * 60));
        let quiet = crate::shell::idle_ms() >= 700;
        for t in self.tabs.iter_mut().filter(|t| t.tidy > 0 && !t.loading) {
            // Waits until the user is idle for a moment, because the cleanup briefly pauses the page's scripts.
            if t.tidy > 1 || !quiet {
                t.tidy = (t.tidy - 1).max(1);
                continue;
            }
            t.tidy = 0;
            if let Some(v) = t.view.as_ref().filter(|v| !v.suspended) {
                v.tidy();
                t.tidied = Some(Instant::now());
            }
        }
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if t.shown || t.pinned || t.audio || t.pip || t.downloads > 0 || t.loading || store::on_site(&self.set.awake, &t.url) {
                t.seen = Instant::now();
                continue;
            }
            let idle = t.seen.elapsed();
            let Some(v) = &mut t.view else { continue };
            if !v.suspended && idle >= sleep {
                v.suspend();
                changed = true;
            }
            if self.set.discard_min > 0 && idle >= drop_after && i != self.active {
                t.view = None;
                t.back = false;
                t.fwd = false;
                changed = true;
            }
        }
        // One tab at a time, so that no more is dropped than needed.
        let strict = over && self.set.ram_strict;
        if let Some(i) = self.heaviest().filter(|_| strict) {
            let t = &mut self.tabs[i];
            t.view = None;
            t.back = false;
            t.fwd = false;
            changed = true;
        }
        if strict || !self.minimized && (self.tabs[self.active].page == Page::Memory || self.bill_open()) {
            engine::ask_site_memory(self.env.as_ref());
        }
        let m = unsafe { GetLocalTime() }.wMinute;
        let minute_tick = m != std::mem::replace(&mut self.minute, m);
        if over && (changed || (minute_tick && quiet)) || self.gaming && minute_tick {
            engine::trim_memory(self.env.as_ref());
        }
        if self.intro.is_none() && self.tabs[self.active].page != Page::Home || self.minimized {
            self.wall = None; // the wallpaper bitmap is only kept while the start page is in use
        }
        if self.intro.is_none() && self.tabs[self.active].page != Page::Settings || self.minimized {
            self.thumbs.clear();
            self.own_thumb = None;
        }
        if minute_tick && self.tabs[self.active].page == Page::Home {
            changed = true;
        }
        changed
    }

    /// Close Ember tabs whose time is up. A tab that is downloading waits for its download to finish.
    fn burn_out(&mut self) -> bool {
        while let Some(i) = self.tabs.iter().position(|t| t.downloads == 0 && t.burn.is_some_and(|b| b <= Instant::now())) {
            if self.tabs.len() == 1 {
                self.add_tab("levser://home", "");
            }
            self.close(i, true);
        }
        self.tabs.iter().any(|t| t.burn.is_some()) && !self.minimized
    }

    pub(super) fn client_w(&self) -> i32 {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        r.right
    }

    /// Position of the web page in the window. `content` itself is always measured from the left.
    fn web_rect(&self) -> RECT {
        let a = self.content;
        let w = a.right - a.left;
        rect(side_x(a.left, w, self.client_w()), a.top, w, a.bottom - a.top)
    }

    /// The language changed: the layout direction may flip too, so all child windows are laid out again.
    pub(super) fn turn_around(&mut self) {
        self.content = RECT::default();
        crate::edit_side(self.edit);
    }

    /// The cursor is over the side tab bar.
    fn over_side(&self) -> bool {
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        let x = side_x(p.x, 1, self.client_w());
        x >= 0 && x < self.content.left && p.y >= self.content.top
    }

    /// Take bookmarks from a file, or bookmarks and history from another browser's profile folder.
    fn import(&mut self, file: &std::path::Path) {
        let (file, tmp) = (file.to_path_buf(), self.dir.join("impor-sementara"));
        self.ext_job(move || {
            let (marks, visits) = if file.is_dir() {
                crate::shell::profile(&file, &tmp)
            } else {
                (std::fs::read(&file).ok().and_then(|b| crate::shell::read(&b)), vec![])
            };
            Some(crate::crx::Msg::Imported(marks, visits))
        });
    }

    pub(super) fn imported(&mut self, marks: Option<Vec<Bookmark>>, visits: Vec<Visit>) {
        if marks.is_none() && visits.is_empty() {
            self.modals.push(Modal::Msg(tr("Bookmark itu tidak bisa dibaca.").into()));
            return;
        }
        // The history was readable but the bookmarks were not: do not pretend that everything was moved.
        let none = marks.as_ref().is_none_or(|m| m.is_empty());
        let mut have: std::collections::HashSet<String> = self.marks.iter().map(|m| m.url.clone()).collect();
        let before = self.marks.len();
        self.marks.extend(marks.into_iter().flatten().filter(|b| have.insert(b.url.clone())));
        self.save_marks();
        self.load_icons();
        let marks = self.marks.len() - before;
        let mut msg = trf("{} bookmark ditambahkan. Yang sudah ada tidak digandakan.", &[&marks]);
        if !visits.is_empty() && !self.private {
            let n = self.history.len();
            self.history = sync::merge_history(visits, &self.history);
            self.touch_history();
            msg = trf("{} bookmark dan {} riwayat ditambahkan. Yang sudah ada tidak digandakan.", &[&marks, &self.history.len().saturating_sub(n)]);
        }
        if none {
            msg = format!("{msg}\n\n{}", tr("Bookmark tidak ditemukan. Kalau di browser itu ada, ekspor ke berkas HTML dari sana, lalu pilih “Dari berkas HTML…”."));
        }
        self.modals.push(Modal::Msg(msg));
    }

    fn use_image(&mut self, src: PathBuf) {
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("jpg").to_ascii_lowercase();
        if Image::from_file(&src).is_none() {
            self.modals.push(Modal::Msg(tr("Gambar itu tidak bisa dibaca. Pakai berkas JPG, PNG, atau BMP.").into()));
            return;
        }
        // Copied so that the wallpaper survives when the original image is moved.
        let name = format!("wallpaper-{}.{ext}", now());
        match std::fs::copy(&src, self.dir.join(&name)) {
            Ok(_) => {
                let old = self.set.wallpaper.strip_prefix("file:").map(|n| self.dir.join(n));
                self.set.wallpaper = format!("file:{name}");
                self.wall = None;
                self.save_settings();
                if let (Some(old), false) = (old, self.private) {
                    let _ = std::fs::remove_file(old);
                }
            }
            Err(e) => {
                let _ = std::fs::remove_file(self.dir.join(&name));
                self.modals.push(Modal::Msg(format!("{}\n\n{e}", tr("Wallpaper gagal disimpan."))));
            }
        }
    }

    // ---- layout ----

    /// Match the child windows (address box, web page) with the state.
    fn sync(&mut self) {
        self.apply_fullscreen();
        FULL.with_borrow_mut(|f| {
            f.retain(|h| *h != self.hwnd);
            if self.user_full {
                f.push(self.hwnd);
            }
        });
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        let top = self.chrome_h();
        let side = self.side_w(r.right);
        // Widened side tabs push the page aside instead of narrowing it, so its content is not laid out again.
        let wide = self.set.side_slim && self.side_open && side > 0;
        let left = if wide { self.s(224) } else { side };
        let content = rect(left, top, r.right - side, (r.bottom - top).max(0));
        let resized = content != self.content && !self.minimized;
        if resized {
            self.content = content;
        }
        let web = self.web_rect();
        let (active, min, intro) = (self.active, self.minimized, self.intro.is_some());
        for (i, t) in self.tabs.iter_mut().enumerate() {
            let on = i == active && t.page == Page::Web && !min && !intro && t.err.is_none();
            let Some(v) = &mut t.view else { continue };
            if on && (resized || !t.shown) {
                v.bounds(web);
            }
            if on != t.shown {
                v.show(on);
                t.shown = on;
                t.seen = Instant::now();
            }
        }
        let o = self.omni_rect(r.right);
        let h = self.s(19);
        let reserve = self.s(34) + self.omni_icons();
        let w = (o.right - o.left - reserve - self.offer_w).max(0);
        let x = side_x(o.left + self.s(34), w, r.right);
        unsafe {
            let _ = SetWindowPos(self.edit, None, x, o.top + (o.bottom - o.top - h) / 2, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let want = !self.bar_hidden();
            if IsWindowVisible(self.edit).as_bool() != want && !min {
                let _ = ShowWindow(self.edit, if want { SW_SHOWNA } else { SW_HIDE });
            }
        }
        let t = &self.tabs[active];
        let now = (t.id, t.address().to_string());
        if now != self.shown_url && !(self.typed && now.0 == self.shown_url.0) {
            self.set_edit(&now.1);
            self.shown_url = now;
        }
        let priv_tag = if self.private { format!(" ({})", tr("Privat")) } else { String::new() };
        let title = format!("{} - Levser{priv_tag}", self.tabs[active].label());
        unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(self.hwnd, &mut buf) as usize;
            let new: Vec<u16> = title.encode_utf16().take(500).collect();
            if buf[..n] != new[..] {
                let _ = SetWindowTextW(self.hwnd, &HSTRING::from_wide(&new));
            }
        }
    }

    fn apply_fullscreen(&mut self) {
        unsafe {
            if self.full() && self.windowed.is_none() {
                let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
                let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(self.hwnd, &mut wp);
                self.windowed = Some((style, wp));
                let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
                let m = mi.rcMonitor;
                let _ = SetWindowPos(self.hwnd, None, m.left, m.top, m.right - m.left, m.bottom - m.top, SWP_NOZORDER | SWP_FRAMECHANGED);
            } else if !self.full() {
                if let Some((style, wp)) = self.windowed.take() {
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, style);
                    let _ = SetWindowPlacement(self.hwnd, &wp);
                    let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
                }
            }
        }
    }

    fn edit_text(&self) -> String {
        unsafe {
            let n = GetWindowTextLengthW(self.edit).max(0) as usize;
            let mut b = vec![0u16; n + 1];
            let n = GetWindowTextW(self.edit, &mut b) as usize;
            String::from_utf16_lossy(&b[..n])
        }
    }

    fn set_edit(&self, s: &str) {
        SETTING_TEXT.set(true);
        let _ = unsafe { SetWindowTextW(self.edit, &HSTRING::from(s)) };
        SETTING_TEXT.set(false);
    }

    /// Whether this text may be sent to the search engine for suggestions.
    fn web_suggest_ok(&mut self, q: &str) -> bool {
        !self.private && self.cur().burn.is_none() && store::suggest_url(q, self.set.engine).is_some()
    }

    /// Show what is known for this text right away. `wait`: the search engine's answer is still on its way.
    fn suggest_now(&mut self, q: &str, wait: bool) {
        let own = suggest(q, &self.marks, &self.history, 3);
        let web = match self.sugg_web.get(self.set.engine, q) {
            Some(w) => w.to_vec(),
            None => self.sugg_web.near(self.set.engine, q),
        };
        let fill = if wait { std::mem::take(&mut self.sugg) } else { vec![] };
        self.sugg = store::merge_suggest(q, self.set.engine, own, &web, &fill);
        self.sugg_sel = -1;
        self.show_suggest();
    }

    fn ask_suggest(&mut self, q: String) {
        self.sugg_sent = Some(Instant::now());
        let (tx, hwnd, engine) = (self.sugg_tx.clone(), self.hwnd.0 as isize, self.set.engine);
        std::thread::spawn(move || {
            let items = store::fetch_web_suggest(&q, engine, 10);
            if tx.send((engine, q, items)).is_ok() {
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_SUGGEST, WPARAM(0), LPARAM(0)) };
            }
        });
    }

    fn show_suggest(&mut self) {
        if self.sugg.is_empty() {
            self.hide_suggest();
            return;
        }
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
            let o = self.omni_rect(r.right);
            let mut p = POINT { x: side_x(o.left, o.right - o.left, r.right), y: o.bottom + self.s(4) };
            let _ = ClientToScreen(self.hwnd, &mut p);
            let h = self.s(8) + self.s(38) * self.sugg.len() as i32;
            let _ = SetWindowPos(self.popup, Some(HWND_TOP), p.x, p.y, o.right - o.left, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = InvalidateRect(Some(self.popup), None, false);
        }
    }

    fn hide_suggest(&mut self) {
        self.sugg.clear();
        self.sugg_sel = -1;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), 6);
            let _ = ShowWindow(self.popup, SW_HIDE);
        }
    }

    // ---- mouse ----

    fn find(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| hit(r, x, y)).map(|h| h.1)
    }

    /// Drag the pressed tab group, bookmark, or folder to the place under the cursor.
    fn drag(&mut self, p: Hit, x: i32, y: i32) -> bool {
        let Some((r, t)) = self.hits.iter().rev().find(|(r, _)| hit(r, x, y)).copied() else { return false };
        // Only swap when the cursor ends up over the dragged item afterwards, so that it does not flip back and
        // forth.
        let clear = |after: bool, at: i32, lo: i32, hi: i32, len: i32| if after { at >= hi - len } else { at < lo + len };
        if let Hit::Group(g) = p {
            let to = match t {
                Hit::Tab(id) | Hit::TabClose(id) | Hit::TabAudio(id) => self.index(id),
                Hit::Group(o) => self.tabs.iter().position(|t| t.group == o),
                _ => None,
            };
            let (Some(to), Some(from)) = (to, self.tabs.iter().position(|t| t.group == g)) else { return false };
            let o = self.tabs[to].group;
            if o == g || self.tabs[to].pinned {
                return false;
            }
            let side = self.set.side_tabs;
            // Extent of one group, or of one tab when `one` is given.
            let span = |g: u8, one: Option<u64>| {
                let mine = |h: Hit| match h {
                    Hit::Tab(id) if one.is_some() => one == Some(id),
                    Hit::Tab(id) => self.index(id).is_some_and(|i| self.tabs[i].group == g),
                    Hit::Group(o) => one.is_none() && o == g,
                    _ => false,
                };
                self.hits.iter().filter(|(_, h)| mine(*h)).fold((i32::MAX, i32::MIN), |(a, b), (r, _)| if side { (a.min(r.top), b.max(r.bottom)) } else { (a.min(r.left), b.max(r.right)) })
            };
            let (a, b) = span(g, None);
            let (lo, hi) = span(o, (o == 0).then_some(self.tabs[to].id));
            let after = to > from;
            if !clear(after, if side { y } else { x }, lo, hi, b - a) {
                return false;
            }
            let near = |t: &Tab| t.group == o && (o != 0 || t.id == self.tabs[to].id);
            let edge = if after { self.tabs.iter().rfind(|t| near(t)) } else { self.tabs.iter().find(|t| near(t)) }.map(|t| t.id);
            let now = self.tabs[self.active].id;
            let (block, mut rest): (Vec<Tab>, Vec<Tab>) = self.tabs.drain(..).partition(|t| t.group == g);
            let at = rest.iter().position(|t| Some(t.id) == edge).map_or(rest.len(), |i| i + after as usize);
            rest.splice(at..at, block);
            self.tabs = rest;
            self.active = self.index(now).unwrap_or(0);
        } else {
            let row = matches!(p, Hit::Row(_));
            let place = |h: Hit| match h {
                Hit::Mark(i) if !row => Some((i, false)),
                Hit::Folder(i) if !row => Some((i, true)),
                Hit::Row(i) | Hit::RowDel(i) if row && self.tabs[self.active].page == Page::Bookmarks => match self.mark_rows().get(i) {
                    Some(Entry::Mark(i)) => Some((*i, false)),
                    Some(Entry::Folder(i, _)) => Some((*i, true)),
                    _ => None,
                },
                _ => None,
            };
            let (Some((from, whole)), Some((to, _))) = (place(p), place(t)) else { return false };
            let a = self.held;
            let ok = if row { clear(to > from, y, r.top, r.bottom, a.bottom - a.top) } else { clear(to > from, x, r.left, r.right, a.right - a.left) };
            if from == to || !ok {
                return false;
            }
            let n = store::shift_mark(&mut self.marks, from, to, whole);
            self.pressed = Some(match p {
                Hit::Mark(_) => Hit::Mark(n),
                Hit::Folder(_) => Hit::Folder(n),
                _ => Hit::Row(self.mark_rows().iter().position(|e| matches!(e, Entry::Mark(i) | Entry::Folder(i, _) if *i == n)).unwrap_or(0)),
            });
        }
        self.dragged = true;
        self.hover = None;
        self.hits.clear(); // the position has changed; filled in again while painting
        true
    }

    /// Save the new order once the drag is released.
    fn drop_drag(&mut self) -> bool {
        if !std::mem::take(&mut self.dragged) {
            return false;
        }
        if let Some(Hit::Group(_)) = self.pressed.take() {
            self.reorder();
            self.save_all();
        } else {
            self.save_marks();
        }
        true
    }

    fn mouse_down(&mut self, x: i32, y: i32, button: u8) {
        self.drop_drag();
        self.copied = false;
        let h = self.find(x, y);
        match (button, h) {
            (0, Some(Hit::Tab(id))) => {
                if let Some(i) = self.index(id) {
                    if i != self.active {
                        self.activate(i);
                    }
                }
            }
            (0, Some(Hit::Omni)) => self.focus_url(),
            (0, _) => {
                if self.cur().page != Page::Web {
                    let _ = unsafe { SetFocus(Some(self.hwnd)) };
                }
            }
            (1, Some(Hit::Tab(id) | Hit::TabClose(id) | Hit::TabAudio(id))) => {
                if let Some(i) = self.index(id) {
                    self.close(i, false);
                }
            }
            (1, Some(Hit::Mark(i))) => {
                let u = self.marks[i].url.clone();
                self.open_new(&u);
            }
            (2, Some(Hit::Tab(id) | Hit::TabClose(id) | Hit::TabAudio(id))) => {
                let m = self.index(id).is_some_and(|i| self.tabs[i].muted);
                self.modals.push(Modal::TabMenu(id, m));
            }
            (2, Some(Hit::Mark(i))) => self.modals.push(Modal::MarkMenu(i)),
            (2, Some(Hit::Folder(i))) => self.modals.push(Modal::FolderMenu(i)),
            (2, Some(Hit::Row(i) | Hit::RowDel(i))) if self.cur().page == Page::Bookmarks => match self.mark_rows().get(i) {
                Some(Entry::Mark(i)) => self.modals.push(Modal::MarkMenu(*i)),
                Some(Entry::Folder(i, _)) => self.modals.push(Modal::FolderMenu(*i)),
                _ => {}
            },
            (2, Some(Hit::Row(i) | Hit::RowDel(i))) => self.modals.push(Modal::RowMenu(i)),
            (2, Some(Hit::Ext(i, ext::OPEN))) => self.modals.push(Modal::ExtOne(i)),
            (2, Some(Hit::Back | Hit::Forward | Hit::Reload | Hit::Home | Hit::Star | Hit::Translate | Hit::Media | Hit::Menu | Hit::Meter | Hit::Tool(_) | Hit::Ext(0, ext::PUZZLE))) => self.modals.push(Modal::ToolMenu),
            (2, None) if (self.tool_y()..self.base_h()).contains(&y) && !self.bar_hidden() => self.modals.push(Modal::ToolMenu),
            (2, None) if y >= self.content.top && self.cur().page == Page::Home => self.modals.push(Modal::HomeMenu),
            _ => {}
        }
        if button == 0 {
            self.held = self.hits.iter().rev().find(|(r, _)| hit(r, x, y)).map_or(RECT::default(), |h| h.0);
            self.pressed = h;
            self.press_at = (x, y);
        }
    }

    fn mouse_up(&mut self, x: i32, y: i32) {
        if self.drop_drag() {
            return;
        }
        let p = self.pressed.take();
        let h = self.find(x, y);
        if p != h {
            return;
        }
        let Some(h) = h else { return };
        match h {
            Hit::Tab(_) | Hit::Omni => {}
            Hit::TabClose(id) => {
                if let Some(i) = self.index(id) {
                    self.close(i, false);
                }
            }
            Hit::TabAudio(id) => self.handle(Ev::Mute(id)),
            Hit::NewTab => self.command(Cmd::NewTab),
            Hit::Back => self.command(Cmd::Back),
            Hit::Forward => self.command(Cmd::Forward),
            Hit::Reload => self.command(Cmd::Reload),
            Hit::Home => self.command(Cmd::Home),
            Hit::Star => self.command(Cmd::Star),
            Hit::Reader => self.command(Cmd::Reader),
            Hit::Tool(i) => match i as usize {
                ui::LINK => self.copied = !self.cur().address().is_empty() && crate::set_clip(self.hwnd, self.cur().address()),
                ui::HISTORY => self.toggle_page(Page::History),
                ui::MARKS => self.toggle_page(Page::Bookmarks),
                ui::GRAB => self.command(Cmd::Grab),
                _ => self.toggle_page(Page::Downloads),
            },
            Hit::Translate => self.modals.push(Modal::TranslateMenu),
            Hit::Media => self.command(Cmd::Media),
            Hit::Menu => self.modals.push(Modal::MainMenu),
            Hit::SettingsBtn => self.command(Cmd::Settings),
            Hit::Wall => self.modals.push(Modal::WallMenu),
            Hit::ClearHistory => self.modals.push(Modal::ConfirmClearHistory),
            Hit::AddMark => self.open_add_mark(),
            Hit::Find => self.command(Cmd::Recall),
            Hit::Group(g) => self.handle(Ev::Collapse(g)),
            Hit::Close => self.command(Cmd::Quit),
            Hit::Max if self.user_full => self.set_full(false),
            Hit::Max | Hit::Min => unsafe {
                let how = match h {
                    Hit::Min => SW_MINIMIZE,
                    _ if IsZoomed(self.hwnd).as_bool() => SW_RESTORE,
                    _ => SW_MAXIMIZE,
                };
                let _ = ShowWindow(self.hwnd, how);
            },
            Hit::Meter => self.modals.push(Modal::Meter),
            Hit::Burn => self.command(Cmd::Burn),
            Hit::Shield => self.handle(Ev::Section(3)),
            Hit::Nav(i) => {
                self.section = i;
                self.scroll = 0;
            }
            Hit::Set(key, v) => self.set_option(key, v),
            Hit::Downloads => self.toggle_page(Page::Downloads),
            Hit::Upgrade => self.upgrade(),
            Hit::CheckUpdate => self.check_update_now(),
            Hit::NoNews => self.news = None,
            Hit::PickDns => self.handle(Ev::Section(7)),
            Hit::Dl(i, what) => self.dl_act(i, what),
            Hit::Ext(i, what) => self.ext_act(i, what),
            Hit::Intro(how) => self.intro_go(how),
            Hit::Login => self.login(),
            Hit::Logout => {
                self.login = None;
                self.logout();
            }
            Hit::Mark(i) => {
                if let Some(b) = self.marks.get(i) {
                    let u = b.url.clone();
                    self.navigate(&u);
                }
            }
            Hit::Folder(i) => self.modals.push(Modal::FolderList(i)),
            Hit::MoreMarks(n) => self.modals.push(Modal::MoreMarks(n)),
            Hit::Row(i) => self.row_click(i),
            Hit::RowDel(i) => match self.tabs[self.active].page {
                Page::History => {
                    let n = self.history.len();
                    if i < n {
                        let v = self.history.remove(n - 1 - i);
                        self.forget_read(Some(v.url));
                        self.touch_history();
                    }
                }
                Page::Recall if i < self.recall_hits.len() => {
                    let f = self.recall_hits.remove(i);
                    self.forget_read(Some(f.url));
                }
                Page::Bookmarks => match self.mark_rows().get(i) {
                    Some(Entry::Mark(i)) => self.handle(Ev::DelBookmark(*i)),
                    Some(Entry::Folder(i, _)) => self.handle(Ev::FolderAsk(self.marks[*i].folder.clone())),
                    _ => {}
                },
                _ => {}
            },
        }
    }

    fn mouse_move(&mut self, x: i32, y: i32, left: bool) -> bool {
        if let (true, Some(Hit::Tab(id))) = (left, self.pressed) {
            let torn_out = if self.set.side_tabs {
                x > self.content.left + self.s(42) || x < -self.s(28)
            } else {
                y > self.tool_y() + self.s(24) || y < -self.s(28)
            };
            if torn_out {
                // From here on Windows itself moves the window: this one, or a new one that takes the tab along.
                self.pressed = None;
                self.modals.push(if self.tabs.len() == 1 {
                    Modal::DragWindow
                } else {
                    Modal::Tear(id, Some((self.press_at.0 - self.held.left, self.press_at.1 - self.held.top)))
                });
                return true;
            }
            let at = if self.set.side_tabs { (y - self.content.top - self.s(46) + self.side_scroll).max(0) / self.s(37) } else { (x - self.s(10)) / self.tab_w.max(1) };
            let to = at.clamp(0, self.tabs.len() as i32 - 1) as usize;
            if let Some(from) = self.index(id).filter(|f| *f != to) {
                let t = self.tabs.remove(from);
                self.tabs.insert(to, t);
                self.active = to;
                return true;
            }
        }
        if let (true, Some(p @ (Hit::Group(_) | Hit::Mark(_) | Hit::Folder(_) | Hit::Row(_)))) = (left, self.pressed) {
            if self.drag(p, x, y) {
                return true;
            }
        } else if !left && self.drop_drag() {
            return true;
        }
        self.side_hover(x >= 0 && x < self.content.left && y >= self.content.top);
        let h = self.find(x, y);
        let changed = h != self.hover;
        self.hover = h;
        changed
    }

    // ---- list pages ----

    /// The open folder, or empty when nothing is left in it.
    pub(super) fn open_dir(&self) -> &str {
        if self.marks.iter().any(|m| m.folder == self.mark_dir) { &self.mark_dir } else { "" }
    }

    pub(super) fn mark_rows(&self) -> Vec<Entry> {
        entries(&self.marks, self.open_dir())
    }

    fn row_count(&self) -> usize {
        match self.tabs[self.active].page {
            Page::History => self.history.len(),
            Page::Bookmarks => self.mark_rows().len(),
            Page::Memory => self.mem_rows().len(),
            Page::Recall => self.recall_hits.len(),
            _ => 0,
        }
    }

    /// What uses memory: Levser itself, the tabs of this window, and the parts of the web engine. Name, address of the
    /// page, and bytes.
    fn mem_rows(&self) -> Vec<(String, String, u64)> {
        let mut pages: u64 = self.mem.iter().filter(|m| m.0 == engine::PAGES).map(|m| m.1).sum();
        let mut out: Vec<(String, String, u64)> = Vec::new();
        for t in &self.tabs {
            let used = t.view.as_ref().map_or(0, |v| v.memory_used()).min(pages);
            if used > 0 {
                pages -= used;
                out.push((t.label().to_string(), t.url.clone(), used));
            }
        }
        out.extend(self.mem.iter().skip(1).filter(|m| m.0 != engine::PAGES).map(|m| (tr(&m.0).to_string(), String::new(), m.1)));
        if pages > 1 << 20 {
            let name = if out.iter().any(|r| !r.1.is_empty()) { tr("Halaman lain dan cadangan") } else { tr(engine::PAGES) };
            out.push((name.to_string(), String::new(), pages));
        }
        out.sort_by_key(|r| std::cmp::Reverse(r.2));
        out.splice(0..0, self.mem.first().map(|m| (tr(&m.0).to_string(), String::new(), m.1)));
        out
    }

    /// Title, description, text on the right, removable.
    fn row(&self, i: usize) -> (String, String, String, bool) {
        match self.tabs[self.active].page {
            Page::History => {
                let v = &self.history[self.history.len() - 1 - i];
                (v.title.clone(), v.url.clone(), when(v.time), true)
            }
            Page::Bookmarks => match self.mark_rows()[i] {
                Entry::Up => (tr("Semua bookmark").into(), String::new(), String::new(), false),
                Entry::Folder(i, n) => (self.marks[i].folder.clone(), String::new(), trf("{} bookmark", &[&n]), true),
                Entry::Mark(i) => (self.marks[i].title.clone(), self.marks[i].url.clone(), String::new(), true),
            },
            Page::Recall => {
                let f = &self.recall_hits[i];
                (f.title.clone(), f.snip.clone(), when(f.time), true)
            }
            _ => Default::default(),
        }
    }

    fn row_click(&mut self, i: usize) {
        match self.cur().page {
            Page::History => {
                if i < self.history.len() {
                    let u = self.history[self.history.len() - 1 - i].url.clone();
                    self.open_new(&u);
                }
            }
            Page::Bookmarks => {
                match self.mark_rows().get(i) {
                    Some(Entry::Mark(i)) => {
                        let u = self.marks[*i].url.clone();
                        self.open_new(&u);
                    }
                    Some(Entry::Folder(i, _)) => self.handle(Ev::MarkDir(self.marks[*i].folder.clone())),
                    Some(Entry::Up) => self.handle(Ev::MarkDir(String::new())),
                    None => {}
                }
            }
            Page::Memory => self.entered_page(),
            Page::Recall => {
                if let Some(u) = self.recall_hits.get(i).map(crate::recall::address) {
                    self.open_new(&u);
                }
            }
            _ => {}
        }
    }
}

/// Date in the chosen language. `short` uses the compact pattern.
fn date(t: &SYSTEMTIME, short: bool) -> String {
    use windows::Win32::Globalization::{GetDateFormatEx, DATE_LONGDATE, ENUM_DATE_FORMATS_FLAGS};
    let mut b = [0u16; 128];
    let loc = HSTRING::from(lang::code());
    let n = unsafe {
        if short {
            GetDateFormatEx(&loc, ENUM_DATE_FORMATS_FLAGS(0), Some(t), w!("d MMM"), Some(&mut b), None)
        } else {
            GetDateFormatEx(&loc, DATE_LONGDATE, Some(t), None, Some(&mut b), None)
        }
    };
    String::from_utf16_lossy(&b[..(n - 1).max(0) as usize])
}

/// Text of a window control.
fn win_text(h: HWND) -> String {
    let mut buf = [0u16; 2048];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn when(unix: u64) -> String {
    let ticks = (unix + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut loc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&ft, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc);
    }
    format!("{} {:02}:{:02}", date(&loc, true), loc.wHour, loc.wMinute)
}

/// Only what needs a Windows dialog or closes the window; the rest is drawn in `ui`.
fn run_modal(hwnd: HWND, m: Modal) {
    match m {
        Modal::PickImage => {
            if let Some(p) = crate::pick_image(hwnd) {
                dispatch(hwnd, Ev::PickedImage(p));
            }
        }
        Modal::ImportFile => {
            if let Some(p) = crate::pick_marks(hwnd) {
                dispatch(hwnd, Ev::Import(p));
            }
        }
        Modal::ExportMarks => {
            if let Some(p) = crate::save_marks_as(hwnd) {
                dispatch(hwnd, Ev::ExportMarks(p));
            }
        }
        Modal::SavePage(title, html) => {
            if let Some(p) = crate::save_page_as(hwnd, &title) {
                let res = std::fs::write(&p, html.as_bytes()).map(|_| p).map_err(|e| e.to_string());
                dispatch(hwnd, Ev::PageSaved(res));
            }
        }
        Modal::LoadCrx => {
            if let Some(p) = crate::pick_crx(hwnd) {
                dispatch(hwnd, Ev::CrxPicked(p));
            }
        }
        Modal::LoadFolder => {
            match crate::pick_folder(hwnd, tr("Pilih folder ekstensi")) {
                Ok(Some(p)) => dispatch(hwnd, Ev::FolderPicked(p)),
                Ok(None) => {}
                Err(e) => run_modal(hwnd, Modal::Msg(format!("{}\n\n{e}", tr("Ekstensi tidak bisa dipasang.")))),
            }
        }
        Modal::DownloadDir => {
            if let Ok(Some(p)) = crate::pick_folder(hwnd, tr("Pilih folder unduhan")) {
                dispatch(hwnd, Ev::DownloadDir(p));
            }
        }
        Modal::Msg(t) => unsafe {
            MessageBoxW(Some(hwnd), &HSTRING::from(t), w!("Levser Browser"), MB_OK | MB_ICONINFORMATION);
        },
        Modal::Private => {
            let r = std::env::current_exe().and_then(|e| {
                // A private window uses the settings of the profile that opened it.
                let profile = wins::with_app(hwnd, |a| a.current_profile()).unwrap_or_default();
                std::process::Command::new(e).arg("--private").arg(format!("--profile={profile}")).spawn()
            });
            if let Err(e) = r {
                run_modal(hwnd, Modal::Msg(format!("{}\n\n{e}", tr("Jendela privat gagal dibuka."))));
            }
        }
        Modal::Destroy => {
            desk::keep();
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        Modal::DragWindow => wins::drag_window(hwnd),
        Modal::Tear(id, grab) => wins::tear(hwnd, id, grab),
        Modal::QuitAll => wins::quit_all(),
        Modal::DeskOpen(n) => desk::open(hwnd, &n),
        Modal::DeskSaveAs(n) => desk::save_as(&n),
        Modal::DeskKeep => desk::keep(),
        _ => {}
    }
}

/// Called after the main window has closed.
pub fn release_downloads() {
    crate::media::abandon_all();
    dl::release_after_engine();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pintasan() {
        assert_eq!(map_key(VK_T.0, true, false, false), Some(Cmd::NewTab));
        assert_eq!(map_key(VK_T.0, true, true, false), Some(Cmd::Reopen));
        assert_eq!(map_key(VK_E.0, true, true, false), Some(Cmd::Burn));
        assert_eq!(map_key(VK_K.0, true, false, false), Some(Cmd::Palette));
        assert_eq!(map_key(VK_L.0, true, false, false), Some(Cmd::FocusUrl));
        assert_eq!(map_key(VK_S.0, true, false, false), Some(Cmd::SavePage));
        assert_eq!(map_key(VK_M.0, true, true, false), Some(Cmd::DarkWeb));
        assert_eq!(map_key(VK_D.0, true, true, false), Some(Cmd::Douse));
        assert_eq!(map_key(VK_P.0, false, false, true), Some(Cmd::Pip));
        assert_eq!(map_key(VK_T.0, false, false, true), Some(Cmd::Translate));
        assert_eq!(map_key(0x39, true, false, false), Some(Cmd::TabN(8)));
        assert_eq!(map_key(VK_T.0, false, false, false), None);
        // AltGr (Ctrl+Alt) is used for typing, not for shortcuts.
        assert_eq!(map_key(VK_D.0, true, false, true), None);
    }

    #[test]
    fn halaman_internal() {
        assert!(Page::from_url("madify://HISTORY/") == Page::History);
        assert!(Page::from_url("madify://pengaturan") == Page::Settings);
        assert!(Page::from_url("madify://ngawur") == Page::Home);
        assert_eq!(cr(0x112233).0, 0x332211);
    }
}
