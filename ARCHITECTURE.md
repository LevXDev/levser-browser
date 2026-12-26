# Levser Browser — Architecture

Levser Browser is a native Windows 10/11 web browser whose entire shell, UI, tab manager, settings, bookmarks, downloads, and TUI Command Palette are written in **Rust (Win32 + GDI+)**, paired lazily with Microsoft's pre-installed **WebView2 Runtime** for web rendering and **Brave's `adblock-rust`** for network & cosmetic blocking.

## High-Level System Design

```text
+-------------------------------------------------------------------+
|                     Levser.exe (Native Rust)                      |
|                                                                   |
|  Win32 Window Loop (main.rs)  --->  Queued Event Bus (app.rs)     |
|     |                                   |                         |
|     +-- Native GDI+ Canvas (gfx.rs)     +-- Chrome & Pages (ui.rs)|
|     +-- TUI Command Palette (palette.rs)+-- Onboarding (intro.rs) |
|     +-- 6-Language i18n + RTL (lang.rs) +-- Persistence (store.rs)|
|                                                                   |
|  Background Worker Threads (zero UI blocking)                     |
|     +-- Brave adblock-rust Engine (adblock.rs)                    |
|     +-- CRX3 Extension Downloader & Unpacker (crx.rs / ext.rs)    |
|     +-- Media Sniffer & Downloader (media.rs / dl.rs)             |
|     +-- Google Translate API & Quick Translate (translate.rs)     |
|     +-- Live Search Suggestions & Auto-Updater (update.rs)        |
+-------------------------------+-----------------------------------+
                                | Lazy COM Bridge (engine.rs)
                                v
+-------------------------------------------------------------------+
|             Microsoft WebView2 Runtime (On-Demand)                |
|  - 0 MB loaded while on levser://home or internal pages           |
|  - Process-per-site + renderer cap (--renderer-process-limit=6)   |
|  - Tighter MSE buffers & BackForwardCache                         |
|  - Adblock request filter + site-specific cosmetic CSS injection  |
|  - Smart Dark Website Mode detector + runtime toggle              |
|  - Auto tab suspension (TrySuspend) & EmptyWorkingSet RAM trim    |
+-------------------------------------------------------------------+
```

## Module Map (`src/`)

| Module | Responsibility |
| :--- | :--- |
| `main.rs` | Win32 window classes (`LevserJendela`, `LevserSaran`, `LevserMenu`, `LevserEkstensi`), per-monitor DPI awareness, single-instance mutex handoff, native Windows file dialogs (`GetOpenFileNameW` / `GetSaveFileNameW`), and message pump (`pre_translate`). |
| `app.rs` | Single-threaded event queue (`Ev`, `Cmd`, `Modal`, `drain()`). Enforces borrow safety by running blocking OS dialogs only after releasing `RefCell<Option<App>>`. Owns tabs, groups, memory monitor, shortcuts (`map_key`), and background channels. |
| `ui.rs` | Custom retained/immediate hybrid renderer in GDI+ (`paint`, `paint_settings`, `paint_list`, `paint_pop`, `paint_suggest`), 12 color themes + AMOLED black, horizontal & vertical hover tabs, and the keyboard-native **TUI Command Palette (`Ctrl+K`)**. |
| `palette.rs` | Pure-Rust fuzzy subsequence scorer (`fuzzy_score`) and multi-category ranker (`filter_entries`) powering `Ctrl+K` across commands, open tabs, recently closed tabs, bookmarks, and live `!bang` web actions. |
| `engine.rs` | Lazy WebView2 environment creation, per-tab controller lifecycle, Chromium memory flags, Brave `adblock-rust` WebResourceRequested interceptor + DOMContentLoaded cosmetic CSS injection, Smart Website Dark Mode (`DARK_WEB_ON_JS`), `dump_html` (`Ctrl+S`), right-click context menu extensions (`Search` & `Translate`), and `EmptyWorkingSet` RAM trimming. |
| `adblock.rs` | Async-initialized Brave `adblock-rust` (`0.14`) engine with embedded default filter lists (`3,749+` rules), optional user `.txt` filter lists from `%LOCALAPPDATA%\Levser\adblock\`, and fast `.dat` binary cache serialization. |
| `store.rs` | Atomic JSON persistence (`pengaturan.json`, `bookmark.json`, `riwayat.json`, `sesi.json`), URL resolution, quick search `!bangs` (`!g`, `!gh`, `!yt`, `!ddg`, `!b`, `!w`, `!r`, `!d`), custom search engine templates (`{q}` / `%s`), and search autocomplete suggestions. |
| `crx.rs` / `ext.rs` | Chrome Web Store CRX3 parser & installer, unpacked developer extension loader, toolbar pinning, popup window hosting, and userscript bridge. |
| `translate.rs` | Page translation injector and background quick-translation client supporting 10 target languages with auto language flip. |
| `lang.rs` | Compile-time embedded 6-language dictionary (`assets/lang.txt`: English, Indonesian, Spanish, Simplified Chinese, Arabic with full RTL mirroring, Vietnamese) verified by automated unit tests (`kamus_lengkap`, `semua_kunci_ada`). |
| `setup/` | Separate Rust crate (`levser-setup`) embedding `dist\Levser.exe` into a classic multi-step Windows installation wizard (`LevserBrowserSetup.exe`) with per-user registry integration and `Uninstall.exe`. |

## Memory Management Strategy

1. **Zero Web Engine Until Needed:** Opening Levser to `levser://home` launches only 1 native Rust process (`~7.8 MB` private RAM). WebView2 is initialized lazily on the first HTTP(S) navigation.
2. **Proactive Tab Suspension:** Background tabs that are not pinned, playing audio, in PiP, downloading, or whitelisted in `awake` are suspended after `20s` (configurable) via `ICoreWebView2_3::TrySuspend`.
3. **Auto-Discard & Ceiling Guard:** Tabs idle beyond `discard_min` release their WebView2 controller entirely. Crossing `mem_limit` (`500 MB` default), minimizing the window, or triggering **Douse (`Ctrl+Shift+D`)** suspends eligible tabs and trims working sets via Win32 `EmptyWorkingSet`.

## Build & Verification Pipeline

- `build.ps1` compiles `levser` with static CRT (`+crt-static` + dynamic `ucrt.lib`), strips debug symbols, remaps cargo/workspace paths for reproducibility, embeds `Levser.exe` into `LevserBrowserSetup.exe`, and packages `Levser-Portable.zip`.
- `.github/workflows/ci.yml` executes `cargo test -p levser`, builds all release artifacts on `windows-latest`, generates `SHA256SUMS.txt`, and signs tag releases with GitHub's `actions/attest-build-provenance@v2`.
