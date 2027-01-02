# Changelog

## [0.5.0] - 2027-01-02

### Added
- **Full HTML Signatures & Inline Logos (Schema v20)**:
  - Upgraded the signature system to preserve full HTML signatures and embed logo/raster images inline (`cid:` deduplication) when sending, with isolated visual/source editing, paste and `.html` file import, per-signature separator toggle, and atomic signature blocks in Compose. Remote images in signatures are not downloaded automatically.
- **Scheduled Send & No-Reply Follow-Up Reminders (Schema v21)**:
  - Added user-scheduled sending with dedicated queue management, reschedule/send-now/cancel controls, and startup recovery for interrupted schedules (requires RustyFox Desktop to stay running at the scheduled time).
  - Added no-reply follow-up reminders with queue views, snooze/done/cancel actions, and automatic cancellation when a matching reply arrives.
- **Meeting Invite Cards (Schema v23)**:
  - Added read-only meeting invite cards in the reading pane parsed locally from RFC 5545 calendar invites (with time zone, recurrence, update/cancel tracking, and open-with-system-calendar support; read-only display without RSVP or calendar writes).
  - Exposed read-only `calendar_event` metadata in MCP `get_message` (treated as untrusted external data, parsed strictly from local `.eml` after authorization and privacy checks).
- **Windows Taskbar Unread Badge**:
  - Added a configurable Windows taskbar unread overlay badge (`count` / `dot` / `off`) synced with inbox unread counts.
- **Always-On Tracking Pixel Blocking**:
  - Added always-on blocking of tracking pixels across the reading pane, print output, and quoted replies.
- **Hide Recent Verification-Code & Login-Link Emails from AI by Default (Schema v22)**:
  - Enabled `hide_auth_messages = true` by default in `mcp_policy.toml` to hide recent (last 30 days) verification-code, one-time login-link, and password-reset emails (plus drafts referencing them) from MCP tools and resources. Classification uses best-effort local heuristics and may have omissions; users can manage the switch in **Settings -> MCP & Security**.
- **MCP & Skill Sync**:
  - MCP remains at **24 tools**; `skills/rustyfox/SKILL.md` updated to `0.5.0` with updated guidance on HTML signatures, scheduled send/follow-up boundaries, auth-message hiding, and read-only `calendar_event`.

### Fixed
- **Security & Stability Hardening**:
  - Resolved multiple security and stability issues across email/signature sanitization, client import path validation, account/outbox handling, and MCP authorization boundaries. Upgrading promptly is recommended.

### Upgrade & Rollback Notes
- **Database Schema Upgrade (v19 -> v23)**: Launching `v0.5.0` automatically upgrades `rustyfox.db` to schema **v23** (migrations `0020`–`0023`). Once upgraded, the database **cannot be rolled back directly** to `v0.4.x` or earlier.
- **First Launch Performance**: On large mailboxes, the first launch after upgrading may take slightly longer while migration and recent-mail backfill complete.
- **Backup Recommendation**: Back up `rustyfox.db` (`%LOCALAPPDATA%\dev.rustyfox.mail\rustyfox.db` or legacy `%LOCALAPPDATA%\RustyFox\rustyfox.db`) and `mcp_policy.toml` (`%APPDATA%\RustyFox\mcp_policy.toml`) manually before upgrading.

## [0.4.4] - 2027-01-01

### Added
- **Import from Other Email Clients (Mozilla Family: Thunderbird, Betterbird, SeaMonkey)**:
  - Added a source-abstracted read-only client discovery and migration engine (`rustyfox-storage::client_import`) supporting Windows `profiles.ini` / `installs.ini` (relative & absolute profile paths, multi-profile, Betterbird/Thunderbird/SeaMonkey detection) and manual folder selection for portable or copied profiles.
  - Added a safe non-executing `prefs.js` data parser (UTF-8 char-boundary safe across multi-byte escapes and truncated lines), folder display-name restoration (`folderCache.json`, `.msf` Mork hex UTF-8, IMAP Modified UTF-7, and disk-name fallback), content + `.msf` mbox detection (preserving folders with extension-like names such as `合同.db` / `Project.log` / `v1.txt`, reporting corrupted `.msf`-backed files instead of skipping, and sharing relaxed `From ` first-line & bounded 2-header lookahead rules between discovery and streaming import), streaming `mbox` + Maildir (`cur/`) support with explicit unsupported-format notices, running-client detection (`parent.lock` exclusive-lock probe + process check), and read-only SQLite address book merging (`abook.sqlite`, `history.sqlite`, `abook-*.sqlite` via temporary WAL-safe copy including Thunderbird 102+ `_vCard` multi-email/phone/title/note extraction without overwriting user edits in RustyFox). Never reads or decrypts saved credential files (`logins.json`, `key4.db`, etc.).
  - Hardened the streaming importer with strict per-folder deduplication (`DedupScope::Folder`: Message-ID-only when present, content-hash fallback when absent), display-name/locale-independent archive account IDs (`archive_imp_<hash16>`), localized `(离线归档)` / `(Offline Archive)` display suffixes, separated per-message and per-folder failure reporting, exact committed counts on mid-read source I/O errors or batch rollbacks, graceful partial results on mid-import fatal storage errors (preserving committed messages and pending accounts), pre-import destination disk-space checks, clean cancellation/exit shutdown with zero orphan `.eml` files, and per-account OS-picker authorization for external mail storage folders outside the profile directory.
  - Added a 3-step Desktop UI flow (`ClientImportPanel`) with backend-backed in-memory task/result persistence across tab switches (committing terminal state before emitting `done=true` and subscribing before initial state query), reachable from the zero-account Welcome state, the Add Account first screen, and the top of the Archive tab (with existing manual mbox/eml import preserved below). Local Folders and POP3 mail import into isolated `LocalArchive` accounts by default; IMAP offline caches stay unchecked by default and import only into separate `LocalArchive` accounts when opted in; Microsoft OAuth accounts stay unchecked/disabled for account setup (while keeping offline cache selectable); discovered IMAP settings open in `AccountFormPanel` prefilled (including custom `username`, distinct SMTP username warning, sanitized HTML signatures that respect user edits and report save errors, synchronous NetEase `send_imap_id` host inference, domain-change username clearing, verify-first password entry, and explicit TLS selection for unencrypted server settings).
  - Kept client import strictly desktop-UI-only (opaque backend session IDs, no frontend filesystem paths, intentionally not exposed to MCP — MCP remains at **24 tools**; `skills/rustyfox/SKILL.md` updated to `0.4.4` noting desktop-UI-only client migration).

### Upgrade & Rollback Notes
- **Upgrading from `v0.4.2` or `v0.4.3`**: No database schema changes (remains **v19**).
- **Upgrading from `v0.4.1` or earlier**: Launching `v0.4.4` still automatically migrates `rustyfox.db` to schema **v19**, which **cannot be rolled back directly** to `v0.4.1` or earlier. Back up `rustyfox.db` (`%LOCALAPPDATA%\dev.rustyfox.mail\rustyfox.db` or legacy `%LOCALAPPDATA%\RustyFox\rustyfox.db`) and `mcp_policy.toml` (`%APPDATA%\RustyFox\mcp_policy.toml`) manually beforehand.

## [0.4.3] - 2027-01-01

### Added
- **Redesigned Add / Edit Account Flow**:
  - Adding or editing an account now replaces the account list with a left-aligned single-column flow (`max-width: 560px`) and a top back link, keeping the account list focused on scannable account rows while moving plaintext signature editing and server details into Edit view.
  - Progressive email-first entry: starts with an auto-focused email field and keyboard-navigable common-provider shortcuts, then transitions to a provider identity row with provider-specific authorization-code / app-password instructions and verified official HTTPS help links positioned directly above the password field.
  - Immediately blocks unsupported `requires_oauth` presets (Outlook/Hotmail) with no password input and a disabled primary button; unknown domains show a neutral icon and never probe the network while typing.
  - Always verifies IMAP/SMTP before saving on primary submission (`Add account` / `添加账户`) and Enter, offering a secondary `Save anyway` action only after failed verification. Changing the email domain clears stale server settings, manual flags, and in-flight discovery responses (while preserving manual settings on local-part edits), and toggling only `send_imap_id` / `auto_append_sent` on a custom domain still auto-discovers hosts while preserving checkbox selections.
  - Collapsed secondary fields (display name, manual IMAP/SMTP servers, sync policy with single-line collapsed summary) into a single "More options" disclosure; unified SMTP failure reporting into a single alert box ("IMAP connected, SMTP verification failed") with expandable technical details, and prioritized explicit authentication rejections ahead of broad transport keywords.
- **Bundled Local Email Provider Logos**:
  - Added a shared `ProviderLogo` component mapped strictly by `imap_host` across quick-picks, provider identity rows, account list rows (`24px`), and expanded sidebar account headers (`16px`) with zero runtime network requests.
  - Bundles open-source SVGs (QQ, Gmail, iCloud, Yahoo, Fastmail, Zoho / Zoho CN, Aliyun, Outlook), tightly cropped official website PNGs (NetEase 163 / 126 / VIP 163 / Yeah, 139, 189, Sina, Sohu; transparent-background marks rendered in a uniform `#FFFFFF` rounded tile for dark-mode legibility while solid-background 139/189 stay unboxed; trademarks belong to their respective owners, non-open-source; documented in `docs/PROVIDER_LOGOS.md`), and neutral `Globe` / `Archive` fallbacks.

