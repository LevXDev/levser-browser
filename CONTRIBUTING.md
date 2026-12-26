# Contributing to Levser Browser

Thank you for your interest in contributing to **Levser Browser**! Every bug report, performance improvement, translation, and feature pull request is welcome.

## Development Prerequisites

- **OS:** Windows 10 or Windows 11 (x64)
- **Toolchain:** Rust `stable` (`x86_64-pc-windows-msvc`) with MSVC Build Tools
- **Runtime:** Microsoft Edge WebView2 Runtime (pre-installed on Windows 11)

## Quick Start

```powershell
git clone https://github.com/LevXDev/levser-browser.git
cd levser-browser

# Run the complete unit test suite
cargo test -p levser

# Launch a debug build
cargo run -p levser

# Build full release binaries (Levser.exe, LevserBrowserSetup.exe, Levser-Portable.zip)
.\build.ps1 -Test
```

## Coding Guidelines

1. **Keep the UI 100% Native Rust:** Avoid pulling in Electron, heavy web UI frameworks, or unnecessary dependencies. Levser's speed and `~4 MB` footprint depend on staying lean.
2. **Never Block the UI Thread:** All network requests, adblock compilation, translation lookups, media probes, and file imports must run on worker threads and communicate back via `mpsc` channels + `PostMessageW`.
3. **Preserve Event-Queue Borrow Safety:** Never hold a borrow of `APP` across a modal dialog or re-entrant Win32 call; enqueue `Ev` / `Modal` items instead.
4. **Update All 6 Languages in `assets/lang.txt`:** Every string passed to `tr("...")` or `trf("...")` must exist in `assets/lang.txt` with all 6 pipe-separated columns (`Indonesian|English|Spanish|Chinese|Arabic|Vietnamese`) and matching `{}` placeholders. Run `cargo test -p levser` to verify (`kamus_lengkap` and `semua_kunci_ada` enforce this automatically).
5. **Write Tests for New Logic:** Add unit tests in the relevant module (`palette.rs`, `store.rs`, `adblock.rs`, `app.rs`, `translate.rs`, etc.) for any new feature or bug fix.

## Pull Request Checklist

- [ ] `cargo test -p levser` passes with zero warnings and zero failures.
- [ ] `.\build.ps1` succeeds cleanly.
- [ ] New UI strings are added to `assets/lang.txt` for all 6 languages.
- [ ] No private credentials, local paths, or telemetry were introduced.
- [ ] `CHANGELOG.md` updated if the change is user-facing.
