# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `1.1.x` | Yes |
| `< 1.1.0` | Please upgrade to the latest release |

## Verifying Official Release Binaries

Starting with **v1.1.0**, official Levser Browser releases are built publicly in GitHub Actions and paired with cryptographic **GitHub Build Provenance Attestations** and `SHA256SUMS.txt`.

### 1. Verify Build Provenance (Recommended)

Requires the [GitHub CLI (`gh`)](https://cli.github.com/):

```powershell
gh attestation verify LevserBrowserSetup.exe --repo LevXDev/levser-browser
gh attestation verify Levser.exe --repo LevXDev/levser-browser
gh attestation verify Levser-Portable.zip --repo LevXDev/levser-browser
```

### 2. Verify SHA-256 Checksum

```powershell
Get-FileHash .\LevserBrowserSetup.exe -Algorithm SHA256
# Compare with SHA256SUMS.txt from the GitHub Release page
```

## Security & Privacy Guarantees

- **Zero Telemetry:** Levser collects no analytics, crash dumps, or browsing telemetry.
- **No Unsolicited Network Calls:** Optional auto-update checks query only the official GitHub Releases API and validate the SHA-256 digest before downloading any installer.
- **Local-Only Profile Data:** Bookmarks, settings, and history stay in `%LOCALAPPDATA%\Levser` (or `data\` in Portable mode). Credentials managed by WebView2 are encrypted using Windows DPAPI.
- **Private & Ghost Tabs:** Private windows and self-closing Ghost Tabs (`Ctrl+Shift+E`) do not write history, bookmarks suggestions, or site exceptions to disk, and never send keystrokes to web suggestion endpoints.

## Reporting a Vulnerability

If you discover a security vulnerability in Levser Browser:

1. **Do not** open a public issue with exploit details.
2. Report privately via [GitHub Security Advisories](https://github.com/LevXDev/levser-browser/security/advisories/new) on `LevXDev/levser-browser`.
3. Include reproduction steps, affected version, and potential impact.

We aim to acknowledge reports within 48 hours and release a fix as promptly as possible.
