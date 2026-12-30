# Changelog

All notable changes to **Levser Browser** are documented in this file.

## [1.2.0] - 2026-12-30

### Added
- **Tab Tear-Off to New Window (Multi-Monitor Ready)** — Drag any tab down out of the horizontal or vertical tab strip to detach it into a new independent Levser window positioned right where you drop it (including across dual/multi-monitor setups). Shares your profile, logins, cookies, and extensions seamlessly without clobbering the main window's session; dragging a single-tab window smoothly hands off to native Windows window movement. Also available via tab right-click (**Move tab to new window**) and `Ctrl+K` Command Palette.
- **In-Settings 1-Click Self-Updater (`Settings -> General` & `Settings -> About` & `Ctrl+K`)** — Added a dedicated **Levser Updates** section showing live status (`Check for updates`, `Checking…`, `Levser is up to date (v1.2.0)`, or `Install vX.Y.Z`) that fetches releases directly from GitHub, verifies the `SHA-256` digest, and silently updates & relaunches Levser in-place via `LevserBrowserSetup.exe --update`.

### Changed & Improved
- **Brave `adblock-rust` Upgraded to `154,184` Official Filter Rules (`100/100` on `adblock-tester.com`)** — Replaced the legacy `3,749`-rule list with the complete official **EasyList + EasyPrivacy + uBlock Origin (Filters, Quick Fixes, Privacy, Unbreak) + Peter Lowe** bundle compressed to `1.36 MB` (`assets/filters.gz`), achieving a verified **100/100 (11 services, 22 checks)** score out of the box with zero extensions installed.
- **Subdocument (`<iframe>`) & `<object>`/`<embed>` Ad Blocking** — Network interception now inspects `Sec-Fetch-Dest` and HTTP methods (`GET`/`POST`) to block ad iframes, Flash/object ads, and `$method=` tracker rules while preserving all main-frame navigations.
- **Deep YouTube Ad & Anti-Adblock Engine** — Upgraded YouTube pre-execution JSON scrubbing across `ytInitialPlayerResponse`, `ytInitialData`, `JSON.parse`, `window.fetch` (`/youtubei/v1/player`, `get_watch`, `next`, `browse`, `search`, `reel`), `XMLHttpRequest`, blank-iframe bypass protection, `onAbnormalityDetected` neutralization, Shorts ad stripping, and a `MutationObserver` fallback skipper that cleanly restores the user's real mute & playback-speed state.
- **Faster Gmail Icons & Tighter RAM Ceiling** — Fast-passed trusted static icon/avatar/font CDNs (`ssl.gstatic.com`, `fonts.gstatic.com`, `lh3-lh6.googleusercontent.com`, `avatars.githubusercontent.com`), tightened WebView2 process/V8/MSE memory flags (`--renderer-process-limit=4 --js-flags=--max-old-space-size=256 --mse-video-buffer-size-limit-mb=32`), and added automatic idle working-set trimming when over the RAM ceiling.

## [1.1.0] - 2026-12-26

### Added
- **Keyboard-Native TUI Command Palette (`Ctrl+K`)** — Inspired by fast terminal UIs (`awesometui`), rendered natively in Rust with zero web-engine memory overhead. Fuzzy-searches across all browser commands, open tabs (with live `active` / `asleep` / `pinned` badges), recently closed tabs, bookmarks, and instant web/bang search — with color-coded `[CMD]`, `[TAB]`, `[REC]`, `[BM]`, `[WEB]` pills, shortcut keycaps, and live RAM/tab telemetry.
- **Smart Website Dark Mode (`Ctrl+Shift+M`)** — Automatically darkens bright light-mode websites on load and live across open tabs while intelligently detecting and leaving already-dark sites (`color-scheme: dark`, `data-theme="dark"`, `.dark` classes, dark computed backgrounds) completely untouched. Available in `Ctrl+K`, Main Menu, and `Settings -> Appearance`.
- **Quick Search `!Bangs` & Custom Search Engines** — Type `!g`, `!ddg`, `!b`, `!gh`, `!yt`, `!w`, `!r`, or `!d` in the address bar or `Ctrl+K` palette for instant targeted search, or configure any custom search engine template (`{q}` or `%s`, e.g., Kagi, SearXNG, Perplexity) under `Settings -> General -> Custom search engine`.
- **Save Web Page as HTML (`Ctrl+S`)** — Captures the rendered DOM of the active web page and opens the native Windows Save As dialog to export standalone `.html` files.
- **Right-Click Selected Text Translation** — Select any text on a webpage and choose `Translate "..."` directly from the context menu for an instant background translation dialog with detected source language, phonetics, and dictionary entries.
- **Tab Strip Power Controls** — Right-clicking any tab now includes **Reopen closed tab (`Ctrl+Shift+T`)**, **Close tabs to the right**, and **Close tabs to the left** (while protecting pinned tabs and active downloads, and preserving closed tabs in reopen history).
- **One-Key RAM Douse Shortcut (`Ctrl+Shift+D`)** — Instantly suspends all eligible background tabs and trims process memory from anywhere in the browser.
- **Public GitHub Actions CI & Cryptographic Build Provenance** — Added `.github/workflows/ci.yml` running `cargo test -p levser`, building all Windows release artifacts on `windows-latest`, generating `SHA256SUMS.txt`, and attesting releases with `actions/attest-build-provenance@v2` (`gh attestation verify`).
- **Developer Documentation** — Added `ARCHITECTURE.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `CHANGELOG.md`.

### Changed
- **Address Bar & Palette Shortcuts** — `Ctrl+K` now opens/toggles the TUI Command Palette; `Ctrl+L`, `Alt+D`, and `F6` continue to focus the address bar.
- **Shortcuts Reference (`Settings -> Shortcuts`)** — Expanded to 20 documented keyboard shortcuts including `Ctrl+K`, `Ctrl+S`, `Ctrl+Shift+M`, and `Ctrl+Shift+D`.
- **6-Language Dictionary (`assets/lang.txt`)** — Added complete translations across English, Indonesian, Spanish, Simplified Chinese, Arabic (RTL), and Vietnamese for all v1.1.0 features.

## [1.0.0] - 2026-12-24

### Added
- Initial public release of **Levser Browser** written natively in Rust (Win32 + GDI+) with lazy Microsoft WebView2 rendering.
- Integrated **Brave `adblock-rust` (`0.14`)** with `3,749+` built-in filter rules, custom `.txt` filter list loading, binary `.dat` cache, and site-specific cosmetic CSS hiding.
- Aggressive low-RAM engine (`~7.8 MB` on start page, `20s` auto-sleep, `10m` unload, `500 MB` RAM ceiling, `EmptyWorkingSet` trimming).
- Full Chrome Web Store & CRX3 / unpacked developer extension support.
- Classic multi-step Windows Setup Wizard (`LevserBrowserSetup.exe`, `4.6 MB` offline) and Portable build (`Levser-Portable.zip`).
- Live search autocomplete, Encrypted DNS (DoH), Ghost self-closing tabs (`Ctrl+Shift+E`), 12 themes + AMOLED black, 6 languages including Arabic RTL, Reader Mode, Picture-in-Picture, and built-in media downloader.