### Security
- **HTML Sanitizer (`RUSTSEC-2026-0756`)**: Updated `ammonia` from `4.2.7` to `4.2.9` in both root and `apps/rustyfox-desktop/src-tauri` lockfiles to mitigate crashes from deeply nested `<style>` CSS in incoming email HTML, with a regression test in `rustyfox-core`.
- **Linux-Only Lockfile Update (`RUSTSEC-2026-0752`)**: Updated `zbus` (`5.19.2 → 5.19.3`, `6.11.1 → 6.12.0`) and companion `zbus_macros` / `zbus_utils` entries in `apps/rustyfox-desktop/src-tauri/Cargo.lock` to clear the advisory; `zbus` is only compiled on Linux targets and does not affect Windows binaries.

### Changed
- **Documentation & Consistency**: Corrected `AGENTS.md` MCP tool and resource counts (`24` tools, `4` resources + `2` templates). No changes to MCP tools (remains `24` tools; adding accounts involves credentials and stays excluded from MCP; `skills/rustyfox/SKILL.md` bumped to `0.4.3` with no functional changes) or SQLite database schema (remains **v19**).

### Upgrade & Rollback Notes
- **Upgrading from `v0.4.2`**: No database schema changes (remains **v19**).
- **Upgrading from `v0.4.1` or earlier**: Launching `v0.4.3` still automatically migrates `rustyfox.db` to schema **v19**, which **cannot be rolled back directly** to `v0.4.1` or earlier. Back up `rustyfox.db` (`%LOCALAPPDATA%\dev.rustyfox.mail\rustyfox.db` or legacy `%LOCALAPPDATA%\RustyFox\rustyfox.db`) and `mcp_policy.toml` (`%APPDATA%\RustyFox\mcp_policy.toml`) manually beforehand.

## [0.4.2] - 2026-12-31

### Fixed
- **Main-Thread Stack Overflow Crash (`0xc00000fd`, affects v0.4.0 & v0.4.1)**:
  - Boxed oversized async IMAP/sync/attachment futures on shared paths so every desktop IPC and MCP async command stays under 16 KB (with compile-time/test `size_of_val` regression guards including `get_diagnostics_summary`) and raised `rustyfox.exe`'s Windows MSVC main-thread stack reserve from 1 MiB to 8 MiB (`/STACK:8388608`). Fixes crashes during mark-read, move, send, save draft, and attachment operations.
- **Server-Aligned IMAP Folders & Duplicate Folder Auto-Merge (Schema v18)**:
  - Stopped pre-creating hardcoded English `Sent`/`Drafts`/`Archive`/`Trash` folders when adding an IMAP account; initial folders now align directly with the server's real `LIST` tree (filtering `\Noselect`/`\NonExistent`, querying RFC 2342 `NAMESPACE` for personal prefix/delimiter).
  - Auto-merges legacy duplicate empty shells (e.g. `Sent` + `已发送`, `Drafts` + `草稿箱`, `Trash` + `已删除`) after a complete full `LIST` while preserving all messages, labels, filters, saved searches, pending ops, and persistent folder ID redirects, with crash-safe SHA-256 verified `.eml` relocation; never merges two real server-side folders.
  - Creates missing role folders (such as Archive or Trash) on IMAP only when first used, honoring `NAMESPACE` prefix/delimiter and rolling back permanently rejected or discarded moves to the original folder with UID restoration (after confirming source existence on the server).
  - Added per-account manual special-folder mapping in Account Settings (effective role unified across sidebar, unread counts, drafts, empty trash, junk/remote-image guard, search, sync exclusions, and MCP), plus cleanup of unreferenced empty previously synced folders removed or renamed on the server.
- **Reading Pane Attachment Bar & Global Remote Images Option**:
  - Replaced the redundant `body_only` "Download full .eml" banner with a unified attachment bar showing attachment count, total size, file cards, and Save All (hiding cleanly when a message has no visible attachments while retaining the compact inline-image prompt and `headers_only` fallback). Single-clicking uncached cloud attachments opens in-app preview with loading/retry support without writing to Downloads; double-click opens with the system app.
  - Added a global "Always show" remote-images preference alongside the sender allowlist (reachable from Settings and the reading banner), keeping local-proxy SSRF/SVG/size protections intact while continuing to block `sender_auth = fail` and Junk folder messages unless explicitly allowed once.

### Added
- **Mass-Disappearance & Vanished-Folder Sync Protection (Schema v19)**:
  - Holds back local messages and `.eml` files instead of silently deleting them when a folder drops from `>=30` synced messages to `0`, loses `>=50` messages (`>=80%`), or disappears from a complete full `LIST` (covering UIDVALIDITY resets and outside-window deletions while excluding normal full rebinds, cross-folder moves, effective Junk/Trash, and incomplete/errored server responses). Retention pruning skips held-back messages.
  - Added a non-modal folder-top choice banner and sidebar indicator with three equal-weight actions (none deletes any mail on the server): **Use Server** (moves local-only `.eml` files to local `Quarantine/` kept 30 days for manual recovery, with an Open Folder button and pre-choice warning for header-only messages lacking `.eml`), **Keep Local** (moves to read-only Local Archive), and **Merge & Upload** (inline confirmation showing uploadable count/size and header-only count, followed by resumable `Message-ID`-deduplicated IMAP upload preserving original date/flags and stopping on permanent rejection or search error).
- **MCP Tools (24 total) & Skill Sync**:
  - Added `list_sync_divergences` (read-only) and `resolve_sync_divergence` (write, acquiring the account sync lock and always enforcing interactive desktop confirmation via `McpApprovalBroker`, returning `approval_unavailable` when Desktop is closed). Updated tool descriptions, server `instructions`, and `skills/rustyfox/SKILL.md`.

### Upgrade & Rollback Notes
- **Back up `rustyfox.db` and `mcp_policy.toml` before upgrading** (`%LOCALAPPDATA%\dev.rustyfox.mail\rustyfox.db` or legacy `%LOCALAPPDATA%\RustyFox\rustyfox.db`, and `%APPDATA%\RustyFox\mcp_policy.toml`). RustyFox does not create automatic pre-upgrade backups.
- Launching `v0.4.2` automatically upgrades `rustyfox.db` from schema **v17 to v19** (migrations `0018`, `0019`). Once upgraded, the database **cannot be rolled back directly** to `v0.4.1` or earlier.

## [0.4.1] - 2026-12-31

### Fixed
- **Unified Data Directory Resolution & Standalone MCP Guard**:
  - Extracted shared `rustyfox_storage::resolve_data_dir_with` / `resolve_and_persist_data_dir_with` used by Desktop, `rustyfox-mcp`, and `rustyfox-cli`. Automatically recovers users whose `%LOCALAPPDATA%\RustyFox` received an accidental empty shell while real data lives in `%LOCALAPPDATA%\dev.rustyfox.mail`, preserves legacy `%LOCALAPPDATA%\RustyFox` installs with real data, resolves dual-directory conflicts by most-recent actual user/mailbox activity (excluding `mcp_audit_log` and raw DB mtime, capping future-dated spam headers) and persists the locked selection in `data_dir_selection.json` shared across all three binaries (re-evaluated only if the chosen directory is removed), surfaces an explicit Desktop UI notice showing both directories (never deleting, moving, or merging user files), and prevents standalone `rustyfox-mcp` from creating an empty database or `Mail/` directory on read-only calls.
- **Strict MCP Input Validation & Parameter Docs**:
  - Replaced silent deserialization fallbacks across MCP tools with strict `#[serde(deny_unknown_fields)]` validation and actionable `-32602` error messages naming expected fields and formats; added concise schema descriptions for every tool input field, flexible string/array `to`/`cc` support, and updated tri-state policy denial wording (`"ask"` or `true`).
- **Faster Windows NSIS Installer PATH Broadcast**:
  - Replaced blocking `SendMessage ... /TIMEOUT=5000` in `nsis/hooks.nsh` (install and uninstall) with `user32::SendMessageTimeoutW(..., SMTO_ABORTIFHUNG, 200, ...)` so hung desktop windows are skipped immediately while keeping the UTF-16 `"Environment"` pointer valid during the broadcast.

### Added
- **Enhanced MCP Tools (22 total) & Dynamic Auto-Reconnect**:
  - Upgraded `search_messages` with optional `account_id`, `folder_id`, `offset`, `total`, `has_more`, `local_coverage`, and `has_blocking_error` / `blocking_notice`, enforcing `allowed_accounts` across pagination, totals, and local coverage with zero unauthorized-account leakage.
  - Added `create_reply_draft`, `list_drafts`, and `get_draft`, and extended `reply_email` with `reply_all` (default `false`), extra `cc`, `Reply-To` honoring, own-address exclusion, and deduplication across all recipient checks and approval prompts.
  - Added default body truncation limits (`get_message` 8,000 chars + `body_offset` continuation; `get_thread` pagination + 4,000-char per-message cap) without breaking untrusted-content nonce boundaries and a 256 KiB inline base64 cap on `extract_attachment` with file-export guidance. All successful tool replies always return complete compact JSON in `content[0].text`; large-output tools (`search_messages`, `get_message`, `get_thread`, `get_draft`, `list_drafts`, `extract_attachment`) omit `outputSchema` and `structuredContent` to prevent duplication while keeping content-only clients lossless.
  - Upgraded `rustyfox-mcp` stdio bridge to auto-connect when Desktop starts after the AI client, seamlessly fall back to local SQLite for read-only calls if Desktop closes mid-session, and reconnect when Desktop reopens, while never falling back or retrying send tools or uncertain post-dispatch writes.
