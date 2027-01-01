# RustyFox (`AGENTS.md`)

> Native **Windows 10/11 (`x86_64-pc-windows-msvc` & `aarch64-pc-windows-msvc`)** desktop email client written in **Rust + Tauri 2 + React 19/TypeScript**, combining Foxmail-familiar desktop ergonomics, zero-lock-in open `.eml` storage, Thunderbird `mbox` streaming migration, and dual-mode MCP (`Streamable HTTP` + `stdio`).

---

## 1. Non-Negotiable Product & Architecture Boundaries

1. **Protocols — IMAP + SMTP only**:
   - **Never add POP3** or **Tencent Exmail (腾讯企业邮箱)** fields, presets, UI options, or protocol branches.
   - Pure-Rust TLS (`rustls` + `rustls-native-certs` / Windows cert store); no OpenSSL.
   - Maintain NetEase (`163.com`, `126.com`, `vip.163.com`, `yeah.net`) RFC 2971 IMAP `ID` handshake (`send_imap_id = true`) and Gmail `auto_append_sent = false`.

2. **Primary Storage — Standard `.eml` Directory Tree as Single Source of Truth**:
   - Never store emails as opaque/hash-only blobs or proprietary binary boxes.
   - Canonical layout: `<data_dir>/Mail/<account_slug>/<folder_segments...>/<YYYY-MM>/<ts>_<id>.eml`.
   - Filenames must stay strictly Windows NTFS-safe (no Unix Maildir `:2,S` colons, no reserved device names, no path traversal).
   - Attachments are extracted on-demand from `.eml` (`rustyfox_core::eml::extract_attachment_bytes`) — do not duplicate attachment bytes on disk.
   - SQLite (`rustyfox.db`) stores metadata, flags, dual-path CJK FTS5 search index, drafts, and `mcp_audit_log`, and must remain fully reconstructible via `rebuild-index`.
   - `messages.imap_uid` is nullable with a partial unique index (`WHERE imap_uid IS NOT NULL`) so offline `LocalArchive` messages coexist with online IMAP accounts.
   - `import-mbox` must remain line-by-line streaming via `BufReader` (must handle 20 GB+ single-file Thunderbird archives without loading files into memory), preserve `.sbd` folder hierarchy, parse `X-Mozilla-Status` (skip `0x0008` expunged ghosts), and commit SQLite/FTS5 in batches (500–1,000 rows).

3. **CJK Dual-Path Search**:
   - Terms with `>= 3` characters run against SQLite FTS5 `trigram` (`messages_fts`).
   - Terms with `1–2` characters (including 1-char and 2-char Chinese queries) run against normalized `messages.search_norm LIKE` fallback.
   - Keep both paths covered when modifying search parsing or schema.

4. **Dual-Mode MCP Security & Concurrency**:
   - Desktop app embeds localhost-only Streamable HTTP (`127.0.0.1:47291/mcp` + `/health`) protected by constant-time Bearer token auth (`WindowsCredentialStore` key `mcp:bearer_token`). Reject any non-loopback bind address.
   - `rustyfox-mcp.exe` (`stdio`) probes `127.0.0.1:47291/health` first and proxies to the running desktop app; only falls back to direct SQLite WAL mode when desktop is not running (or `RUSTYFOX_MCP_STANDALONE=1`).
   - All write switches in `mcp_policy.toml` default to `false`. High-risk switches (`allow_send`, `allow_delete`, `allow_permanent_delete`) accept tri-state `false` / `"ask"` / `true` (unknown strings fail closed); `limits.approval_timeout_secs` defaults to `55` (`15..=300`, out-of-range fails closed). `"ask"` requires interactive desktop approval with SHA-256 content/target hash binding and returns `approval_unavailable` (never degrading to allow) when desktop is not running or in standalone mode.
   - **Never expose any MCP tool that edits `mcp_policy.toml` or approves requests**. Policy changes happen only in desktop UI or by editing the file directly; approvals happen only via desktop UI IPC.
   - `max_sends_per_hour` is enforced by rolling 1-hour aggregation over SQLite `mcp_audit_log` (never process-local in-memory counters).

5. **MCP & Agent Skill Sync (Permanent Release Rule)**:
   - Every release MUST keep the MCP server (`rustyfox-mcp-core`, `rustyfox-mcp`) and the single-source skill (`skills/rustyfox/SKILL.md`, embedded into both `rustyfox-mcp` and Desktop) in sync, including tool names, permissions, search operators, and version (`scripts/release-windows.ps1` bumps and checks `skills/rustyfox/SKILL.md` alongside the Cargo/Tauri/npm manifests; `check-all.ps1` and CI fail on drift).
   - Whenever adding or changing a user-facing capability, evaluate whether AI agents should also access it via MCP; if intentionally omitted (e.g., policy modification, credential/account deletion, or destructive bulk ops), record the reason in `docs/FEATURE_MAPPING.md` or the PR/release notes.
   - Desktop, `rustyfox-mcp`, and `rustyfox-cli` MUST share `rustyfox_storage::resolve_default_data_dir` so all three resolve the exact same data directory; standalone MCP must never create an empty database or `Mail/` directory on missing data.

