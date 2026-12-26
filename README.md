<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/rustyfox-lockup-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/rustyfox-lockup-light.svg" />
    <img alt="RustyFox" src="assets/brand/rustyfox-lockup-light.svg" width="280" height="60" />
  </picture>

  <p><strong>Native Windows 10/11 (x64 &amp; ARM64) desktop email client built with Rust 2024, Tauri 2, and React 19.</strong><br/>Open <code>.eml</code> storage, dual-path CJK search, persistent outbox, native motion, and a local policy-gated MCP server.</p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a> ·
    <a href="https://github.com/saladfinger123/rustyfox/releases/latest">Releases</a> ·
    <a href="CHANGELOG.md">Changelog</a> ·
    <a href="docs/DESIGN.md">Design Spec</a> ·
    <a href="skills/rustyfox/SKILL.md">Agent Skill</a>
  </p>

  <p>
    <img alt="Platform: Windows x64 & ARM64" src="https://img.shields.io/badge/Windows%2010%2F11-x64%20%7C%20ARM64-0B68B2?style=flat-square" />
    <img alt="Stack: Rust 2024 + Tauri 2 + React 19" src="https://img.shields.io/badge/Stack-Rust%20%2B%20Tauri%202%20%2B%20React%2019-161616?style=flat-square" />
    <img alt="MCP: 2025-11-25" src="https://img.shields.io/badge/MCP-2025--11--25%20(19%20tools)-C2410C?style=flat-square" />
    <img alt="License: MIT" src="https://img.shields.io/badge/License-MIT-4B5563?style=flat-square" />
  </p>
</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/workbench-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/workbench-light.png" />
    <img alt="RustyFox desktop mail workbench" src="assets/screenshots/workbench-light.png" width="100%" />
  </picture>
</p>

---

## Why RustyFox

Most desktop mail clients either ship an Electron runtime or lock your archive inside proprietary binary databases. RustyFox is engineered natively for **Windows 10/11 (`x86_64-pc-windows-msvc` & `aarch64-pc-windows-msvc`)** with zero OpenSSL dependency, plain `.eml` files on disk as the single source of truth, reliable offline-tolerant IMAP/SMTP delivery, and a default-read-only local MCP interface for AI assistants.

## Key Capabilities

### Reliable IMAP + SMTP & Persistent Outbox
- **Pure-Rust TLS (`rustls` + Windows native cert store)** — Supports Implicit TLS and STARTTLS, RFC 2971 IMAP `ID` handshakes (163 / 126 / yeah.net), real-time `IMAP IDLE` push with immediate connect catch-up, and staggered periodic full-reconcile timers.
- **Persistent Outbox across Desktop, MCP & CLI** — State machine (`scheduled → sending → sent → sent_copy_saved`, plus `failed` / `unknown` / `cancelled`) with backend `not_before` Undo Send, single-message "Send Now", strict SMTP outcome classification (never auto-resending indeterminate drops; never reporting failure once SMTP accepts), and `Message-ID`-deduplicated IMAP Sent copy upload.
- **Offline Retry Queue & StatusBar Drawer** — Transient network drops back off without burning the 5-attempt server-rejection limit; pending IMAP writes and failed/unknown outbox items are inspectable and retryable directly from the status bar.

### Open `.eml` Storage & Dual-Path CJK Search
- **Zero-Lock-In `.eml` SSOT** — Every message is atomically written as a standard RFC 5322 `.eml` file under `Mail/<account>/<folder>/<YYYY-MM>/` with NTFS-safe filenames. SQLite WAL + FTS5 is strictly a rebuildable index (`rustyfox-cli rebuild-index`), and server-side deletions move files into a 30-day local Quarantine (`Quarantine/<YYYY-MM-DD>/`).
- **Streaming Thunderbird `mbox` Migration** — Line-by-line `BufReader` import handles 20 GB+ archives, preserves `.sbd` folder hierarchies, and skips `X-Mozilla-Status: 0x0008` expunged ghosts.
- **Dual-Path CJK Full-Text Search** — Queries with 3+ characters hit SQLite `FTS5 trigram`; 1–2 character Chinese terms fall back to normalized `search_norm LIKE`. Supports scoped search (`Folder` / `Account` / `All`), list subject/snippet highlights, and DSL operators (`from:`, `to:`, `subject:`, `label:`, `has:attachment`, `is:unread`, `is:starred`, `after:`, `before:`).

### Desktop Workbench & Native Motion
- **Multi-Tab Workspace with Windows 11 Mica** — Unified Inbox, Conversation Mode, Global Attachment Center (5 MB safe in-app preview with MOTW `:Zone.Identifier` and dangerous-extension blocking), OTP / Magic-Link sticky bar, RFC 8058 one-click HTTPS unsubscribe, Contacts & vCard (`.vcf`), multi-signature TipTap composer, Move To… (`V`) with recent folders, and a 30-entry `Ctrl+Z` Undo Stack.
- **Zero-Dependency Native Motion** — Built purely on Web Animations API and `document.startViewTransition` with a 4-level user preference (`System` / `Full` / `Reduced` / `Off`): opaque ghost virtual-list exit/reflow, star burst, rolling unread badges, shared-element message title tab morph, circular button-origin theme reveal (with reading-pane `iframe` readiness sync), send envelope flight wired to SMTP acceptance, and active Inbox Zero stroke draw.
- **Bilingual Runtime & Installer (`en-US` / `zh-CN`)** — Instant language switching across UI, tray menu, native notifications, and file dialogs, paired with signed in-app updates (`tauri-plugin-updater` + minisign).