- **Single-Source Skill Distribution, SEP-2640 & Multi-Agent Installer**:
  - Embedded `skills/rustyfox/SKILL.md` as the single source of truth into both `rustyfox-mcp` and Desktop, added concise `<=2,000`-char server `instructions`, and exposed the official SEP-2640 (`io.modelcontextprotocol/skills`) extension (`skills/list`, `skills/get`, `skill://rustyfox/SKILL.md`) via `rmcp 3.16.0` while preserving `2025-03-26`–`2025-11-25` client compatibility.
  - Added a declarative multi-agent skill installer in **Settings -> MCP & Security** (agent-specific existence-only detection avoiding shared-directory false positives, deduplicated `~/.agents/skills/` install with cross-directory overlap guidance, explicit user click for first-time install, startup auto-update of unmodified skills, user-modified conflict protection, safe uninstall of only RustyFox's `SKILL.md`, symlink/NTFS junction rejection, export to arbitrary folders, and copy-only per-agent MCP config snippets).
  - Added automated `SKILL.md` <-> MCP code consistency checks to `check-all.ps1`, CI, and `release-windows.ps1`.

## [0.4.0] - 2026-12-31

### Added
- **Desktop Visual Overhaul (v4 Calm Workspace)**:
  - Replaced flat hairline-divided panes with a unified neutral shell carrying elevated rounded content surfaces in both Light and Dark themes, backed by a 6-level type scale, borderless list/toolbar chrome, and WCAG AA verified contrast tokens.
  - Added deterministic local-only initials sender avatars (`SenderAvatar`, zero network requests), humanized relative dates (`今天 14:20` / `昨天` / `周三` / `12月20日` with full timestamp on hover), flat borderless conversation flow, balanced attachment card spacing, centered reading/compose measure, and a dedicated first-run welcome workspace.
  - Set Rust-Fox Copper as the default accent for first-time installs while preserving existing users' saved Blue/Copper preference, and made the bottom status bar auto-quiet when healthy: routine sync runs inside existing fixed chrome (bottom sidebar row right side when expanded; TitleBar refresh icon when collapsed or on non-mail tabs) with zero layout shift, while errors, unsynced queues, imports, updates, and MCP `RW`/error states continue to use the docked bottom bar.
- **Structured Search, Filter Popover & Saved Searches (Schema v16–v17)**:
  - Upgraded `rustyfox-core::search` and SQLite storage (`0016_search_cc_codes_and_coverage.sql`) to support CC/recipient matching, canonical code matching (e.g. `QX042` / `QX-042` / full-width variants without false substring hits), flexible & relative dates (`after:7d`, `2026/12/8`), attachment type & size filters (`filetype:`, `larger:`, `smaller:`), query warnings, highlighted match excerpts, and local coverage reporting (`headers_only` / `body_only` counts).
  - Added `0017_saved_searches.sql` and `SearchFilterPopover` with reusable filter presets, structured condition chips, search scope switching (`Folder` / `Account` / `All`), and conversation jump-to-matched-message highlighting across Desktop, MCP, and CLI.

### Fixed
- **Account Deletion During Active IMAP Sync (Schema v15)**:
  - Added cooperative per-account sync cancellation (`rustyfox-proto::sync::cancel`) and staged deletion UI/recovery in `AccountsAndArchiveTab` so deleting an account while IMAP sync is in flight cancels cleanly without stalling or leaving stale locks.
  - Added SQLite migration `0015_maintenance_tasks_fk_and_orphan_cleanup.sql` to clean orphan `maintenance_tasks` rows and enforce cascading foreign keys on account deletion.
- **Narrow Window (`960×600`) & Interaction Polish**:
  - Collapsed row label pills into accessible colored dots (`title` + `aria-label`) on narrow list widths (`<= 320px`) to preserve subject readability, aligned thread-row senders flush with subjects via a trailing expandable count button (`ArrowRight`/`ArrowLeft` keyboard support), differentiated search/view/sort toolbar icons, raised dark-mode segmented active pills, tightened conversation iframe height measurement, and refined TitleBar refresh click handling (refresh on idle/done, no-op while actively syncing, open Accounts on error).

### Upgrade & Rollback Notes
- **Back up `rustyfox.db` and `mcp_policy.toml` before upgrading.**
- Launching `v0.4.0` automatically upgrades `rustyfox.db` from schema **v14 to v17** (migrations `0015`, `0016`, `0017`). Once upgraded, the database **cannot be rolled back directly** to `v0.3.1` or earlier; restore your pre-upgrade backup if you need to downgrade.

## [0.3.1] - 2026-12-27

### Security & UI Fixes
- **MCP Approval Modal & Stacked Dialog Hardening**:
  - Restored opaque modal panel styling (`.rf-modal-box.rf-approval-modal`) in `McpApprovalModal` so approval dialogs are fully legible in both Light and Dark themes.
  - Added offline `DOMParser` HTML preview extraction in `McpApprovalModal`: displays extracted HTML text and all `<a href>` link targets, provides a collapsible raw HTML source viewer, and raises an explicit mismatch alert whenever `html_body` diverges from `text_body`.
  - Expanded invisible/BiDi character sanitization to cover Unicode `Default_Ignorable_Code_Point` ranges (`U+00AD`, `U+2028..U+202E`, `U+3164`, `U+E0000..U+E0FFF` Tag characters, etc.), added a brief initial Reject guard (`rejectDelayMs`) and focus restoration on close, and blocked background shortcuts when `[role="alertdialog"][aria-modal="true"]` is open.
  - Unified window-level `Escape` / `Tab` handling into a stacked `useModalKeyTrap` hook shared by `ConfirmDialog` and `McpApprovalModal` so stacked dialogs always route keyboard input to the topmost modal, and fixed `ConfirmDialog` initial focus timing on animated mount plus `initialFocus="cancel"` for the missing-attachment prompt.
- **Incoming/Outgoing Security Coverage & TNEF Reliability**:
  - Extended B3 incoming warnings (`reply_to` and `warnings`) and the shared hover URL strip to conversation/thread view, while keeping unloaded history items lazy (no extra `.eml` disk reads on open) and blocking reply if an unloaded thread card fails to hydrate.
  - Wired `checkOutgoingRecipients` and `Reply-To` mismatch confirmation into Quick Reply (showing the actual `Reply-To` address in the placeholder when it differs from `From`).
  - Scoped `winmail.dat` (TNEF) async expansion state by `messageId:partIndex` with stale-response cancellation, added 220ms click debounce on inner files so double-click opens with the system app, and added `aria-expanded`.
  - Added unsaved-changes tracking, indicator badge, tab dirty dot, and close/refresh confirmation in `McpTab`, plus roving-tabindex arrow navigation on tri-state permission controls and out-of-range timeout clamp hints.
- **Responsive Layout, Dark Mode, IME & Polish**:
  - Fixed bottom reading layout iframe overflow (`height: 0; min-height: 0`) so Quick Reply remains clickable at `960x600` and `1280x640`; scoped narrow-window `.rf-search-bar` hiding strictly to `.rf-titlebar` so Settings and Contacts search inputs remain visible at `<=1120px`.
  - Fixed duplicate search icon specificity on wide windows, `FiltersAndLabelsTab` `Account Scope` select overflow at `960px`, attachment chip clipping, squished tab icons, compose field baseline alignment, dark-mode HTML table borders, full-width bracket termination in plain-text URL linkification, spaced link-text domain mismatch detection, IME `Escape` / `Ctrl+Enter` guards, and `undoSendSecs = 0` send-lock race.
  - Removed 8 radial star-burst particle dots on high-frequency starring (retaining the icon spring bounce).

### Maintenance & Hardening
- Hardened parallel-range updater downloads by requiring `tauri-plugin-updater >= 2.14` and calling `update.verify(&bytes)` before accepting pre-downloaded bytes (falling back cleanly to official single-stream download on verification failure).
- Removed unused `detect_link_domain_mismatch` in `rustyfox-core`, unified two-level public suffix resolution across `rustyfox-core`, `rustyfox-proto::autoconfig`, and TypeScript via `tauri-specta` exported `TWO_LEVEL_PUBLIC_SUFFIXES`.
- Removed unused `dev-mcp-bridge` optional feature, unused motion helpers (`viewTransition.ts`, `motion/index.ts`, `cancelElementAnimations`), dead `.rf-mcp-pill`/`.rf-mcp-port` CSS, and single-impl `SecretStore` trait boilerplate.
- Split `rustyfox-proto::sync` into `sync/{mod,store,hydrate,attachment,tests}.rs`, extracted `utils/emailHtml.ts`, `AttachmentStrip.tsx`, and `StackedThreadCard.tsx` from `ReadingPane.tsx`, and bridged 51 strictly symmetric `api.ts` methods with compile-time signature verification.

## [0.3.0] - 2026-12-27

### Added
- **IMAP `STATUS` Folder Skipping & `CONDSTORE` Incremental Flags (B1–B2)**:
  - Added DDL-only SQLite migration `0014_folder_sync_snapshot.sql` (`status_messages`, `status_uidnext`, `status_unseen`, `highest_modseq`, `sync_complete`, `last_full_reconcile_at`, `sync_policy_fingerprint` on `folders`) and `FolderSyncSnapshot` helpers, with automatic snapshot invalidation on folder rename, Trash empty, UIDVALIDITY reset, and `rebuild-index`.
  - Added pre-`SELECT` `STATUS` probing in `rustyfox-proto::sync` for non-INBOX folders during automatic background syncs (`SyncMode::Full`), skipping unchanged complete folders while keeping retention pruning active, enforcing a 6-hour full-reconcile backstop, disabling `STATUS` cleanly for the session on `BAD`, and never skipping on user-initiated `SyncMode::ManualFull`.
  - Added RFC 7162 `CONDSTORE` incremental flag sync (`select_condstore`, `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)`, `<last_uid+1>:*` new UID fetch, `UID SEARCH ALL` deletion reconciliation with non-empty-folder empty-set protection, modseq regression fallback, and pending writeback conflict guard).
- **On-Demand `winmail.dat` (TNEF) Attachment Extraction (B5)**:
  - Added pure-Rust bounded MS-OXTNEF parser (`rustyfox-core::tnef`) with strict pre-allocation caps (64 MiB max input, 256 max files, cumulative extracted bytes <= input size, 0 recursion depth), UTF-16LE / OEM codepage filename decoding, Windows filename sanitization & deduplication, checksum/truncation partial recovery, and unexpandable RTF/OLE/embedded-message notices without altering `.eml` SSOT or `AttachmentMeta.part_index`.
  - Added desktop IPC commands (`list_tnef_attachments`, `extract_tnef_attachment_to_downloads`, `extract_tnef_attachment_to_path`, `open_tnef_attachment_with_system_app`, `read_tnef_attachment_preview`, `read_tnef_attachment_binary`) reusing `resolve_attachment_bytes`, MOTW writes, and `is_blocked_executable_attachment` (blocking disguised `.pdf.exe` inner files), plus on-demand expand/preview/save UI in `ReadingPane` & `AttachmentPreviewModal`.
- **Incoming & Outgoing Security Warnings (B3)**:
  - Added offline `rustyfox-core::sender_warnings` evaluating incoming messages for server DMARC failure, lookalike sender domains (1-edit Damerau-Levenshtein & homoglyph/Punycode against `contacts` + own accounts, excluding short labels and public mail providers), display-name email spoofing, and Reply-To mismatch, surfaced in `RenderedMessage.warnings` and MCP `get_message`.
  - Added real destination URL hover strip and link-display-vs-`href` mismatch click confirmation dialog in `ReadingPane` without noisy top banners.
  - Added `check_outgoing_recipients` IPC and pre-send confirmation dialog in `ComposeTab` flagging lookalike recipients and >= 5 mutually visible external recipients across >= 2 external domains in `To`/`Cc` (skipping public-only accounts and already-visible reply participants).
- **Interactive MCP `ask` Approval & Tri-State Policy (B4)**:
  - Upgraded `allow_send`, `allow_delete`, and `allow_permanent_delete` in `mcp_policy.toml` to tri-state `false` / `"ask"` / `true` (`WritePermission`; unknown values fail closed), added `limits.approval_timeout_secs` (`15..=300`, default `55`), and kept legacy `true` configs untouched while `McpTab` defaults new toggles from off to `"ask"` and requires secondary confirmation before switching to direct `true`.
  - Added `McpApprovalBroker` with length-prefixed SHA-256 content/target hash binding, max 3 pending requests, duplicate-hash rejection, RAII drop-guard cancellation, post-approval policy/account/quota/target re-verification, zero DB/lock holding during approval waits, passive tray notification, and `McpApprovalModal` (plain-text BiDi/invisible-char sanitization, Reject default focus, Enter blocked on Allow, brief initial Allow disable, no "Always allow").
  - Standalone/offline MCP returns `approval_unavailable` suggesting `create_draft` (never degrading to allow), recorded as a new 4th case in `specs/app-gates/mcp-policy`, and `rustyfox-mcp` proxy timeouts scale automatically with `approval_timeout_secs`.

### Upgrade & Rollback Notes
- Back up `rustyfox.db` and `mcp_policy.toml` before upgrading.
- Schema v14 only adds nullable/defaulted columns to `folders`; existing `mcp_policy.toml` files remain valid without edits. If rolling back to `v0.2.x` after setting any switch to `"ask"`, change `"ask"` back to `false` or `true` first (older versions safely fail closed on `"ask"`).

## [0.2.2] - 2026-12-27

### Security & Consistency
- **Threading Accuracy & Background Rethread (A1)**:
  - Added `parse_subject_threading` / `is_reply_subject` in `rustyfox-core::threading` (excluding `[External]` / `[外部]` tags from reply prefixes) and tightened `resolve_thread_id` subject-fallback rules so two independent non-reply messages with identical subjects never merge, while replies join the latest non-later matching thread within 30 days and late-arriving originals absorb orphan-reply threads.
  - Added DDL-only SQLite migration `0013_thread_rules_and_sender_auth.sql` (`messages.subject_is_reply`, `messages.sender_auth`, and `maintenance_tasks`) so schema upgrades never hold a long migration lock; added deterministic batched `rethread_account` executed on desktop startup under `account_sync_lock` and at the end of `rebuild_index`.
  - **Upgrade & Rollback Note**: Back up `rustyfox.db` before upgrading. Schema v13 only adds `NOT NULL DEFAULT` columns and a new table, so existing message counts, labels, and unread counts are preserved (only previously over-merged threads split cleanly), and `v0.2.1` binaries remain able to read/insert against a v13 database if you need to roll back.
- **Unified Display Text Across ReadingPane, MCP & CLI (A2)**:
  - Added `rustyfox_core::display::display_text` aligned with `ReadingPane` HTML-vs-plaintext selection, decoding HTML entities, preserving line breaks, stripping explicitly inline-hidden elements (`display:none`, `visibility:hidden`, `font-size:0`, `opacity:0`, `mso-hide:all`, zero-size `overflow:hidden`, `hidden`), and flagging meaningful plain/HTML discrepancies (`body_source`, `body_parts_differ`, `hidden_text_present`, and boundary-framed `alternative_text`).
  - Unified `get_message`, `get_thread`, `rustyfox://message/`, `forward_email` quoting, and `rustyfox-cli get-message` onto `display_text`.
- **Sender Authentication Gate for Trusted Remote Images (A3)**:
  - Added RFC 8601 `Authentication-Results` parser (`rustyfox-core::auth_results`) with provider-scoped `authserv-id` and `Received:` boundary enforcement, ignoring `ARC-*` / `X-*` headers and SPF-only passes, plus `backfill_sender_auth_account` startup maintenance and `docs/sender-auth-sampling.md`. Unsampled providers and `LocalArchive` / imported archives strictly evaluate to `unverifiable`.
  - Updated `ReadingPane` across single-message, conversation-expand, and print paths to auto-load remote images only when the sender is both trusted and authenticated (`sender_auth === "pass"`), showing neutral (`unverifiable`) or warning (`fail`) single-line notices while keeping manual per-message loading available. Fixed a stale-frame state bug by scoping manual image overrides to the active `messageId`.
- **Outlook / Microsoft 365 OAuth2 Notice (A4)**:
  - Added `requires_oauth` to `ProviderPreset` and `DiscoveredMailConfig`, moved Outlook / Hotmail to the end of the preset list, removed outdated app-password guidance across presets, autoconfig, and bilingual UI copy, blocked password submission for personal Outlook presets before network probes, and surfaced the OAuth2 unsupported reason on Microsoft 365 custom-domain connection failures.

## [0.2.1] - 2026-12-27

### Security & Reliability
- **Outbox & Exit Safety**:
  - Added `cancel_all_scheduled_outbox_ui` IPC and wired "Discard pending sends & quit" in `WorkspaceModals.tsx` to cancel SQLite `scheduled` outbox rows and delete staged `.eml` files before exiting, preventing discarded messages from sending on next launch.
  - Isolated pre-claim outbox failures (`mark_scheduled_outbox_failed`) from active `sending` rows so `SQLITE_BUSY` or concurrent worker errors never mark an in-flight send as `failed`, and guarded `discard_outbox_message` (`delete_discardable_outbox_message`) against deleting `sending` or `sent` rows.
  - Rejected `LocalArchive` accounts from sending in `submit_prepared_outbox_smtp`, MCP `send_email` / `reply_email` / `forward_email`, and `rustyfox-cli send`.
  - Fixed Gmail `auto_append_sent = false` outbox cleanup so staged `.eml` files are only deleted after local Sent persistence succeeds (`local_mid.is_some()`).
  - Improved SMTP error classification in `rustyfox-proto::smtp` using typed `std::io::ErrorKind` before message-string matching so localized Windows Winsock errors classify accurately.
- **IMAP Sync, Hydration & Storage Integrity**:
  - Validated `UIDVALIDITY` in `hydrate_message_on_session`, `fetch_imap_attachment_section_on_session`, and its fallback path to prevent overwriting `.eml` files after server-side `UIDVALIDITY` resets.
  - Aborted immediately on transient network/timeout errors in `imap_append_message_dedup_on_session` and `search_window_uids` instead of reusing a desynchronized IMAP session.
  - Resolved post-move IMAP UIDs (`imap_move_messages_and_resolve_uids` + `set_message_imap_uid`), filtered already-flushed pending ops after acquiring `account_sync_lock`, and changed `trigger_background_account_sync` to single-flight wait behind non-sync lock holders so IDLE pushes are never stranded in `sync_dirty`.
  - Shortened IMAP `IDLE_RENEW_INTERVAL` to 14 minutes to stay inside typical NAT/firewall idle timeouts, and tolerated HTTPS servers that omit TLS `close_notify` after sending full HTTP responses in `remote_img.rs` and `unsubscribe.rs`.
  - Protected `delete_account_dir_with_retained` against removing any directory segment still owned by another account, and made `rebuild_index` case-insensitive on Windows NTFS so folder/path casing differences never lose `imap_uid`, flags, or labels.
  - Fixed `save_draft` `ON CONFLICT DO UPDATE` to persist `account_id` changes, and registered a Unicode-aware SQLite `LOWER()` scalar function for non-ASCII case-insensitive search (`Über`, `Müller`, etc.).
- **Crash, Policy & Sanitization Hardening**:
  - Fixed UTF-8 byte-slicing panics in `rustyfox-core::otp` (`extract_otp_from_text` ASCII-only lowercasing for byte-length-changing Unicode chars like `İ`/`K`; `extract_html_anchors` `floor_char_boundary` for unclosed CJK anchors).
  - Fixed `logging.rs` `redact_sensitive` to scrub space-separated `Authorization: Bearer <secret>` / `Bearer <secret>` tokens.
  - Replaced delete-before-rename in `policy.rs::save_policy` and `eml_store.rs::write_file_atomic` with retryable atomic `std::fs::rename` so `mcp_policy.toml` is never deleted on a transient lock.
  - Closed MCP policy gaps: `move_message` into `Trash` now requires `allow_delete = true`; `update_draft` requires `allow_read = true`; `OutboxError::Unknown` keeps `allowed = true` in audit logs so indeterminate attempts count against `max_sends_per_hour`; `POST /mcp` enforces a 4 MiB body limit; SSE watchers stop pushing when `http_enabled = false`; `rustyfox-mcp` proxy extends timeouts for send (`95s`) and sync (`120s`) tools while Desktop HTTP spawns Phase D IMAP `APPEND` in the background.
  - Hardened email HTML/CSS sanitization (`strip_nested_at_rule_blocks` prevents `@media` rules from hiding desktop body content; blocks CSS `image-set()` and inspects every `url(...)` in chained declarations; supports `%40`-encoded `cid:` inline images), expanded blocked risky attachment extensions (`.rtf`, `.xll`, `.sct`, `.ws`, `.search-ms`, `.application`, `.appinstaller`, `.diagcab`, `.rdp`), fixed `is_blocked_executable_attachment` for extensionless filenames like `img/one`, and trimmed trailing spaces before `.` when checking Windows reserved device names.
  - Separated fresh-install data directory (`%LOCALAPPDATA%\dev.rustyfox.mail`) from the NSIS install directory while preserving legacy `%LOCALAPPDATA%\RustyFox` for existing users, and updated `installer.nsi` to check running `rustyfox-mcp.exe` and clean legacy data artifacts when "Delete app data" is opted in.

### Fixed (Desktop UI)
- Drafts view now includes remote IMAP drafts in item count, empty state, and pagination even when local drafts count is 0.
- Draft auto-save (`ComposeTab.tsx`) no longer overwrites concurrent attachment additions/removals while a save request is in flight, and a synchronous `sendInFlightRef` guard prevents rapid `Ctrl+Enter` double-sends and duplicate "Send Now" flushes.
- Scoped search (`resolve_search_scope` & `useMailbox.ts`) now preserves active special views (`unified_inbox`, `unread`, `starred`, `has_attachment`, `today`, `label:*`) when a search query is entered.
- Conversation mode now compares `threads.length < totalMessages` so the "Select all N matching" banner appears accurately.
- Fixed rapid `Ctrl+Z` losing an undo entry before checking `undoRunningRef`, `ReadingPane` trusted-sender remote image reloads when switching between messages sharing identical URLs, `MoveToModal` Enter handling during IME composition, inactive-tab `Ctrl+P` print triggering, 2-second auto-mark-read collapsing manually expanded conversation cards, and StatusBar unsynced-ops refresh after offline IMAP failures.

## [0.2.0] - 2026-12-26

### Added
- **Persistent Outbox & Send/Sync Reliability (A1–A5)**:
  - Added SQLite migration `0011_outbox.sql` and unified persistent outbox (`scheduled` → `sending` → `sent` → `sent_copy_saved`, plus `failed` / `unknown` / `cancelled`) across Desktop, MCP, and CLI with backend `not_before` undo-send, single-message `flush_scheduled_outbox_ui(outbox_id)` vs app-exit flush-all, strict SMTP `Accepted` / `Rejected` / `Indeterminate` classification (never auto-resending `unknown`, never reporting failure once SMTP accepted), and `Message-ID`-deduplicated IMAP Sent copy upload.
  - Added immediate initial-connect catch-up sync in `rustyfox-proto::idle` and independent staggered per-account periodic full-reconcile timers in `tray_idle.rs`.
  - Distinguished transient network errors from server `NO`/`BAD` rejections in the offline pending IMAP op queue, and exposed `list_pending_imap_ops`, `retry_pending_imap_ops`, and `discard_pending_imap_ops` IPC commands wired to the StatusBar unsynced-operations drawer.
  - Hardened `.eml` persistence with atomic temp-file + `sync_all` + rename writes and a 30-day local Quarantine directory (`<data_dir>/Quarantine/<YYYY-MM-DD>/`) for server-side deletions and UIDVALIDITY resets.
  - Added SQLite migration `0012_account_delimiter.sql` to persist server IMAP hierarchy delimiters for accurate parent-folder cascade renames, per-account thread isolation, expanded high-risk attachment blocking + part-scoped cache paths, loopback-only `SMTP_HOST` override restriction, manual filter sync locks, local-timezone `after:`/`before:` search bounds, and redacted rolling diagnostics logs.
- **Desktop Interactions & Mailbox Workflows (B1–B6, D1–D8)**:
  - Rebuilt the mail list selection model (`listSelection.ts`) with single-Tab-stop DOM focus sync, Windows-style click / `Ctrl` / `Shift` / `Home` / `End` / `PageUp` / `PageDown` / `Esc` semantics, fixed-height `34px` in-place bulk bar replacement (0px list shift), multi-select ReadingPane summary view, and backend `bulk_action_by_query` ("select all N matching").
  - Added 30-entry `UndoStack` (`Ctrl+Z` + 8-second undo toast), compose auto-focus & tab-switch cursor preservation with persistent inline retry bar, pinned Mail tab & narrow-window (`960px`) collapsible search/view toolbar, and Reply / Reply All / Forward at the top of the mail context menu.
  - Added **Unified Inbox** (`unified_inbox` aggregating only Inbox folders across accounts), **Move To…** modal (`V` shortcut, fuzzy search, recent folders, context menu / bulk bar / command palette integration), selectable **Search Scope** (`Folder` / `Account` / `All`) with list subject/snippet highlights, and 2-second default mark-as-read delay for new users.
  - Moved MCP status indicator from TitleBar to StatusBar (quiet in `RO`, emphasized in `RW`/error), enforced single-line sender truncation and `ResizeObserver` 1-row attachment collapse in ReadingPane, converted Accounts & Contacts tabs to list-first layouts, replaced technical jargon in Settings/MCP labels with plain copy (keys moved to tooltips), and expanded list checkbox hit targets to `24×24px`.
- **Zero-Dependency Native Motion System (C1–C5)**:
  - Added `apps/rustyfox-desktop/src/motion/` (WAAPI + `document.startViewTransition` + 4-level `System` / `Full` / `Reduced` / `Off` motion setting) and updated `docs/DESIGN.md` and `scripts/check_ui_hygiene.py`.
  - Added intent-driven virtualized list exit/spring-reflow/undo-return/new-arrival animations with opaque `inert` ghost clones, star spring bounce + 8-dot burst (click & `S` shortcut), rolling unread counters, sidebar/segmented/command-palette sliding glides, undo countdown SVG ring, message title shared-element tab morph, directional tab & settings transitions (preserving mounted Mail/Compose tabs), and circular button-origin theme reveal with 150ms reading-pane `iframe` readiness guard.
  - Added signature motion: folded copper-ear envelope dock & parabolic flight into Sidebar Sent (wired strictly to SMTP acceptance; unfolds on `failed`; stays stationary on `unknown`), active Inbox Zero fox-ear stroke draw (only on explicit user clear of the last Inbox/Unified Inbox item), and stacked drag-card ghosts with folder magnetic snap-in/absorb.

### Fixed
- Fixed `RecipientInput` fast-Enter race where stale pre-debounce contact suggestions could overwrite a freshly typed valid email address.
- Fixed `delete_account` to clean up account `outbox_messages` rows and staged `.eml` files, and prevented pre-claim outbox errors from leaving orphaned `scheduled` rows.

## [0.1.4] - 2026-12-23

### Fixed
- **Inline Attachment Classification, Move/Undo & Workspace Hardening**:
  - Added SQLite migration `0010_attachments_is_inline.sql` and MIME/BODYSTRUCTURE `is_inline` detection across `rustyfox-core`, `rustyfox-proto`, `rustyfox-storage`, `rustyfox-mcp-core`, and `ReadingPane.tsx` so inline body/signature images are accurately excluded from attachment counts and strips.
  - Hardened `move_messages_to_role` / `move_messages_to_folder` to return per-message `RestoreFolderItem[]` for reliable multi-folder undo, hardened compose/draft/sync IMAP flows, and persisted sidebar collapse and reading-pane split ratios (`useSettings.ts`, `useMailbox.ts`, `WorkspaceModals.tsx`).
- **Desktop UI Layout, Accessibility & Contrast Polish (D1–D8)**:
  - **Reading Pane Toolbar Overflow (`ReadingPane.tsx`, `useAnchoredPopover.ts`, `tokens.css`)**: Kept primary actions (`Reply`, `Reply All`, `Forward`, `Star`, `Read/Unread`, `Label`, `Archive`, `Trash`, conditional `Unsubscribe`) on the toolbar and consolidated secondary display/message controls (quote toggle, thread expand/collapse, dark-mode `Light Paper`, persistent font zoom controls, open in tab, `.eml` export, `Print`, `View Raw Source` with shortcuts) into a keyboard-accessible `More actions` popover menu; added `@container reading-toolbar` breakpoints (`<640px` icon-only secondary labels with `aria-label`, `<760px` highlight badge collapse) and extracted shared `useAnchoredPopover` hook.
  - **Toast & Quick Reply Clearance (`App.tsx`)**: Raised bottom-right Sonner toast offset from `32px` to `84px` so notifications no longer cover the quick-reply Send / Pop Out buttons.
  - **Attachments Center Column Alignment (`tokens.css`, `AttachmentsTab.tsx`)**: Unified header and data rows via CSS Grid `subgrid` with `max-content` actions track and full-row `grid-column: 1 / -1` for the "Load More" footer.
  - **Titlebar Search Box & Button Alignment (`tokens.css`)**: Locked `.rf-search-bar` width (`flex-shrink: 0`), centered `.rf-btn-primary` / `.rf-btn-secondary` / `.rf-btn-danger` labels, and styled `input[type="range"]` with `accent-color: var(--accent)`.
  - **Accessible Control Names (`McpTab.tsx`, `AccountsAndArchiveTab.tsx`, `FiltersAndLabelsTab.tsx`)**: Associated `<label htmlFor>` / wrapper `<label>` with MCP token, numeric limits, allowlist, and local archive name inputs; added localized `aria-label` / `title` to filter condition/action delete buttons.
  - **Light Blue Accent Contrast (`tokens.css`, `SettingsTab.tsx`, `docs/DESIGN.md`)**: Darkened light-mode Macro Blue `--accent` from `oklch(0.54 0.14 250deg)` to `oklch(0.51 0.14 250deg)` (`#0B68B2`), bringing active tinted chip/badge text contrast above WCAG AA `4.5:1` across `#FFFFFF`, `#FCFCFC`, and `#F5F5F5` surfaces.

## [0.1.3] - 2026-12-22

### Added
- **OTP & Magic-Link Detection**:
  - Added `crates/rustyfox-core/src/otp.rs` (`detect_auth_info` returning `DetectedAuthInfo` with `otp_code` and `magic_link`) wired into `RenderedMessage.auth_info`.
  - Added sticky OTP / magic-link action banner in `ReadingPane.tsx` and recent OTP micro-badge in `MailList.tsx`.
- **RFC 8058 One-Click HTTPS Unsubscribe**:
  - Added strict header-only `extract_one_click_unsubscribe_url` in `crates/rustyfox-core/src/eml.rs` and SSRF public-IP-guarded HTTPS POST sender in `crates/rustyfox-proto/src/unsubscribe.rs`.
  - Added 2 typed IPC commands (`96` total in `apps/rustyfox-desktop/src/bindings.ts`): `get_message_unsubscribe_info` and `unsubscribe_one_click`, plus confirmation dialog and context-menu integration.
- **Unified Command Palette & Live Sync Status Bar**:
  - Expanded `CommandPalette.tsx` with category tabs (`All`, `Mail`, `Contacts`, `Attachments`), inline filter chips, `/` slash commands, plain-text live preview pane, and row action overlay.
  - Added bottom `StatusBar.tsx` with `sync-progress` telemetry (`crates/rustyfox-proto/src/sync.rs`, `tray_idle.rs`, `commands/compose_sync.rs`), connection indicator, error jump action, and message counts.
  - Added missing-attachment hint bar in `ComposeTab.tsx`, plus `StatusBar.test.tsx` and `Phase1To3Interactions.test.tsx`.

### Fixed
- **Frontend Security, Shortcut & State Hardening**:
  - Added strict CSP (`base-uri 'none'; form-action 'none';`) to `printDoc`, `buildSandboxedSrcDoc`, and compose preserved-quote iframes; switched print iframe cleanup to `afterprint` with 60s fallback.
  - Replaced random inline `data:image` CID minting in `ComposeTab.tsx` with deterministic hash-based deduplication to prevent duplicate attachments across autosave/send, and restricted pasted inline images to raster formats (excluding `image/svg+xml`).
  - Escaped fallback plain-text draft body in `MailList.tsx`; guarded `decodeURIComponent` on `#` anchors, quick-reply `saveDraft` rejections, quick-label IME composition, and exact `cid:` boundary matching in `ReadingPane.tsx`.
  - Moved `Ctrl+R`/`Ctrl+Shift+R`/`Ctrl+F`/`Ctrl+Q`/`Ctrl+U` below the `mail`/`message` tab guard and blocked mail shortcuts while popover/context menus are open (`useShortcuts.ts`).
  - Fixed `CommandPalette.tsx` focus theft / `previousFocusRef` clobbering, `Tab` focus trap, `slashIndex` reset on filter shrink, `actionMenuOpen` arrow handling, and `previewCacheRef` invalidation on reopen.
  - Added `ResizeObserver` menu clamping and `Tab` close / focus restoration in `WorkspaceContextMenus.tsx`, sibling collapse button in `Sidebar.tsx`, quote-safe `parseEmailList` + IME guard in `RecipientInput.tsx`, `try/catch` / `.catch()` guards on `lookupPreset`/`pickPath`/`onDeletePermanently`, and `import.meta.env.DEV` gating on `getPreviewQueryParam` and `buildInitialTabs`.
- **Visual Contrast, Layout & Accessibility Polish**:
  - Adjusted `DARK copper` `--accent-ink` to `#0e0e0e` (`5.42:1` contrast) and `LIGHT --status-danger` to `#c42b1c` (`>4.5:1`), aligned blue accent swatch to `#1b71bc`, and brightened dark borders (`#2c2c2c` / `#464646`).
  - Removed `word-break: break-all` on `.rf-addr-link` to fix mid-word recipient wrapping, enabled horizontal scroll on `.rf-reading-toolbar`, added amber tint to missing-attachment hints and MCP token warnings, visually separated destructive MCP permissions with dirty-aware Save, collapsed Sync Policy during new-account creation, demoted secondary Filters run button, and flattened nested card borders to hairline dividers across secondary tabs.
  - Prioritized persistent `errorStatus` in `StatusBar.tsx` with `aria-live="polite"`, fixed `Shift+Tab` container focus escape in `RawSourceModal.tsx` and `AttachmentPreviewModal.tsx`, added `role="table"` and right-aligned size in `AttachmentsTab.tsx`, linked `tablist`/`tabpanel` with arrow navigation and timer cleanup in `SettingsTab.tsx`, and added `scope="col"` on audit/shortcut tables.
- **Startup Bundle & Runtime Performance**:
  - Lazy-loaded 7 secondary workspace tabs (`ComposeTab`, `SettingsTab`, `AccountsAndArchiveTab`, `FiltersAndLabelsTab`, `McpTab`, `ContactsTab`, `AttachmentsTab`) via `React.lazy`, moving `vendor-tiptap` (`162.8 KB`) and `vendor-prosemirror` (`216.8 KB`) off initial preload (`index-*.js`: `628.9 KB` → `463.4 KB`, total eager JS ~`1.44 MB` → `894 KB`).
  - Debounced `railWidth` `localStorage` persistence in `useSettings.ts`, skipped overwriting settings from preview URL params, narrowed `virtualizer.measure()` deps in `MailList.tsx`, cleaned up iframe listeners on unmount in `ReadingPane.tsx`, reused `SIG_SEPARATOR_HTML` in `App.tsx`, and removed dead `[cmdk-*]` CSS rules and duplicate selectors.

## [0.1.2] - 2026-12-21

### Added
- **Folder Sorting & Left Sidebar Workbench**:
  - Added canonical SQL folder role ordering (`inbox` → `sent` → `drafts` → `archive` → `junk` → `trash` → `custom`), tree-aware sorting (`default`, `name_asc`, `name_desc`, `unread_desc`, `manual`), sort popover, drag-and-drop sibling reordering, and right-click Move Up / Move Down / Reset Order actions.
  - Added resizable sidebar rail, persisted sidebar state (`localStorage`: width, collapsed accounts/parents, manual folder orders, account order, account colors, hidden folders, pinned favorites), collapsed account unread badges, hover-only sync button, per-account draft count badges, account quick-compose button, and compact collapsible footer.
  - Added `has_attachment` and local-timezone `today` quick views, conditional folder filter box (`>= 12` folders), Hide/Restore Folder controls in `SettingsTab.tsx`, `.mbox` import/export actions in folder context menus, full label context menu with drag reordering, and modal focus-trap / scroll-lock / Escape handling fixes.
  - Added 4 typed IPC commands (`94` total in `apps/rustyfox-desktop/src/bindings.ts`): `list_account_statuses` (`AccountConnectionStatus` with tightened auth-error matching and `IdleConnectionState::Error` emission), `get_folder_stats`, `open_folder_dir` (with `resolve_folder_storage_dir` fallback for localized folders), and `sync_folder_ui`.
  - Added `Sidebar.test.tsx` and `SidebarMenusAndSettings.test.tsx` along with expanded Rust and frontend regression tests.
- **Collapsible Reading Pane Header & Address Context Menus**:
  - Added `MessageHeaderMeta.tsx` (`main`/`compact` variants, persisted `rf.headerExpanded`), clickable `mailto:` links, redundant `email <email>` deduplication in UI and `crates/rustyfox-core/src/eml.rs`, `Me` self badge, `To`/`Cc` duplicate indicator, `Reply-To` mismatch and display-name spoof warnings, inline recipient filter when unique recipients `>= 10`, and metadata row (size, clickable folder pill, `Message-ID` copy, local/UTC tooltip).
  - Added address, row, and subject context menus supporting copy (email/full/domain/comma or semicolon list/all parties), compose, reply-only, global `from:`/`to:`/`cc:` search, deduped add-to-contacts (preserving existing `group_name`/`notes`), view in contacts (`ContactsTab.tsx` `initialSearch`), remote-image trust/untrust, reject sender, and copying subject / `Message-ID` / `.eml` path.

### Fixed
- **Inline Body/Signature Image Exclusion**:
  - Replaced `render_html_with_cids` with `render_html_and_visible_attachments` (using public `percent_decode_cid` in `crates/rustyfox-core/src/html.rs`) so inlined `cid:` body/signature images are hidden from the Reading Pane attachment strip, thread attachment count badges, and Forward attachments while preserving SQLite `attachments` rows.
  - Updated `list_attachments_center` in `crates/rustyfox-storage/src/db/messages_search.rs` to exclude all non-empty `content_id` image parts of any size (including `application/octet-stream` image extensions) while retaining regular image attachments and non-image CID parts.
- **Sync, Storage, Protocol & Concurrency Hardening**:
  - Added SQLite migrations `0008_folders_sync_init.sql` (`sync_initialized`) and `0009_pending_op_origin.sql` (pending operation origin), coalescing pending-op queue, DB-only local move helper, and retention exclusions.
  - Hardened `rebuild_index` (`crates/rustyfox-storage/src/mbox.rs`) to preserve partial rows, flags, UIDs, and escaped account paths.
  - Added `BODYSTRUCTURE` NIL fallback, per-folder sync error isolation, and P0 sync-loss guards (`tray_idle.rs`, `crates/rustyfox-proto/src/sync.rs`).
  - Hardened partial-sync filters, retention slack, older-message sync, UID matching, writeback ordering, and `EXPUNGE` handling (`imap.rs`, `sync.rs`).
  - Stabilized `IMAP IDLE` backoff and polling, blocked Exmail `qq.com` fallback in `autoconfig.rs`, loaded native TLS root certificates (`tls.rs`), and added SMTP timeouts (`smtp.rs`).
  - Shared storage and sync locks across desktop and `rustyfox-mcp-core`, making IMAP writebacks atomic and post-commit.

## [0.1.1] - 2026-12-21

### Added
- **Per-Account Custom Local Sync Policy (`AccountSyncPolicy`)**:
  - Added 5 user-selectable sync presets for IMAP accounts in `AccountsAndArchiveTab.tsx`, including **「暂不拉取（已有本地邮件）」** (`auto_sync_enabled = false`, `time_window = new_only`), **Light Storage (30d · Body Only)**, **Balanced Daily (90d · Full ≤10 MB)**, **Full Backup**, and **Headers Only (Download on Open)**.
  - Added configurable time windows (`all`, `days7`, `days30`, `days90`, `days180`, `days365`, `since_date`, `new_only`), 3 download depths (`headers_only`, `body_only`, `full`), inline `cid:` image auto-caching up to `download_inline_images_kb` (embedded safely as `data:` URIs), per-message auto-download cap (`max_auto_download_mb`), Junk/Trash sync toggle, per-folder `excluded_folders` exclusion, `hydrate_on_open` mode, `retention_policy` (always protecting starred and labeled messages and never deleting remote IMAP mail), per-folder message cap, background full-reconcile interval (`sync_interval_mins`), and a **Load Older Messages** folder footer action (`sync_folder_older_ui`).
  - Extended SQLite schema to migration v7 (`0007_account_sync_policy.sql`), added recursive MIME `BODYSTRUCTURE` parser (`bodystructure.rs`), `parse_header_only_bytes` (preserving `.eml` SSOT for complete messages only), single-section IMAP attachment fetch (`BODY.PEEK[<section>]`), and MCP sync-state hints/uncached guards in `rustyfox-mcp-core`.
- **Double-Click Attachment System Launch**:
  - Single-click on an attachment chip previews in-app (with 220ms click debounce), while double-clicking an attachment chip or attachment center row launches the system default application (`open_attachment_with_system_app`) via `<data_dir>/AttachmentCache` with Windows `:Zone.Identifier` (Mark of the Web) ADS and executable/script extension blocking.
  - Added an **Open with System App** button in `AttachmentPreviewModal.tsx` and `AttachmentsTab.tsx`.
- **In-App Updater Acceleration & Progress Telemetry**:
  - Enabled system-proxy detection and 6-way parallel HTTP Range installer download (`commands/updater.rs`) with automatic single-stream fallback on non-Range servers.
  - Added live percentage progress bar, throughput speed readout, and fallback **Browser Download** button in `SettingsTab.tsx`.
- **IMAP/SMTP Auto-Discovery & Expanded Provider Presets**:
  - Added `crates/rustyfox-proto/src/autoconfig.rs` (Autoconfig/ISPDB/DNS SRV/MX/host probe), `probe_smtp_tls` with TLS fallback in `smtp.rs`, and 5 additional email provider presets (`Yahoo Mail`, `Fastmail`, `Zoho Mail`, `Zoho Mail (China)`, `Sohu Mail`) in `crates/rustyfox-core/src/presets.rs`.

## [0.1.0] - 2026-12-21

### Added
- **Brand Identity & Desktop Icons (`bc3fc8a`)**:
  - Added `.eml` Fold Mark brand icon (`assets/brand/rustyfox-*.svg`), multi-resolution Windows `.ico`/`.png` app icons, SVG favicon, titlebar `BrandMark`, and light/dark README lockups.
- **Daily-Driver Rich-Text Reading & Authoring**:
  - Expanded `ReadingPane.tsx` with HSV-calibrated luminance-aware dark paper adaptation (`adaptHtmlForDarkPaper`) paired with an explicit `"原色白底"` / `"Light Paper"` toggle (`rf.darkSafePaper`), safe plaintext rendering, reply-quote-only collapsing, 1x1/2x2 tracking pixel hiding, `ResizeObserver` iframe auto-sizing, `#anchor` and `mailto:` cc/bcc/body forwarding, clean printable temp-iframe `Ctrl+P`, and multi-sender remote image trust.
  - Upgraded `ComposeTab.tsx`, `RecipientInput.tsx`, and `SignatureManager.tsx` with full TipTap formatting (Underline, Strike, H2, inline Link popover, HR, Insert Image, Clear Formatting, Undo/Redo), collapsible preserved quote card, serialized draft saves, send-countdown lock/close guard, IME-safe recipient pills (paste/Tab/double-click editing), and account-scoped/global signature assignment.
  - Enhanced `rustyfox-core` & `rustyfox-proto`: GB18030 decode fallback and non-ASCII Q-encoding preservation (`mime.rs`), `all_to()`/`all_cc()`, empty `<>` Message-ID normalization, plaintext-only `.eml` fidelity, nested `.eml` attachment naming, CID exclusion from `has_attachment` (`eml.rs`), allowlisted inline CSS `style` filtering and preheader `.class { display: none }` inlining (`html.rs`), international reply/forward prefixes (`threading.rs`), 64-term search cap (`search.rs`), raster image sniffing for `application/octet-stream` with 80-image cap (`remote_img.rs`), and RFC 2822 `format_from_header` quoting (`smtp.rs`).
- **Workspace Interactions, Motion & Secondary Management Tabs**:
  - Added `useAnimatedPresence` modal/popover transitions, tactile button press feedback, and resolved Contacts tab freeze/layout regressions.
  - Hardened `ConfirmDialog`, `CommandPalette` (`Ctrl+K` toggle), `RawSourceModal`, `AttachmentPreviewModal`, and `WorkspaceContextMenus` (`offsetWidth`/`offsetHeight` viewport clamping, unified `mailTargetIds`, focus traps, scroll lock, capture `Escape`).
  - Improved `Sidebar` (collapsible `/` folder tree, collapsed rail unread dots), `MailList` (virtualizer key sync, Shift anchor fallback, draft delete confirmation), `useMailbox` (head-merge background refresh preservation, `viewKey` stale-row reset, closed tab eviction), and all secondary tabs (`McpTab`, `ContactsTab`, `AttachmentsTab`, `FiltersAndLabelsTab`, `AccountsAndArchiveTab`, `SettingsTab`) with `zh-CN`/`en-US` parity and `check_ui_hygiene.py` compliance.

### Security, Protocol, Storage & CI Hardening
- **Storage & `.eml` SSOT**: Collision-safe `safe_id_dir_segment`, cross-account thread and filter isolation, `rebuild_index` preserving labels/localized IMAP folders and handling ID collisions, account-scoped `set_default_signature`, and Windows `:Zone.Identifier` (Mark of the Web) ADS on saved attachments.
- **IMAP/Sync Reliability**: Two-phase IMAP writeback (`finalize_imap_writeback` / `finalize_folder_imap_writeback`), dead-letter pending-op retention against sync resurrection, `logout_with_timeout`, and `UIDVALIDITY` reset rebinding without Message-ID.
- **MCP & Updater Hardening**: Policy limit bounds validation, `reply`/`forward` `allow_read` enforcement, nonce-bounded resource headers, HTTP `Origin`/Bearer checks, stdio proxy hardening, and `updater.rs` Drop cleanup.
- **CI & NSIS Installer**: SHA-pinned GitHub Actions in `.github/workflows/ci.yml`, dual-workspace `cargo-deny` (`unknown-git = "deny"`), and explicit `$SYSDIR\WindowsPowerShell\v1.0\powershell.exe` path in `nsis/hooks.nsh`.

## [0.0.4] - 2026-12-21

### Added
- **Bilingual Chinese (`zh-CN`) & English (`en-US`) Compatibility**:
  - Added zero-dependency type-safe frontend `i18n` (`apps/rustyfox-desktop/src/i18n/{zh-CN,en-US,index}.ts*`) supporting `"system" | "zh-CN" | "en-US"` persisted via `rf.language` (`?lang=` preview override supported) and synced to `<html lang>` + reading-pane `<iframe lang>`.
  - Added Tauri host runtime locale state (`locale_is_zh: AtomicBool`) and `set_app_language` IPC (`84` total commands in `bindings.ts`), live rebuilding system tray menu items, dynamic unread tooltip, Windows native notifications, file picker titles/filters, and localized command errors.
  - Localized all desktop components, modals, context menus, mail workbench, compose/quick-reply headers & subjects, contacts sorting, provider presets (`localizePreset`), and standard folder labels (`localizeFolderName`), plus an **Interface Language** switcher in Settings and Command Palette.
  - Enabled bilingual Windows NSIS installer (`"languages": ["English", "SimpChinese"]` in `tauri.release.conf.json`), English CLI archive defaults (`"Thunderbird Archive"` / `"EML Archive"` in `rustyfox-cli`), automated `src/__tests__/i18n.test.tsx`, and [`README.zh-CN.md`](README.zh-CN.md).
- **50,000-Message Synthetic Scale Benchmark (`scale_50k_bench`)**:
  - Added `crates/rustyfox-storage/benches/scale_50k_bench.rs` and documented 50k-message `divan` latency, allocation, and `EXPLAIN QUERY PLAN` findings in [`docs/perf-baseline.md`](docs/perf-baseline.md).

### Performance, Reliability & Sync Hardening
- **Non-Blocking Tauri IPC & Lazy Thread Loading**:
  - Migrated synchronous SQLite/CPU-bound desktop IPC handlers (`list_accounts`, `list_folders`, `list_thread_headers`, `list_draft_attachments`, `list_trusted_remote_senders`, `trust_remote_sender`, `untrust_remote_sender`, `build_reply_quote_ui`, and label/filter/signature/contact/MCP commands in `commands/org_mcp.rs`) to `async fn` + `tokio::task::spawn_blocking` backed by `StoragePool`.
  - Updated `get_message_detail` to load only the selected message body alongside lightweight sibling headers (`body_loaded: false`) and added `get_thread_item_body` (`ReadingPane.tsx` auto-expands selected + latest + up to 3 latest unread items, and caps "Expand All" loads to 20 per click).
- **Background Refresh Preservation & Tab Cache Eviction (`useMailbox`)**:
  - Added `mergeHeadMessages`, `mergeHeadThreads`, and `refreshFoldersAndLabelsOnly` so background `IMAP IDLE` refreshes prepend incoming items without dropping loaded tail pages or resetting selection, and added `evictTabDetails` on message tab close (covered by `apps/rustyfox-desktop/src/__tests__/useMailbox.test.tsx`).
- **Incremental INBOX Sync, IDLE Reconnect & Stream Timeout Hardening (`rustyfox-proto`)**:
  - Added `SyncMode::IncrementalInbox` (`UID FETCH <last_uid+1>:*`, skipping `LIST` and ignoring RFC 3501 highest-UID echo) alongside periodic 30-minute full reconcile + `AppState` `sync_dirty` reruns (`MAX_DIRTY_RERUNS = 3`).
  - Added reconnect catch-up `on_change` trigger in `idle.rs` for messages arriving during offline gaps, `collect_stream_with_idle_timeout` (`45s` metadata / `90s` body per-item idle reset, `10 min` total cap) in `imap.rs`, `SYNC_BATCH_SIZE = 16`, and orphan `.eml` file cleanup on SQLite batch rollback in `sync.rs`.
- **Bounded Thread Grouping (`rustyfox-core` & `rustyfox-storage`)**:
  - Removed subject-only `thr_subj_*` fallback in `crates/rustyfox-core/src/eml.rs` and enforced a 30-day `SUBJECT_THREAD_WINDOW_SECS` window plus `MAX_THREAD_MESSAGES = 100` cap in `StorageStore::resolve_thread_id`.

## [0.0.3] - 2026-12-21

### Added
- **MCP `2025-11-25` Upgrade (`rmcp 3.16` + `schemars 1.2`)**:
  - Replaced hand-rolled JSON-RPC dispatch in `rustyfox-mcp-core` with `rmcp::ServerHandler` and `StreamableHttpService` (`LocalSessionManager`) behind existing localhost-only Host/Origin guards, dynamic `mcp_policy.toml` gates, and constant-time Bearer token auth.
  - Added typed `schemars` input/output JSON Schemas (`outputSchema` + `structuredContent`) and `ToolAnnotations` (`readOnlyHint` / `destructiveHint` / `idempotentHint` / `openWorldHint`) across all 19 MCP tools while retaining zero policy-editing or updater tools and legacy uninitialized stdio compatibility for `mcp-policy` gates.
  - Added `rustyfox://mailbox/inbox`, `rustyfox://account/{account_id}/inbox`, `McpEventBus`, `resources/subscribe` / `unsubscribe`, and live SSE `notifications/resources/updated` wired to desktop background `IMAP IDLE`, `sync_account_ui`, and MCP `sync_now` (with fail-closed policy enforcement on event dispatch).
  - Upgraded `rustyfox-mcp` stdio proxy to negotiate `Mcp-Session-Id` sessions, stream chunked SSE notifications from desktop HTTP, and cleanly send `DELETE /mcp` on EOF.
- **Headless CLI `--json` & Agent Skill**:
  - Added global `--json` single-line envelope (`schema_version=1`, `ok`, `command`, `data`/`error`) plus `list-folders` and `get-message` (untrusted-content framed) subcommands in `rustyfox-cli`, along with `crates/rustyfox-cli/tests/cli_json.rs`.
  - Added in-repo agent integration guide `skills/rustyfox/SKILL.md`.
- **Standardized ARM64 Release Pipeline & Read-Only CI**:
  - Added `scripts/release-arm64.ps1` (supports `-DryRun`, version manifest verification/bump, dual `cargo audit`, `verify_pe_arm64.py`, `rust-anything app replay`, path-only updater signing, and `latest.json`/`SHA256SUMS.txt` staging).
  - Bundled `rustyfox-cli.exe` and `rustyfox-mcp.exe` directly inside `RustyFox_0.0.3_arm64-setup.exe` via `tauri.release.conf.json` (`externalBin`) + `nsis/hooks.nsh` (non-truncating User `PATH` registration), and updated desktop MCP Settings to auto-resolve the installed sibling `rustyfox-mcp.exe` path.
  - Added `.github/workflows/ci.yml` (`windows-11-arm` read-only dual-workspace verification and unsigned PE `0xAA64` release build checks).

### Security, Performance & Stability
- **SQLite Migration `0006` & Storage Hardening**:
  - Added `0006_perf_indexes.sql` (`idx_attachments_message_id`, `idx_messages_folder_unread`, `idx_messages_date_desc`, `idx_messages_folder_msgid`), targeted folder unread count refreshes, account-scoped DB search/label queries, transactional `.eml` delete deferral, and bounded `mbox` line-length + rollback handling.
- **Desktop Path Guards & Feature Isolation**:
  - Added `pick_dialog_path` and approved external read/write path tracking (`is_forbidden_write_target` blocking writes into `data_dir` or the `mcp_policy.toml` directory), per-account sync locks, and optional `dev-mcp-bridge` feature gating (`mcp-bridge:default` removed from default capabilities).
- **Protocol, MCP & Frontend Hardening**:
  - Added `McpPolicy::fail_closed()` for empty/malformed policy files, `lettre`-aligned `extract_mailbox_domain`, bounded IMAP plaintext line reads and exact RFC 6154 capability/special-use matching, Unicode case-folding fix in `threading.rs`, and expanded UI hygiene rules in `scripts/check_ui_hygiene.py`.
  - Extracted `previewMock.ts`, deduplicated `types.ts` against `bindings.ts` (removing unused `mockCommands`), and added `RecipientInput.test.tsx` plus expanded `ReadingPane.test.tsx` coverage.

### Changed
- Cleaned up stale local `HANDOFF.md`, added `/dist-release/` to `.gitignore`, and aligned `README.md` / `docs/FEATURE_MAPPING.md` with `82` IPC commands, `7` events, MCP `2025-11-25`, and CLI `--json`.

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
