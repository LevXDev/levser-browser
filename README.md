<p align="center"><img src="assets/icon.png" width="128" alt="Levser Browser logo"></p>

<h1 align="center">Levser Browser</h1>

<p align="center"><b>An ultra-fast, low-RAM Windows 10/11 web browser written in Rust — powered by Brave's <code>adblock-rust</code>, a keyboard-native TUI Command Palette (<code>Ctrl+K</code>), Smart Website Dark Mode, and full Chrome Web Store extensions support.</b></p>

<p align="center">
  <a href="https://github.com/LevXDev/levser-browser/actions/workflows/ci.yml"><img src="https://github.com/LevXDev/levser-browser/actions/workflows/ci.yml/badge.svg" alt="Build & Test CI"></a>
  <a href="https://github.com/LevXDev/levser-browser/releases/latest"><img src="https://img.shields.io/github/v/release/LevXDev/levser-browser?color=fb542b&label=release" alt="Latest Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <a href="https://levxdev.github.io"><img src="https://img.shields.io/badge/website-levxdev.github.io-10b981.svg" alt="Official Website"></a>
</p>

<p align="center">
  <img src="screenshot/home-en.png" width="88%" alt="Levser Browser New Tab Page">
</p>

## What's New in v1.3.1

- **More Sites in "Download from a Link"** — Paste a link to a single YouTube or Vimeo video and choose a quality, or only the sound. Levser uses [yt-dlp](https://github.com/yt-dlp/yt-dlp) for these sites, a separate free program it fetches only after you agree.
- **Faster Large Downloads** — Up to six connections at once when the server allows it.

## What's New in v1.3.0

- **Download from a Link** — A new toolbar button: paste a link, Levser opens the page itself and lists the videos and pictures it finds. No third-party website in between. Works on pages such as TikTok, Instagram, Facebook, and Pinterest. For sites that play their videos in pieces, such as YouTube and Vimeo, Levser offers to fetch [yt-dlp](https://github.com/yt-dlp/yt-dlp), a separate free program. DRM-protected videos are not supported; only save videos you are allowed to keep.
- **Desk Mode** — Save all windows with their tabs and their places on every monitor, and switch between desks from `Ctrl+K`. Desks that are not open use no RAM.
- **RAM Budget** — Type `ram 800` in `Ctrl+K` and Levser puts the largest tabs to sleep, then unloads them, to stay near it. The memory page now shows how much each site uses.
- **Game Mode** — While a game runs, tabs sleep and the game gets the processor first.
- **Site Bill** — RAM, data received, and blocked trackers of a site on one card, ready to copy as a picture.
- **Search in What You Read** *(off by default)* — Find a page again by a sentence you remember. The text stays encrypted on your computer; private windows, Ghost tabs, and pages with a password field are never recorded.
- **Send Page to Phone** — A QR code made on your computer, without any server.

## What's New in v1.2.2

- **Live Tab Tear-Off** — Pull a tab out and its window follows your mouse right away, across monitors, without reloading the page. Drop it on another window's tab bar to put it back.
- **Faster, Steadier Search Suggestions** — Suggestions show up from the first letter, and the list no longer jumps while you type.
- **Reliable Updates** — Download progress, automatic retries, and a fix for "update failed".

## What's New in v1.2.1 (Turbo Navigation & Search Update)

- **Instant Pre-Warmed Search & Website Launch (`~40 ms` dispatch)** — Background WebView2 warmup + a pre-initialized spare `View` pool + speculative OS DNS pre-resolution while typing eliminate cold controller startup lag when searching or opening new tabs.
- **Leaner Subresource Pipeline & Lock-Free AdBlock Caches** — Native Chromium bypass for `data:`/`blob:`/`chrome-extension:` requests, zero per-request `w.Source()` COM calls, lock-free `OnceLock<Engine>` reads, and nanosecond URL verdict + per-host cosmetic CSS caches keep **`100 / 100`** ad-blocking (`154,184` rules) with zero UI-thread stutter.
- **Un-Choked Renderers, HTTP/3 QUIC & `256 MB` SSD Cache** — Uncontended renderer threads (`--renderer-process-limit=8`), `--enable-quic`, `256 MB` disk cache, and zero-thrash YouTube JSON/DOM ad-scrubbing make Google Search, YouTube, and heavy web apps feel snappy.

## What's New in v1.2.0

- **Tab Tear-Off to New Window (Multi-Monitor Ready)** — Drag any tab out of the horizontal or vertical tab strip to pop it into its own window right where you drop it (including across secondary monitors), sharing your cookies/logins/extensions seamlessly. Also available in the tab right-click menu (**Move tab to new window**) and `Ctrl+K`.
- **In-Settings 1-Click Self-Updater** — Open **`Settings -> About`** or **`Settings -> General`** (or press `Ctrl+K` → `Check for updates`) to check GitHub Releases and install updates directly from inside Levser with automatic **SHA-256** verification and silent relaunch.
- **Brave `adblock-rust` Upgraded to `154,184` Official Rules (`100 / 100` on `adblock-tester.com`)** — Ships with the complete official **EasyList + EasyPrivacy + uBlock Origin (Filters, Quick Fixes, Privacy, Unbreak) + Peter Lowe** bundle compressed to `1.36 MB`, full ad `<iframe>`/`<object>` blocking, and a deep **YouTube** ad + anti-adblock engine (`fetch`/`XHR`/`ytInitialPlayerResponse`/Shorts scrubbing + instant fallback skipper) — **no ad-block extensions required**.
- **Faster Gmail & Tighter RAM Budget** — Fast-pass for static Google/GitHub icon & avatar CDNs plus tighter WebView2 renderer/V8/MSE memory caps and automatic idle memory trimming.

## What's New in v1.1.0

- **Keyboard-Native TUI Command Palette (`Ctrl+K`)** — Inspired by fast terminal interfaces (`awesometui`). Fuzzy-search across browser commands, open tabs (`active` / `asleep` / `pinned`), recently closed tabs, bookmarks, and live web/bang queries with color-coded `[CMD]` `[TAB]` `[REC]` `[BM]` `[WEB]` tags, shortcut keycaps, and live RAM telemetry — rendered 100% in native Rust with zero extra memory overhead.
- **Smart Website Dark Mode (`Ctrl+Shift+M`)** — Automatically darkens bright light-mode websites while detecting and leaving already-dark websites untouched (`color-scheme`, `data-theme`, `.dark` classes, and computed luminance).
- **Quick Search `!Bangs` & Custom Search Engines** — Type `!g`, `!gh`, `!yt`, `!ddg`, `!b`, `!w`, `!r`, or `!d` anywhere in the address bar or `Ctrl+K`, or configure your own `{q}` / `%s` search URL (Kagi, SearXNG, Perplexity, etc.) in `Settings -> General`.
- **Save Web Page (`Ctrl+S`)** — Export the current webpage as standalone `.html` via the native Windows Save dialog.
- **Right-Click Selected Text Translation** — Select any text on any site and click `Translate "…"` directly in the context menu for an instant translation popup with phonetics and dictionary terms.
- **Tab Context Menu Upgrades** — Added **Close tabs to the right**, **Close tabs to the left**, and **Reopen closed tab (`Ctrl+Shift+T`)** while keeping pinned tabs and active downloads safe.
- **Public CI & Cryptographic Build Provenance** — Official binaries are built transparently in GitHub Actions with `SHA256SUMS.txt` and `gh attestation verify` support.

## Core Highlights

- **Native Rust UI (`Levser.exe`)** — Window, tabs, menus, settings, bookmarks, downloads, Command Palette, and start page are rendered natively in Rust with Win32 + GDI+ (no Electron or Chromium UI bloat).
- **Brave `adblock-rust` Engine (`adblock 0.14`)** — Full official **EasyList + EasyPrivacy + uBlock Origin + Peter Lowe** bundle (`154,184` built-in rules, **`100/100`** on `adblock-tester.com`, zero-ad YouTube engine + custom `.txt` filter lists in `%LOCALAPPDATA%\Levser\adblock\` + binary `.dat` snapshot cache + site-specific cosmetic CSS hiding).
- **Ultra-Low RAM Tuning** —
  - Lazy WebView2 startup (`0 MB` web engine until you open a website).
  - Capped renderer processes (`--renderer-process-limit=4`), `--process-per-site`, capped V8 heap (`256 MB`), tighter MSE buffers (`32 MB` video / `4 MB` audio), tighter BackForwardCache (`1` page / `60s`), and disabled Chromium background telemetry/bloat.
  - Aggressive default tab sleeping (`20s`), auto-discarding idle tabs (`10 min`), `500 MB` default RAM ceiling, one-key **Douse (`Ctrl+Shift+D`)**, and real Windows `EmptyWorkingSet` trimming on minimize, douse, and ceiling overflow.
- **Google Chrome Extensions (CRX3)** — Install directly from the Chrome Web Store, from a `.crx` file, or from an unpacked developer folder (Manifest V2/V3, popups, options, toolbar pinning, and userscript manager bridge).
- **Live Search Autocomplete** — Instant local bookmark/history + live web search suggestions (Google, Brave, DuckDuckGo, Bing, Ecosia) with zero leakage in Private/Ghost tabs.
- **Classic Windows Setup Wizard (`LevserBrowserSetup.exe`)** — Standard multi-step Windows application installer (`Welcome -> License -> Destination with Browse… -> Installing -> Finish`, `~4.6 MB` fully offline, no admin required, registers in Windows Installed Apps & Default Browsers, includes `Uninstall.exe`).
- **Privacy & Extras** — Encrypted DNS (DoH), self-closing Ghost private tabs (`Ctrl+Shift+E`), 12 color themes (Dark, Light, AMOLED Black), 6 languages including **English** (default) and **Arabic (`العربية`, full RTL)**, download manager, full-page & selection translation, Reader Mode, and Picture-in-Picture (`Alt+P`).

## Essential Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| **`Ctrl+K`** | Open / toggle **TUI Command Palette** |
| **`Ctrl+L` / `Alt+D`** | Focus address bar (supports `!g`, `!gh`, `!yt`, `!ddg`, `!w`, `!r`, `!b`, `!d`) |
| **`Ctrl+Shift+M`** | Toggle **Smart Website Dark Mode** |
| **`Ctrl+S`** | **Save current webpage** as HTML |
| **`Ctrl+Shift+D`** | **Douse all other tabs** & trim RAM immediately |
| **`Ctrl+Shift+E`** | Open self-closing **Ghost Tab** |
| **`Ctrl+Shift+T`** | Reopen last closed tab |
| **`Ctrl+Shift+,`** | Toggle vertical / horizontal tab strip |
| **`Alt+T`** | Translate active page |
| **`Alt+P`** | Picture-in-Picture floating video |

## Screenshots

| **`100 / 100` Built-in AdBlock (`154k` rules)** | **In-Settings GitHub Self-Updater (`v1.2.0`)** |
| :---: | :---: |
| ![AdBlock Tester 100/100](screenshot/adblock-100.png) | ![In-Settings Self-Updater](screenshot/updates.png) |

| TUI Command Palette (`Ctrl+K`) | Live Search Autocomplete |
| :---: | :---: |
| ![TUI Command Palette](screenshot/palette.png) | ![Live Search Autocomplete](screenshot/search-suggest.png) |

| First-Run Intro | Settings & Arabic RTL |
| :---: | :---: |
| ![First-Run Intro](screenshot/intro.png) | ![Arabic RTL New Tab](screenshot/home-ar.png) |

| Classic Windows Setup Wizard | |
| :---: | :---: |
| ![Windows Setup Wizard](screenshot/setup-welcome.png) | |

---

## Levser vs Brave vs Google Chrome (Real Benchmark)

Measured side-by-side on the **same machine** with isolated clean profiles (`LEVSER_DATA=<temp>` for Levser, `--user-data-dir=<temp>` for Brave and Chrome), counting **every process in the entire process tree** (including all Chromium / WebView2 GPU, network, and renderer child processes):

> **Test Environment:** Windows 11 Home (Build 26300) · AMD Ryzen 5 5600 (6-Core) · 16 GB RAM  
> **Versions Tested:** **Levser Browser** vs **Brave v159.1.101.68** vs **Google Chrome v159.0.8154.113**  
> **Test Page:** `https://en.wikipedia.org/wiki/Rust_(programming_language)`

### Performance & Memory Benchmark

| Metric | **Levser Browser** | **Brave v159.1.101.68** | **Chrome v159.0.8154.113** | Levser Advantage |
| :--- | :---: | :---: | :---: | :--- |
| **App Disk Footprint** | **~4.0 MB** *(reuses Windows WebView2\*)* | **1,113.4 MB** (`1.11 GB`) | **535.1 MB** | **134× – 278× smaller** app binary |
| **Offline Installer Size** | **~4.6 MB** (`LevserBrowserSetup.exe`) | ~1.5 MB online stub *(~120+ MB DL)* | ~1.5 MB online stub *(~110+ MB DL)* | Fully offline `~4.6 MB` wizard |
| **Cold Launch to Window Visible** | **68 – 104 ms** *(avg ~82 ms)* | **276 – 474 ms** *(avg ~344 ms)* | **246 – 529 ms** *(avg ~352 ms)* | **~4.2× – 4.3× faster** startup |
| **New Tab Page — Processes** | **1 process** *(Native Rust Win32)* | **7 processes** | **14 processes** | **−86%** vs Brave · **−93%** vs Chrome |
| **New Tab Page — Private RAM** | **7.7 – 7.9 MB** | **344.5 – 344.8 MB** | **426.2 – 426.8 MB** | **−97.7%** vs Brave · **−98.2%** vs Chrome |
| **New Tab Page — Working Set** | **29.1 – 29.4 MB** | **473.9 – 612.7 MB** | **793.9 – 796.4 MB** | **−94.6%** vs Brave · **−96.3%** vs Chrome |
| **1 Web Tab (Wikipedia) — Processes** | **7 processes** *(incl. WebView2)* | **7 processes** | **13 processes** | **−46%** fewer processes vs Chrome |
| **1 Web Tab (Wikipedia) — Private RAM** | **238.1 MB** | **300.9 MB** | **447.7 MB** | **−20.9%** vs Brave · **−46.8%** vs Chrome |
| **1 Web Tab (Wikipedia) — Working Set** | **432.1 MB** | **519.0 MB** | **779.6 MB** | **−16.7%** vs Brave · **−44.6%** vs Chrome |

*\*Transparency note: Levser achieves its tiny `~4 MB` footprint by rendering the entire browser shell natively in Rust (Win32/GDI+) and reusing Microsoft's pre-installed Windows WebView2 Runtime for web rendering instead of bundling a separate `535 MB – 1.1 GB` Chromium copy. When a web page is opened, WebView2 processes are fully included in the memory measurements above.*

### Feature Comparison

| Feature | **Levser Browser v1.3.1** | **Brave Browser** | **Google Chrome** |
| :--- | :---: | :---: | :---: |
| **UI & Shell Language** | **100% Native Rust (Win32 + GDI+)** | C++ Chromium Views | C++ Chromium Views |
| **Built-in Ad & Tracker Blocker** | **Brave `adblock-rust` (`154,184` rules, `100/100`)** + YouTube engine | **Brave `adblock-rust`** (full lists) | None (requires extension; MV3 limits) |
| **Tab Tear-Off (Multi-Monitor)** | **Yes** (drag tab out -> independent window) | Yes | Yes |
| **In-Browser 1-Click Updater** | **Yes** (`Settings -> About/General`, SHA-256 verified) | Yes | Yes |
| **TUI Command Palette (`Ctrl+K`)** | **Yes** (commands, tabs, closed, bookmarks, `!bangs`) | No | No |
| **Smart Website Dark Mode** | **Yes** (`Ctrl+Shift+M`, skips already-dark sites) | Experimental flag | Experimental flag |
| **Chrome Web Store Extensions** | Supported (CRX3, `.crx`, unpacked) | Full native Chromium API | Full native Chromium API |
| **Lazy Web Engine on Startup** | **Yes** (`0 MB` web engine on Home) | No | No |
| **Auto Tab Sleep & RAM Ceiling** | **Yes** (`20s` sleep, `10m` unload, `500 MB` limit, `EmptyWorkingSet`) | Memory Saver | Memory Saver |
| **One-Click Douse All Tabs** | **Yes** (`Ctrl+Shift+D`) | No | No |
| **Self-Closing Ghost Tabs** | **Yes** (`Ctrl+Shift+E`, timer) | No (Private / Tor) | No (Incognito) |
| **Zero Telemetry / Crypto / AI Bloat** | **Clean & Zero Bloat** | Wallet, Leo AI, Rewards, News | Google telemetry & Gemini integration |
| **Cryptographic Build Attestation** | **Yes** (`gh attestation verify`) | Signed installer | Signed installer |

---

## Verify Release Integrity

Every official `v1.1.0+` release is built in public via GitHub Actions and attested cryptographically:

```powershell
gh attestation verify LevserBrowserSetup.exe --repo LevXDev/levser-browser
gh attestation verify Levser-Portable.zip --repo LevXDev/levser-browser
```

You can also compare local hashes against `SHA256SUMS.txt` attached to each release.

## Build from Source (Windows)

Requirements: Rust (`x86_64-pc-windows-msvc`), Windows 10/11, and Microsoft WebView2 Runtime (built into Windows 11).

```powershell
# Run all tests (adblock-rust, TUI palette fuzzy matching, search bangs, dictionary & shortcuts)
cargo test -p levser

# Build Levser.exe, LevserBrowserSetup.exe, and Levser-Portable.zip into dist\
.\build.ps1 -Test
```

See [ARCHITECTURE.md](ARCHITECTURE.md), [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md), and [CHANGELOG.md](CHANGELOG.md) for deeper technical details.

## Custom Adblock Filter Lists

Drop any Adblock Plus / EasyList / EasyPrivacy `.txt` filter file into:
`%LOCALAPPDATA%\Levser\adblock\` (or `data\adblock\` in Portable mode). Levser automatically compiles and caches a fast `engine.dat` binary snapshot on next launch.

## License

Licensed under the [MIT License](LICENSE). Uses [`adblock-rust`](https://github.com/brave/adblock-rust) (MPL-2.0) for ad and tracker blocking.
