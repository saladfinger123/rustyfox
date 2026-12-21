<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/rustyfox-lockup-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/rustyfox-lockup-light.svg" />
  <img alt="RustyFox" src="assets/brand/rustyfox-lockup-light.svg" width="264" height="56" />
</picture>

English | [简体中文](README.zh-CN.md)

Native **Windows 11 ARM64** desktop email client written in **Rust 2024 + Tauri 2 + React 19**, featuring an open `.eml` filesystem Single Source of Truth, dual-path CJK full-text search, conversation mode, a global attachment center, and an embedded policy-gated MCP `2025-11-25` server.

## Highlights

- **IMAP + SMTP + LocalArchive** — Pure-Rust TLS (`rustls` + `rustls-native-certs`, zero OpenSSL), implicit TLS & STARTTLS, RFC 2971 IMAP ID handshake (163/126/yeah.net), real-time `IMAP IDLE` push, and bidirectional flag/move/folder writeback with offline retry queue.
- **Open `.eml` SSOT** — Every email lives as a plain RFC 5322 `.eml` file under `Mail/<account>/<folder>/<YYYY-MM>/` with NTFS-safe paths; SQLite WAL + FTS5 trigram is a rebuildable cache, and attachments are extracted on demand with Windows `:Zone.Identifier` (Mark of the Web).
- **Dual-Path CJK Search** — Full-text `FTS5 trigram` for 3+ character queries paired with `search_norm LIKE` fallback for 1–2 character Chinese terms, plus rich search DSL (`from:`, `to:`, `subject:`, `label:`, `has:attachment`, `is:unread`, `is:starred`, `after:`, `before:`).
- **Full Mail Workbench** — Multi-tab desktop layout with Windows 11 Mica, Conversation Mode (thread aggregation & stacked reading), Global Attachment Center with 5 MB safe in-app preview (Image / PDF / Text, SVG source-isolated), multi-signature TipTap editor, Contacts & vCard (`.vcf`) import/export, inline `cid:` paste, persisted draft attachments, Undo Send, rules/filters, color labels, and signed in-app online updates (`tauri-plugin-updater` + minisign).
- **System Tray & Native Notifications** — Close-to-tray background `IMAP IDLE`, dynamic unread count tooltip, and coalesced Windows native notifications.
- **Bilingual UI & Installer (`zh-CN` / `en-US`)** — Switchable Simplified Chinese / English runtime interface (with OS locale auto-detection, live tray menu/tooltip/notification switching, and localized file dialogs) plus a bilingual NSIS installer (`English` / `SimpChinese`).
- **Dual-Mode MCP Server (`rmcp` `2025-11-25`) & Agent CLI** — Embedded localhost Streamable HTTP (`127.0.0.1:47291/mcp`) + standalone `rustyfox-mcp` stdio proxy exposing 19 email tools with `ToolAnnotations`, `schemars` `outputSchema`, default-deny write policy (`mcp_policy.toml`), SQLite-backed hourly send rate limits, and live `IMAP IDLE` resource subscriptions (`rustyfox://mailbox/inbox`, `rustyfox://account/{account_id}/inbox`), paired with `rustyfox-cli --json` and [`skills/rustyfox/SKILL.md`](skills/rustyfox/SKILL.md).

## Architecture

| Component | Path | Description |
| --- | --- | --- |
| Core MIME / Search / Threading / Filters / vCard | `crates/rustyfox-core` | Pure-Rust parsing (GB18030/GBK/RFC 2047/2231/MUTF-7), `ammonia` HTML sanitizer, search DSL, filter engine, vCard 2.1–4.0 |
| Storage & `.eml` SSOT | `crates/rustyfox-storage` | SQLite WAL + FTS5 trigram, `EmlStore`, streaming `mbox` import/export, Windows Credential Manager |
| Protocol Engine | `crates/rustyfox-proto` | `async-imap` + `lettre` over `rustls`, two-phase UID sync, `IMAP IDLE`, SSRF-hardened remote image proxy |
| MCP Core & Binaries | `crates/rustyfox-mcp-core`, `rustyfox-mcp`, `rustyfox-cli` | `rmcp` 19 MCP tools (`ToolAnnotations` + `outputSchema`), Streamable HTTP/SSE subscriptions, stdio bridge, headless CLI (`--json`) |
| Desktop App | `apps/rustyfox-desktop` | Tauri 2 host (`84` IPC commands + `7` events) + React 19 + TypeScript + Vite |

See [`docs/FEATURE_MAPPING.md`](docs/FEATURE_MAPPING.md) and [`skills/rustyfox/SKILL.md`](skills/rustyfox/SKILL.md) for the complete UI-to-backend mapping and agent integration guide.

## Building & Releasing (Windows 11 ARM64)

```powershell
# 1. Full local verification gate (clippy, deny, machete, nextest, frontend + UI hygiene)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/check-all.ps1

# 2. Standardized ARM64 release build (unified NSIS installer bundling Desktop + CLI + MCP), PE 0xAA64 check, app-replay gates, and updater staging
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/release-arm64.ps1 -Version 0.0.4 -DryRun
```

## License

[MIT](LICENSE)
