# Changelog

All notable changes to **Levser Browser** are documented in this file.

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
