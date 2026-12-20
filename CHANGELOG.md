# Changelog

## [0.0.2] - 2026-12-20

### Added
- **Signed Online Self-Updater (`tauri-plugin-updater` v2, pure-Rust `rustls-tls` + minisign)**:
  - Embedded minisign public key and GitHub Releases endpoint (`releases/latest/download/latest.json`) in `tauri.conf.json` with `createUpdaterArtifacts: true` and passive Windows NSIS install mode.
  - Typed Rust IPC commands (`check_for_update`, `install_pending_update`, `update-progress` event) exported via `tauri-specta` (`bindings.ts` now covers 81 IPC commands).
  - Settings -> Storage & About updater section with manual check, auto-check startup preference (`rf.autoCheckUpdates`, 5s delayed quiet check), live download progress, dirty compose draft guard before restart, and fallback GitHub Releases link; Command Palette action `"检查软件更新"`.
  - Release helper `scripts/generate_updater_manifest.py` generating `latest.json` (`windows-aarch64` & `windows-aarch64-nsis`) and `SHA256SUMS.txt`.
  - Frontend integration test suite `apps/rustyfox-desktop/src/__tests__/UpdaterFlow.test.tsx` (30 total Vitest tests; 123 total automated tests).

### Changed
- Exposed dynamic `ShellStatus.app_version` (`env!("CARGO_PKG_VERSION")`) in desktop UI diagnostics and IMAP RFC 2971 `ID` handshake (`rustyfox-proto`).

## [0.0.1] - 2026-12-20

### Added
- **Windows 11 ARM64 (`aarch64-pc-windows-msvc`) Release Artifacts**:
  - `target/aarch64-pc-windows-msvc/release/rustyfox-cli.exe`
  - `target/aarch64-pc-windows-msvc/release/rustyfox-mcp.exe`
  - `apps/rustyfox-desktop/src-tauri/target/aarch64-pc-windows-msvc/release/rustyfox.exe`
  - `apps/rustyfox-desktop/src-tauri/target/aarch64-pc-windows-msvc/release/bundle/nsis/RustyFox_0.0.1_arm64-setup.exe`
- **Strongly Typed IPC & Binary Transfers**: `tauri-specta` TypeScript binding generation (`apps/rustyfox-desktop/src/bindings.ts`, 79 IPC commands), shared SQLite `StoragePool`, and `tauri::ipc::Response` binary transfers for raw EML source and attachment previews (`Blob` URL lifecycle with SVG source isolation and 5 MB limit).
- **Storage Migration `0005` (`norm_subject` + FTS5 `rowid` Alignment)**: Pre-normalized subject column, `(account_id, in_reply_to)` and `(account_id, norm_subject, date_ts ASC)` indexes, `messages_fts.rowid = messages.rowid` alignment, and `divan` performance baselines in `docs/perf-baseline.md`.
- **Hardening & Test Coverage**:
  - `proptest` fuzzing across 7 untrusted input parsers and `cargo-mutants` security verification on HTML sanitization and MCP policy/HTTP guards.
  - `rustyfox-proto` loopback tests for `IMAP IDLE` backoff/reconnect and `SMTP` envelope isolation / `550` error propagation.
  - Frontend Vitest + `@testing-library/react` + `@tauri-apps/api/mocks` component/hook suites (27 frontend tests; 120 automated tests total across workspace, desktop host, and UI).
  - Native Windows integrations: `tauri-plugin-single-instance`, RFC 6068 `mailto:` deep-link handling, `tauri-plugin-window-state`, system tray unread badge, and debug-only `tauri-plugin-mcp-bridge`.

### Fixed
- Eliminated a UTF-8 slicing panic in `rustyfox-proto::remote_img`.
- Fixed `rustyfox-proto::idle::run_account_idle_loop` exiting permanently on clean server stream EOF (`IdleResponse::ManualInterrupt`) instead of reconnecting when shutdown was not requested.

### Changed
- Modularized `crates/rustyfox-storage/src/db/`, `crates/rustyfox-mcp-core/src/router/`, `apps/rustyfox-desktop/src-tauri/src/{commands,demo,mailto,state,tray_idle,tests}.rs`, and `apps/rustyfox-desktop/src/{hooks/useNativeWindowBridge.ts,components/WorkspaceContextMenus.tsx,components/WorkspaceModals.tsx}`.
- Cached `ammonia::Builder` via `LazyLock` and switched hot SQLite queries to `prepare_cached`.