### Local Policy-Gated MCP (`2025-11-25`) & Agent CLI
- **Desktop-First Dual Transport** — Embedded loopback-only Streamable HTTP (`127.0.0.1:47291/mcp`) protected by constant-time Bearer token auth in Windows Credential Manager, plus standalone `rustyfox-mcp.exe` (`stdio`) that proxies to the running desktop app or falls back to direct SQLite WAL mode.
- **Default-Deny Write Policy** — Exposes 19 MCP tools (`ToolAnnotations` + `schemars` `outputSchema`) and 3 live `rustyfox://` resources. All write switches in `mcp_policy.toml` default to `false`, cannot be edited by any MCP tool, and enforce SQLite-backed rolling 1-hour send rate limits.

---

## Interface Gallery

<table>
  <tr>
    <td width="50%">
      <img alt="Light Mode Mail Workbench" src="assets/screenshots/workbench-light.png" width="100%" />
      <br /><sub><strong>Light Workbench</strong> — 3-pane layout, thread view, inline attachments &amp; crisp hairline chrome</sub>
    </td>
    <td width="50%">
      <img alt="Dark Mode Mail Workbench" src="assets/screenshots/workbench-dark.png" width="100%" />
      <br /><sub><strong>Dark Workbench</strong> — Neutral 5-tier dark surfaces &amp; dark-adapted HTML reading pane</sub>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img alt="Simplified Chinese UI" src="assets/screenshots/workbench-zh-dark.png" width="100%" />
      <br /><sub><strong>Native Bilingual UI (<code>zh-CN</code>)</strong> — Unified Inbox, CJK search &amp; localized folder hierarchy</sub>
    </td>
    <td width="50%">
      <img alt="Unified Command Palette" src="assets/screenshots/command-palette-dark.png" width="100%" />
      <br /><sub><strong>Unified Command Palette (<code>Ctrl+K</code>)</strong> — Search mail, contacts, attachments &amp; slash actions</sub>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img alt="Compose Tab" src="assets/screenshots/compose-light.png" width="100%" />
      <br /><sub><strong>Multi-Tab Composer</strong> — TipTap rich text, recipient pills, signatures &amp; persistent Undo Send</sub>
    </td>
    <td width="50%">
      <img alt="MCP Security & Policy Console" src="assets/screenshots/mcp-security-light.png" width="100%" />
      <br /><sub><strong>Local MCP Console</strong> — Loopback endpoint, Bearer token, default-deny switches &amp; audit log</sub>
    </td>
  </tr>
</table>

---

## Quick Start

### Install on Windows 10/11 (x64 & ARM64)
Download the latest signed unified installer from [GitHub Releases](https://github.com/saladfinger123/rustyfox/releases/latest):
- **x64 (Intel / AMD)**: `RustyFox_<version>_x64-setup.exe`
- **ARM64 (Snapdragon / Windows on ARM)**: `RustyFox_<version>_arm64-setup.exe`

Each installer bundles the desktop app (`rustyfox.exe`) together with `rustyfox-cli.exe` and `rustyfox-mcp.exe` on your user `PATH`, and supports signed in-app updates via dual-arch `latest.json`.

### Try Demo Mode Locally
Launch RustyFox with its built-in isolated demo mailbox (multi-message threads, GB18030/CJK invoice with attachments, `LocalArchive`, audit logs, and live localhost MCP):

```powershell
$env:RUSTYFOX_DEMO_DATA = "1"
.\apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\rustyfox.exe
```

## Architecture

| Component | Path | Description |
| --- | --- | --- |
| Core MIME / Search / Threading / Filters / OTP / vCard | `crates/rustyfox-core` | Pure-Rust parsing (GB18030/GBK/RFC 2047/2231/MUTF-7), `ammonia` HTML sanitizer, search DSL, OTP/magic-link & RFC 8058 extractors, filter engine, vCard 2.1–4.0 |
| Storage & `.eml` SSOT | `crates/rustyfox-storage` | SQLite WAL + FTS5 trigram, atomic `EmlStore` + 30-day Quarantine, persistent Outbox state machine, streaming `mbox` import/export, Windows Credential Manager |
| Protocol Engine | `crates/rustyfox-proto` | `async-imap` + `lettre` over `rustls`, two-phase UID sync, `IMAP IDLE` catch-up, unified Outbox delivery & `Message-ID` dedup APPEND, SSRF-hardened remote image & unsubscribe HTTP clients |
| MCP Core & Binaries | `crates/rustyfox-mcp-core`, `rustyfox-mcp`, `rustyfox-cli` | `rmcp` 19 MCP tools (`ToolAnnotations` + `outputSchema`), Streamable HTTP/SSE subscriptions, stdio proxy, headless CLI (`--json`) |
| Desktop App | `apps/rustyfox-desktop` | Tauri 2 host (`108` typed IPC commands + events) + React 19 + TypeScript + Vite + zero-dependency native motion (`src/motion/`) |

See [`docs/FEATURE_MAPPING.md`](docs/FEATURE_MAPPING.md) and [`skills/rustyfox/SKILL.md`](skills/rustyfox/SKILL.md) for the complete UI-to-backend mapping and AI agent integration guide.

## Building & Releasing (Windows x64 & ARM64)

```powershell
# 1. Full local verification gate (clippy, cargo-deny, cargo-machete, nextest, frontend build/Vitest & UI hygiene)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/check-all.ps1

# 2. Standardized dual-arch Windows release build (signed x64 + ARM64 NSIS installers + CLI/MCP sidecars), PE checks, app-replay gates & dual-arch updater manifest
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/release-windows.ps1 -Version 0.2.0 -Arch all -DryRun
```

## License

[MIT](LICENSE)
