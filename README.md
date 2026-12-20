# RustyFox

Native **Windows 11 ARM64** desktop email client built with **Rust 2024 + Tauri 2 + React 19**, featuring an open `.eml` filesystem Single Source of Truth, dual-path CJK full-text search, conversation mode, a global attachment center, and an embedded policy-gated MCP server.

## Highlights

- **IMAP + SMTP + LocalArchive** — Pure-Rust TLS (`rustls` + `rustls-native-certs`, zero OpenSSL), implicit TLS & STARTTLS, RFC 2971 IMAP ID handshake (163/126/yeah.net), real-time `IMAP IDLE` push, and bidirectional flag/move/folder writeback with offline retry queue.
- **Open `.eml` SSOT** — Every email lives as a plain RFC 5322 `.eml` file under `Mail/<account>/<folder>/<YYYY-MM>/` with NTFS-safe paths; SQLite WAL + FTS5 trigram is a rebuildable cache, and attachments are extracted on demand with Windows `:Zone.Identifier` (Mark of the Web).
- **Dual-Path CJK Search** — Full-text `FTS5 trigram` for 3+ character queries paired with `search_norm LIKE` fallback for 1–2 character Chinese terms, plus rich search DSL (`from:`, `to:`, `subject:`, `label:`, `has:attachment`, `is:unread`, `is:starred`, `after:`, `before:`).
- **Full Mail Workbench** — Multi-tab Thunderbird/Foxmail-inspired layout with Windows 11 Mica, Conversation Mode (thread aggregation & stacked reading), Global Attachment Center with 5 MB safe in-app preview (Image / PDF / Text, SVG source-isolated), multi-signature TipTap editor, Contacts & vCard (`.vcf`) import/export, inline `cid:` paste, persisted draft attachments, Undo Send, rules/filters & color labels.
- **System Tray & Native Notifications** — Close-to-tray background `IMAP IDLE`, dynamic unread count tooltip, and coalesced Windows native notifications.
- **Dual-Mode MCP Server** — Embedded localhost Streamable HTTP (`127.0.0.1:47291/mcp`) + standalone `rustyfox-mcp` stdio proxy exposing 19 email tools with default-deny write policy (`mcp_policy.toml`) and SQLite-backed hourly send rate limits.

## Architecture

| Component | Path | Description |
| --- | --- | --- |
| Core MIME / Search / Threading / Filters / vCard | `crates/rustyfox-core` | Pure-Rust parsing (GB18030/GBK/RFC 2047/2231/MUTF-7), `ammonia` HTML sanitizer, search DSL, filter engine, vCard 2.1–4.0 |
| Storage & `.eml` SSOT | `crates/rustyfox-storage` | SQLite WAL + FTS5 trigram, `EmlStore`, streaming `mbox` import/export, Windows Credential Manager |
| Protocol Engine | `crates/rustyfox-proto` | `async-imap` + `lettre` over `rustls`, two-phase UID sync, `IMAP IDLE`, SSRF-hardened remote image proxy |
| MCP Core & Binaries | `crates/rustyfox-mcp-core`, `rustyfox-mcp`, `rustyfox-cli` | 19 MCP tools, `axum` localhost server, stdio bridge, headless CLI |
| Desktop App | `apps/rustyfox-desktop` | Tauri 2 host (`77` IPC commands + `5` events) + React 19 + TypeScript + Vite |

See [`docs/FEATURE_MAPPING.md`](docs/FEATURE_MAPPING.md) for the complete UI-to-backend mapping.

## Building from Source (Windows 11 ARM64)

```powershell
# 1. Verify Rust workspace & Tauri host
.\scripts\cargo-arm64.ps1 test --workspace --target aarch64-pc-windows-msvc
.\scripts\cargo-arm64.ps1 test --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml --target aarch64-pc-windows-msvc

# 2. Frontend tests & production build
Set-Location apps\rustyfox-desktop
npm install
npm test
npm run build

# 3. Build Windows ARM64 desktop installer (NSIS)
cargo tauri build --target aarch64-pc-windows-msvc
```

## License

[MIT](LICENSE)