6. **Anti-AI-Slop Desktop UI (`docs/DESIGN.md`)**:
   - Macro-inspired 5-tier neutral Light (`#F5F5F5`/`#FCFCFC`/`#FFFFFF`) & Dark (`#0E0E0E`/`#121212`/`#191919`) surfaces with persisted `Light` / `Dark` / `System` theme switching, 1px crisp edge-to-edge hairlines, restrained Macro Blue (default) or Rust-Fox Copper accents, and Thunderbird-style multi-tab workspace (`mail`, `message`, `compose`, `filters_labels`, `accounts_archive`, `mcp`).
   - **Forbidden**: CSS gradients, purple/indigo AI palettes, `backdrop-filter`/fake glass inside content panes (native Windows 11 Mica applies only to outer frame/sidebar via `window-vibrancy`), `Sparkles`/`Wand2`/`Bot` icons, SaaS card-in-card nesting, heavy drop shadows (`shadow-xl`/`2xl`), oversized `rounded-2xl`/`3xl`.
   - Reading pane `<iframe>` must enforce strict CSP (`default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'`), route `mailto:` clicks to an in-app Compose tab, and route external `http(s)` links to the system default browser via `open_external_url`.
   - Always pass `uv run python scripts/check_ui_hygiene.py`.
   - **No `Foxmail` brand text in UI/docs/presets**: Keep `"foxmail.com"` only inside `crates/rustyfox-core/src/presets.rs` `domains` array for silent QQ server auto-detection.

---

## 2. Repository Layout

```text
Cargo.toml                          # Root workspace (6 crates, Rust edition 2024, MSRV 1.98)
crates/
  rustyfox-core/                    # Models, 12 IMAP+SMTP presets, MIME/RFC2047/2231/GB18030, search DSL, threading, ammonia HTML, .eml parser
  rustyfox-storage/                 # SQLite WAL + FTS5 trigram, EmlStore (.eml SSOT), streaming mbox/eml import/export + rebuild-index, Windows Credential Manager
  rustyfox-proto/                   # rustls TLS, async-imap (RFC 2971 ID, MUTF-7, IDLE), lettre SMTP, incremental UID sync
  rustyfox-mcp-core/                # mcp_policy.toml loader, 24 MCP tools + 4 rustyfox:// resources (+ 2 templates), SQLite audit/rate-limit, axum localhost HTTP server
  rustyfox-mcp/                     # Standalone stdio MCP binary (desktop-first HTTP proxy -> WAL fallback)
  rustyfox-cli/                     # CLI: add-account, list-accounts, search, import-mbox, import-eml, export-mbox, rebuild-index, send, sync
apps/
  rustyfox-desktop/                 # Tauri 2 desktop app (excluded from root Cargo workspace; has own src-tauri/Cargo.toml)
    src/                            # React 19 + TypeScript + Vite UI (tokens.css, ReadingPane, ComposeTab, McpDrawer, AccountAndArchiveDrawer, CommandPalette)
    src-tauri/                      # Tauri 2 Rust host, window-vibrancy Mica, tauri-plugin-decorum Snap Layouts, embedded HTTP MCP server
docs/
  DESIGN.md                         # UI tokens, layout, anti-AI-slop rules
  toolchain-audit.md                # Windows ARM64 & WSL2 environment audit
  foxmail-spec/                     # Clean-room specs extracted via morluto/rea
specs/
  oracles/                          # rust-anything unit gates: mime-headers, search-query
  app-gates/                        # rust-anything whole-app gates: mail-send, mcp-policy
scripts/
  cargo-arm64.ps1                   # Wrapper that prepends ~/.cargo/bin + VS 2022 ARM64 clang to PATH
  verify_pe_arm64.py                # Verifies PE Machine == 0xAA64 (--arch arm64) or 0x8664 (--arch x64)
  release-windows.ps1               # Dual-architecture (arm64/x64/all) signed NSIS release + updater manifest script
  check_ui_hygiene.py               # Static anti-AI-slop linter for apps/rustyfox-desktop/src
  bootstrap-env.ps1 / setup-rea-wsl.sh
samples/                            # Gitignored local reference installers (never commit)
```

---

## 3. Host Environment & Common Commands

- **Host split**: All Rust, Tauri, Vite, and `rust-anything` builds/tests run **natively on Windows 11 ARM64** (PowerShell 5.1 — use `;` / newlines + `$LASTEXITCODE`, never bash `&&`). WSL2 `Ubuntu-24.04` was only used for Phase 1 `morluto/rea`; do not install or run Rust toolchains in WSL2.
- **ARM64 `clang` requirement**: `ring v0.17.14` requires `clang.exe` on `aarch64-pc-windows-msvc`. Always invoke Cargo through `.\scripts\cargo-arm64.ps1` (which prepends `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin`).
- **Python**: Always invoke via `uv run python ...`.

### Rust Workspace Checks & Tests
```powershell
.\scripts\cargo-arm64.ps1 clippy --workspace --all-targets --target aarch64-pc-windows-msvc '--' -D warnings
.\scripts\cargo-arm64.ps1 test --workspace --target aarch64-pc-windows-msvc
.\scripts\cargo-arm64.ps1 build --release --target aarch64-pc-windows-msvc --bin rustyfox-cli --bin rustyfox-mcp
```

### Desktop App (Frontend + Tauri ARM64 + NSIS)
```powershell
# Frontend typecheck, bundle & anti-AI-slop lint
Set-Location apps\rustyfox-desktop; npm run build
Set-Location ..\..; uv run python scripts/check_ui_hygiene.py

# Tauri Rust backend lint
.\scripts\cargo-arm64.ps1 clippy --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml --all-targets --target aarch64-pc-windows-msvc '--' -D warnings

# Native Windows ARM64 release + NSIS installer (WiX MSI does not support ARM64)
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin;$env:PATH"
Set-Location apps\rustyfox-desktop
cargo tauri build --target aarch64-pc-windows-msvc --bundles nsis

# Verify PE 0xAA64 headers
Set-Location ..\..
uv run python scripts/verify_pe_arm64.py `
  target\aarch64-pc-windows-msvc\release\rustyfox-cli.exe `
  target\aarch64-pc-windows-msvc\release\rustyfox-mcp.exe `
  apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\rustyfox.exe
```

### Demo Mode & Headless Visual Verification
- Run desktop with built-in demo dataset (multi-message thread, GB18030/CJK invoice + attachments, `LocalArchive` item, audit logs, live `127.0.0.1:47291/mcp`):
  ```powershell
  $env:RUSTYFOX_DEMO_DATA = "1"
  .\apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\rustyfox.exe
  ```
- When capturing headless Edge screenshots (`msedge.exe --headless=new --screenshot=...`), always pass an isolated temporary `--user-data-dir` and run with `Start-Process -Wait`. Preview URL supports `?theme=dark&density=compact&drawer=mcp|account|archive&tab=compose&layout=bottom&cmdk=1&accent=blue`.

### `rust-anything` Behavioral Gates
```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
rust-anything app replay specs/app-gates/mail-send --build target/aarch64-pc-windows-msvc/release/rustyfox-cli.exe
rust-anything app replay specs/app-gates/mcp-policy --build target/aarch64-pc-windows-msvc/release/rustyfox-mcp.exe
```
*(When re-recording `app-gates`, keep ephemeral SQLite/`Mail/` directories outside the case CWD so `rust-anything` validates deterministic `--db-dump` JSON and `--effects smtp,smtp-raw` instead of byte-diffing binary SQLite pages.)*

---

## 4. Known Implementation Gotchas

- **Never call `window.create_overlay_titlebar()` from `tauri-plugin-decorum`**: It injects a fixed full-width `z-index: 100` `32px` drag overlay that blocks all custom titlebar buttons. Keep `tauri_plugin_decorum::init()` registered and invoke `plugin:decorum|show_snap_overlay` on Maximize hover instead; place `data-tauri-drag-region` strictly on empty `.rf-drag-spacer` elements, never wrapping buttons/tabs/inputs.
- **`rusqlite::Connection` is `!Send`**: Never hold a `StorageStore` lock or value across `.await` points in `axum` handlers or async Tauri commands; open/scope `StorageStore` synchronously before and after `.await`, or run blocking storage work inside `tokio::task::spawn_blocking`.
- **`async-imap 0.11` (`runtime-tokio`)**: Uses `tokio::io::AsyncRead` / `AsyncWrite` directly — do not wrap streams with `tokio-util` `.compat()`.
- **`react-resizable-panels` v4**: Exports `Group`, `Panel`, `Separator` with `orientation="horizontal" | "vertical"`. Numeric sizes (`defaultSize={360}`) mean pixels; percentage sizes must be strings (`defaultSize="34%"`).
- **Dark-mode email HTML & native controls**: Keep `color-scheme: dark` on `:root[data-theme="dark"]` and dark reading-pane `<iframe>` `<html>`, `accent-color: var(--accent)` on checkboxes, and dark table-header overrides inside the iframe CSS so legacy `bgcolor` email tables remain legible.
- **`rust-anything` oracle crates on Windows ARM64**: Keep `default = []` (disabling `global-allocator`) in `specs/oracles/*/rust/*/Cargo.toml` to avoid `rusty_alloc` thread-teardown crashes (`0xc0000409`) on Windows ARM64.
- **`apps/rustyfox-desktop/src-tauri` is excluded from root `Cargo.toml`**: Changes to `crates/*` require checking both the root workspace and `--manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml`.
