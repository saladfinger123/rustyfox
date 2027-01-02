# RustyFox 功能与代码全链路映射（Feature Mapping）

> 本文档对应当前仓库基线（Windows 11 ARM64 / `aarch64-pc-windows-msvc` · Tauri 2 + React 19 + Rust 2024 Workspace），用于快速定位“用户功能 ↔ 前端模块 ↔ Tauri IPC/事件 ↔ Rust 核心库 ↔ 磁盘/数据库持久化 ↔ 自动化验证”。

---

## 1. 端到端分层架构

```mermaid
flowchart LR
  UI["React 19 UI (App / Sidebar / MailList / ReadingPane / ComposeTab / ContactsTab / AttachmentsTab / SettingsTab)"] --> Hooks["Hooks (useMailbox / useSettings / useShortcuts)"]
  Hooks --> API["IPC 封装 (src/api.ts -> tauri-specta src/bindings.ts + plugin-dialog)"]
  API --> Host["Tauri 2 宿主 (src-tauri/src/lib.rs · 84 IPC + 7 Events)"]
  Host --> Core["rustyfox-core (MIME / MUTF-7 / vCard / EML / 搜索 DSL / 会话 / 过滤 / HTML 消毒)"]
  Host --> Storage["rustyfox-storage (EmlStore SSOT / StoragePool + SQLite WAL+FTS5 / mbox / CredMan)"]
  Host --> Proto["rustyfox-proto (rustls / IMAP 同步+写回+IDLE+目录管理 / SMTP / 远程图片代理)"]
  Host --> McpCore["rustyfox-mcp-core (rmcp 2025-11-25 / Streamable HTTP / SEP-2640 Skills / 24 Tools / EventBus)"]
  Stdio["rustyfox-mcp (stdio dynamic auto-reconnect + SSE proxy / read-only WAL fallback)"] --> McpCore
  CLI["rustyfox-cli (11 个子命令 · --json 稳定信封)"] --> Storage
  CLI --> Proto
  Storage --> Disk["Mail/.../*.eml + rustyfox.db + Windows 凭据管理器"]
```

---

## 2. 核心功能 → 全链路代码映射总表

| 功能域 | 前端入口（UI / Hook） | Tauri IPC / Event | Rust 后端核心实现 | 持久化 / 外部交互 | 自动化测试与门禁 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **账户生命周期、预设与自定义签名系统** | `AccountsAndArchiveTab.tsx`, `AccountFormPanel.tsx`, `SignatureManager.tsx`, `RichSignatureEditor.tsx`, `ComposeTab.tsx`, `useMailbox.ts` | `list_presets`, `lookup_preset`, `list_accounts`, `test_imap_connection`, `add_imap_account`, `update_imap_account`, `delete_account`, `list_signatures`, `upsert_signature`, `delete_signature`, `set_default_signature`, `sanitize_signature_html_ui`, `validate_signature_image_ui`, `import_signature_html_file`, `list_account_signatures`, `set_account_signature` | `rustyfox-core::presets`, `rustyfox-core::signature`（专用签名 HTML 清洗、位图魔数/像素/体积校验、表格可读纯文本转换）, `rustyfox-proto::imap::probe_imap_tls`, `rustyfox-storage::db`（多套命名富文本签名、每签名分隔线开关 `include_separator` 与旧纯文本一键转换）, `secrets.rs` | `accounts`, `folders`, `signatures`（含 `0020_signature_separator.sql`）, `account_signatures` 表；密码/授权码存 Windows 凭据管理器；隔离 iframe 可视/源码双模编辑、`.html` 沙箱相对图导入、写信原子块与 `cid:` 去重内嵌 | `signature::tests::*`, `presets::tests::*`, `db::tests::migration_0020_*`, `smtp::tests::rich_business_signature_mime_*`, `RichSignatureFlow.test.tsx` |
| **通讯录、历史联系人联想与 vCard 导入** | `ContactsTab.tsx`, `RecipientInput.tsx`, `ComposeTab.tsx` | `list_contacts`, `upsert_contact`, `delete_contact`, `suggest_contacts`, `import_contacts_vcf`, `export_contacts_vcf` | `rustyfox-core::vcard`（vCard 2.1/3.0/4.0 + QP + GB18030/UTF-8 解析导出）, `rustyfox-storage::db`（通讯录 + `messages` 历史往来频次聚合联想） | `contacts` 表；发信自动更新收件人频次与最近往来时间；支持导入 Foxmail `.vcf` | `vcard::tests::parses_foxmail_qp_...`, `db::tests::signatures_contacts_suggestions_...` |
| **文件夹管理与拖拽归档** | `Sidebar.tsx`, `MailList.tsx`, `App.tsx`, `useMailbox.ts` | `list_folders`, `create_folder`, `rename_folder`, `delete_folder`, `mark_folder_all_read`, `empty_trash_folder`, `move_messages_to_folder` | `rustyfox-core::mime::encode_mutf7_folder`, `rustyfox-proto::imap`（`CREATE`/`RENAME`/`DELETE`/`STORE`/`MOVE`/`EXPUNGE`）, `rustyfox-storage::db` & `eml_store` | 重命名/删除/清空废纸篓同步维护磁盘 `.eml` 目录树与 `imap_pending_ops` | `mime::tests::encodes_and_decodes_mutf7_folders_roundtrip`, `imap::tests::folder_crud_helpers_...`, `src-tauri` `validates_folder_leaf_names_safely` |
| **IMAP 同步、StartTLS、IDLE 与双向写回** | `TitleBar.tsx`, `useMailbox.ts`, `useShortcuts.ts` | `sync_account_ui`, Event `mailbox-updated`, `set_message_flags`, `move_messages_to_role`, `move_messages_to_folder`, `restore_messages_to_folders`, `delete_messages_permanently` | `rustyfox-proto::imap`（`StartTls`/`ImplicitTls`、`STORE`/`MOVE`/`COPY`+`EXPUNGE`/`APPEND`、写回上限防阻塞）, `sync.rs`（两阶段拉取+`UID FETCH` 失败保护+`UIDVALIDITY` 重建）, `idle.rs`（25m 续期+指数退避） | `folders.uid_validity/last_uid`, `imap_pending_ops`（写回失败重试队列） | `rustyfox-proto` `imap::tests::*`, `sync::tests::*` |
| **写信、回复/转发、草稿附件、内嵌贴图、5s 撤回、定时发送与无回复提醒** | `ComposeTab.tsx`, `ScheduledQueuePanel.tsx`, `FollowupsQueuePanel.tsx`, `ScheduleTimeModal.tsx`, `InterruptedOutboxBanner.tsx`, `RecipientInput.tsx`, `ReadingPane.tsx`, `Sidebar.tsx`, `App.tsx`, `utils/signatures.ts` | `send_email_ui`, `schedule_send_email_ui`, `schedule_user_send_email_ui`, `reschedule_outbox_message_ui`, `send_scheduled_outbox_now_ui`, `cancel_scheduled_send_ui`, `move_outbox_to_draft`, `list_followup_reminders_ui`, `get_message_followup_ui`, `set_message_followup_ui`, `snooze_followup_reminder_ui`, `mark_followup_done_ui`, `cancel_followup_reminder_ui`, `resolve_followup_location_ui`, `check_scheduled_and_followups_now_ui`, Events `outbox-send-result` / `outbox-recovered` / `followup-updated` / `followup-due` | `rustyfox-proto::outbox`（`OutboxScheduleKind::Undo` / `UserScheduled`、`claim_due_user_scheduled_for_sending` 原子领取、`MISSED_SCHEDULE_GRACE_SECS=600` 10 分钟容错、SMTP 成功后起算相对无回复提醒）, `rustyfox-storage::db::outbox` & `db::followup`（统一规范化 `rfc_message_id` 比对、`Auto-Submitted`/退信过滤、`rebuild-index` 保留提醒） | `outbox_messages`（`0021` 扩展 `schedule_kind`/`interrupted_reason`/`followup_*`）与 `followup_reminders` 表（以 `(account_id, rfc_message_id_norm)` 关联，本机与服务器已发送副本合并及 `rebuild-index` 均不丢不重）；桌面退出不提前发出也不取消用户定时邮件；周期轮询替代长 sleep | `db::tests::scheduled_send_*`, `db::tests::followup_*`, `outbox::tests::*`, `src-tauri` `scheduled_send_*`, `ScheduledAndFollowup.test.tsx` |
| **邮件列表、会话模式、排序分组与多选** | `MailList.tsx`, `TitleBar.tsx`, `useMailbox.ts`, `useSettings.ts` | `search_messages`（`sort_by`, `group_by_thread`）, `list_thread_headers` | `rustyfox-core::search`, `threading.rs`, `db/messages_search.rs`（`search_messages_page_sorted` & `search_threads_page`） | `messages` + `messages_fts`（FTS5 `trigram` 与 `messages.rowid` 对齐 + 1-2 字兜底）；支持会话模式折叠展开、日期分组、Shift 范围多选/Ctrl+A、垃圾邮件与一键拒收发件人 | `db::tests::searches_...`, `db::tests::conversation_mode_sorting_attachments_center_...`, `oracles/search-query` |
| **阅读窗格、堆叠会话、会议邀请卡片、高亮、打印与 `.eml` 导出** | `ReadingPane.tsx`, `StackedThreadCard.tsx`, `MeetingInviteCard.tsx`, `MessageHeaderMeta.tsx`, `RawSourceModal.tsx`, `utils/trackingPixels.ts`, `utils/calendarFormat.ts`, `src-tauri/src/lib.rs` | `get_message_detail`, `get_thread_item_body`, `fetch_message_calendar_invite`, `open_calendar_invite_with_system_app`, `get_message_raw_source`, `export_message_eml`, `fetch_remote_images`, `list_trusted_remote_senders`, `trust_remote_sender`, `untrust_remote_sender`, `open_external_url` | `rustyfox-core::html`, `rustyfox-core::calendar`（256 KiB 有界纯 Rust RFC 5545 解析、`VTIMEZONE`/IANA/Windows 时区、`RRULE`/`RECURRENCE-ID`、严格 `https://` 入会链接与域名边界校验、双向控制字符剥离、无文件名 `multipart/alternative` 与 `.ics` 附件去重）, `rustyfox-storage::db::calendar`（`0023_calendar_events.sql` 同账户防伪造更新/取消追踪）, `rustyfox-proto::remote_img` | `trusted_remote_senders` 表、`message_calendar_events` 表（`0023` 按需写入，无全库扫描）、`localStorage` `rf.blockTrackingPixels`（默认 `true`）；会议卡片仅展示与通过 MOTW 用系统日历打开（认证失败或垃圾邮件隐藏入会与打开按钮），不提供 RSVP/写日历；始终拦截追踪像素 | `calendar::tests::*`, `db::calendar::tests::*`, `html::tests::strips_scripts_...`, `remote_img::tests::*`, `MeetingInviteCard.test.tsx`, `TrackingPixelBlocking.test.tsx`, `RemoteImagePolicy.test.tsx`, `src-tauri` `validates_external_urls_and_mcp_policy` |
| **全局附件管理中心、应用内预览与安全导出** | `AttachmentsTab.tsx`, `AttachmentPreviewModal.tsx`, `ReadingPane.tsx` | `list_attachments_center`, `read_attachment_preview`, `read_attachment_binary`（二进制 `tauri::ipc::Response`）, `extract_attachment_to_downloads`, `extract_attachment_to_path`, `extract_all_attachments_to_dir` | `rustyfox-storage::db::list_attachments_center`, `rustyfox-core::eml::extract_attachment_bytes`, `src-tauri::build_attachment_preview` & `write_attachment_safely` | 按分类（PDF/文档/表格/图片/压缩包）浏览全部附件；支持图片/PDF/文本 5 MB 安全预览（图片/PDF 经二进制 IPC → Blob URL 免 base64 膨胀；SVG 强制源码隔离）、另存为、全部保存并写 `:Zone.Identifier` | `db::tests::conversation_mode_sorting_attachments_center_...`, `src-tauri` `attachment_write_sanitizes_deduplicates_and_writes_motw` |
| **彩色标签与自动化邮件规则（Filters）** | `FiltersAndLabelsTab.tsx`, `Sidebar.tsx`, `ReadingPane.tsx`, `MailList.tsx` | `list_labels`, `upsert_label`, `delete_label`, `get_labels_for_messages`, `set_messages_label`, `list_filters`, `upsert_filter`, `delete_filter`, `reorder_filters`, `run_filters_on_folder` | `rustyfox-core::filters`（All/Any 条件含 `SizeKb` + 动作含 `MarkUnread`/`MoveToJunk`）, `rustyfox-storage::db`（规则优先级与试运行预览） | `labels`, `message_labels`, `filters` 表；同步拉新时自动触发规则 | `filters::tests::evaluates_...`, `db::tests::labels_and_filters_crud_dry_run_and_apply`, `db::tests::conversation_mode_sorting_attachments_center_...` |
| **开放 `.eml` SSOT、mbox 流式导入与索引重建** | `AccountsAndArchiveTab.tsx`, `api.ts` | `import_mbox_ui`, `import_eml_ui`, `export_mbox_ui`, `rebuild_index_ui`, Event `import-progress`, `@tauri-apps/plugin-dialog` | `rustyfox-storage::eml_store`（NTFS 安全路径/原子移动/删除/目录清理）, `mbox.rs`（`BufReader` 流式切分、严格 `From` 判定、128 MB 保护、进度回调、按文件夹去重与取消控制、`rebuild_index`） | `<data_dir>/Mail/<account>/<folder>/<YYYY-MM>/<ts>_<id>.eml` 为单一事实来源 | `eml_store::tests::*`, `db::tests::moves_and_deletes_eml_ssot_consistently_...`, `mbox::tests::*` |
| **从其他邮件客户端导入（Thunderbird / Betterbird / SeaMonkey）** | `ClientImportPanel.tsx`, `AccountsAndArchiveTab.tsx`, `AccountFormPanel.tsx`, `ReadingPane.tsx`, `api.ts` | `scan_email_clients`, `inspect_manual_client_profile`, `authorize_external_account_storage`, `get_client_import_state`, `clear_client_import_result`, `check_client_import_disk_space`, `start_client_import`, `cancel_client_import`, Event `client-import-progress` | `rustyfox-storage::client_import`（`ClientImportSource` 来源抽象、只读 `profiles.ini`/`prefs.js` 数据解析、中文/哈希/MUTF-7 文件夹名还原、基于 `.msf` 与内容头的 mbox + Maildir、运行态检测、临时副本 WAL 只读通讯录含 TB 102+ `_vCard` 合并、单账户外部目录显式授权、磁盘空间预检、单封失败与文件夹失败分离、中途致命错误保留已提交结果、后台内存态任务恢复与退出安全取消） | 本地文件夹与 POP3 邮件落盘为稳定防冲突 ID（不含显示名与语言）的独立 `LocalArchive`；IMAP 离线缓存默认不勾选且仅入独立归档；Microsoft OAuth 账户不可勾选设置且不进待完成列表（离线缓存仍可选）；待完成 IMAP 设置仅内存预填并净化导入 HTML 签名，验证通过后写入 `accounts`/`signatures`；不触碰 `logins.json`/`key4.db` | `client_import::tests::*`, `mbox::tests::item5_*`, `src-tauri` `client_import_rejects_forged_ids_and_unapproved_manual_paths` & `item2_authorize_external_account_storage_*`, `ClientImport.test.tsx` |
| **双模 MCP 服务、策略边界、SEP-2640 与多 Agent Skill 安装** | `McpTab.tsx`, `TitleBar.tsx`, `McpApprovalModal.tsx` | `get_mcp_settings`, `save_mcp_policy_ui`, `list_mcp_approvals`, `resolve_mcp_approval`, `list_mcp_audit_log`, `list_skill_targets`, `install_skill_targets`, `uninstall_skill_target`, `export_skill_to_dir` | `rustyfox-mcp-core`（`rmcp` `2025-11-25` + `2025-03-26`/`2025-06-18` 兼容、SEP-2640 `io.modelcontextprotocol/skills`、服务端 `instructions`、24 个工具与严格参数校验、默认隐藏 30 天内验证码/登录/重置密码邮件 `hide_auth_messages`、多 Agent Skill 安装器与冲突/符号链接保护）、`rustyfox-mcp`（动态自动重连 + 断线只读回退，发信/不确定写永不重试）、`rustyfox-storage::data_dir`（三端统一目录解析与空壳恢复） | `mcp_policy.toml`（写开关默认 `false`，`hide_auth_messages` 默认 `true`，高危三态 `false`/`"ask"`/`true`）、`messages.is_auth_message`（`0022_auth_message_privacy.sql`）、`mcp_audit_log`、`installed_skills.json`；桌面启动静默更新已装且未修改的 Skill | `mcp-core` `http::tests::*` + `router::tests::*` + `skill::tests::*` + `skill_install::tests::*`, `rustyfox-mcp` `e2e_process`, `C5SkillInstaller.test.tsx` |
| **系统托盘驻留、任务栏未读角标、单实例、多屏记忆与系统 `mailto:` 接管** | `App.tsx`, `SettingsTab.tsx`, `useSettings.ts`, `useNativeWindowBridge.ts`, `api.ts` | `set_app_behavior_prefs`, `update_tray_unread_count`, `set_taskbar_badge_mode`, `send_test_notification`, `quit_app`, `take_pending_mailto`, Events `tray-action` / `open-message` / `new-mail-arrived` / `open-mailto` | `src-tauri/src/lib.rs`, `taskbar_badge.rs`（纯 Rust 32×32 RGBA 4×超采样抗锯齿 + 2× 像素对齐位图字形绘制、按渲染键缓存零重复重绘、启动与托盘恢复重设 `set_overlay_icon`）, `tauri-plugin-single-instance`, `tauri-plugin-deep-link`, `tauri-plugin-window-state`, `TrayIconBuilder`, `tauri-plugin-notification` | `localStorage` `rf.closeToTray` / `rf.desktopNotifications` / `rf.taskbarBadgeMode`（`count`/`dot`/`off`，默认 `count`）；与托盘提示共用未读总数；单实例唤醒主窗并转发 Windows `mailto:` 参数；窗口位置/尺寸/最大化跨重启记忆 | `src-tauri` `taskbar_badge::tests::*`, `parses_mailto_uris_safely_...`, `TaskbarBadgeSettings.test.tsx` |
| **多标签工作区、软件设置、中英双语、在线更新、快捷键与无障碍** | `App.tsx`, `TitleBar.tsx`, `Sidebar.tsx`, `MailList.tsx`, `SettingsTab.tsx`, `ConfirmDialog.tsx`, `CommandPalette.tsx`, `useSettings.ts`, `i18n/*`, `tokens.css` | `get_shell_status`, `set_window_theme`, `set_app_language`, `open_data_dir`, `untrust_remote_sender`, `rebuild_index_ui`, `check_for_update`, `install_pending_update`, Event `update-progress` | `src-tauri/src/lib.rs`, `tray_idle.rs`, `commands/updater.rs`（`window-vibrancy` Mica、Decorum Snap 悬浮、运行时中英双语与托盘/通知联动、`tauri-plugin-updater` pure-Rust TLS + minisign 验签、Demo 标记隔离、双语 NSIS 安装包 `English` + `SimpChinese`） | 17 项 UI/语言/阅读/写信/更新偏好持久化到 `localStorage`（`rf.*`）；更新前检测未保存写信防丢弹窗；`check_ui_hygiene.py` | `npm test`（Vitest 前端单测 42 项含 `i18n.test.tsx` / `useMailbox.test.tsx` / `UpdaterFlow.test.tsx`）、`npm run build`, `check_ui_hygiene.py`, `src-tauri` `demo_mode_...` |

---

## 3. Tauri 2 IPC 命令与事件清单

定义于 [`apps/rustyfox-desktop/src-tauri/src/lib.rs`](../apps/rustyfox-desktop/src-tauri/src/lib.rs)，前端统一通过 [`apps/rustyfox-desktop/src/api.ts`](../apps/rustyfox-desktop/src/api.ts) 调用。

### 3.1 IPC 命令（共 89 个，由 `tauri-specta` 自动生成 `apps/rustyfox-desktop/src/bindings.ts`）
- **窗口、托盘、语言、通知、Deep Link、在线更新与工具（14）**：`get_shell_status`、`set_window_theme`、`set_app_language`、`set_app_behavior_prefs`、`update_tray_unread_count`、`set_taskbar_badge_mode`、`send_test_notification`、`quit_app`、`take_pending_mailto`、`open_external_url`、`open_data_dir`、`build_reply_quote_ui`、`check_for_update`、`install_pending_update`
- **账户与自定义签名（16）**：`list_presets`、`lookup_preset`、`list_accounts`、`test_imap_connection`、`add_imap_account`、`update_imap_account`、`delete_account`、`list_account_signatures`、`set_account_signature`、`list_signatures`、`upsert_signature`、`delete_signature`、`set_default_signature`、`sanitize_signature_html_ui`、`validate_signature_image_ui`、`import_signature_html_file`
- **通讯录与联系人（6）**：`list_contacts`、`upsert_contact`、`delete_contact`、`suggest_contacts`、`import_contacts_vcf`、`export_contacts_vcf`
- **文件夹管理（6）**：`list_folders`、`create_folder`、`rename_folder`、`delete_folder`、`mark_folder_all_read`、`empty_trash_folder`
- **邮件读取、会话、远程图与附件中心（24）**：`search_messages`、`list_thread_headers`、`list_attachments_center`、`get_message_detail`、`get_thread_item_body`、`get_message_raw_source`（二进制 `tauri::ipc::Response`）、`export_message_eml`、`set_message_flags`、`move_messages_to_role`、`move_messages_to_folder`、`restore_messages_to_folders`、`delete_messages_permanently`、`pick_dialog_path`、`extract_attachment_to_downloads`、`extract_attachment_to_path`、`extract_all_attachments_to_dir`、`read_attachment_preview`、`read_attachment_binary`（二进制 `tauri::ipc::Response`）、`fetch_remote_images`、`list_trusted_remote_senders`、`trust_remote_sender`、`untrust_remote_sender`、`fetch_message_calendar_invite`、`open_calendar_invite_with_system_app`
- **标签与过滤规则（10）**：`list_labels`、`upsert_label`、`delete_label`、`get_labels_for_messages`、`set_messages_label`、`list_filters`、`upsert_filter`、`delete_filter`、`reorder_filters`、`run_filters_on_folder`
- **草稿、发信、定时发送、无回复提醒、同步与导入导出**：`save_draft`、`get_draft`、`list_drafts`、`delete_draft`、`list_draft_attachments`、`send_email_ui`、`schedule_send_email_ui`、`schedule_user_send_email_ui`、`reschedule_outbox_message_ui`、`send_scheduled_outbox_now_ui`、`cancel_scheduled_send_ui`、`cancel_all_scheduled_outbox_ui`、`flush_scheduled_outbox_ui`、`list_outbox_messages`、`retry_outbox_message`、`move_outbox_to_draft`、`discard_outbox_message`、`list_followup_reminders_ui`、`get_message_followup_ui`、`set_message_followup_ui`、`snooze_followup_reminder_ui`、`mark_followup_done_ui`、`cancel_followup_reminder_ui`、`resolve_followup_location_ui`、`check_scheduled_and_followups_now_ui`、`sync_account_ui`、`import_mbox_ui`、`import_eml_ui`、`export_mbox_ui`、`rebuild_index_ui`、`scan_email_clients`、`inspect_manual_client_profile`、`authorize_external_account_storage`、`get_client_import_state`、`clear_client_import_result`、`check_client_import_disk_space`、`start_client_import`、`cancel_client_import`
- **MCP 控制、审批、Skill 安装与审计（9）**：`get_mcp_settings`、`save_mcp_policy_ui`、`list_mcp_approvals`、`resolve_mcp_approval`、`list_mcp_audit_log`、`list_skill_targets`、`install_skill_targets`、`uninstall_skill_target`、`export_skill_to_dir`

### 3.2 后端推送事件（共 7 个）
- `mailbox-updated`：后台 `IMAP IDLE` 同步到新邮件后触发，[`useMailbox.ts`](../apps/rustyfox-desktop/src/hooks/useMailbox.ts) 防抖刷新目录与列表。
- `import-progress`：`import_mbox_ui` / `import_eml_ui` 导入期间按阶段推送进度（`ImportProgress`），[`AccountsAndArchiveTab.tsx`](../apps/rustyfox-desktop/src/components/AccountsAndArchiveTab.tsx) 实时展示。
- `client-import-progress`：`start_client_import` 导入期间按文件夹与联系人阶段推送进度（`ClientImportProgress`），[`ClientImportPanel.tsx`](../apps/rustyfox-desktop/src/components/ClientImportPanel.tsx) 实时展示。
- `tray-action`：系统托盘右键菜单触发 `sync_all` / `compose` / `quit`，[`App.tsx`](../apps/rustyfox-desktop/src/App.tsx) 响应并执行未保存草稿保护。
- `open-message`：点击托盘唤醒且存在最新后台通知邮件时直达该邮件。
- `new-mail-arrived`：后台增量同步捕获到收件箱未读新邮件时推送摘要与定位载荷，配合 Windows 原生通知提醒。
- `open-mailto`：单实例转发或系统 `mailto:` Deep Link 触发时推送解析后的 RFC 6068 载荷（`to`/`cc`/`bcc`/`subject`/`body`），直达写信标签页。
- `update-progress`：在线更新包下载与安装阶段推送进度（`stage` / `downloaded` / `total`），[`SettingsTab.tsx`](../apps/rustyfox-desktop/src/components/SettingsTab.tsx) 实时渲染下载百分比。
- `outbox-send-result` / `outbox-recovered`：撤回窗口或用户定时邮件投递完成/失败/超时暂停时推送，[`App.tsx`](../apps/rustyfox-desktop/src/App.tsx) 刷新待发送清单并提示结果（避免定时发信静默失败）。
- `followup-updated` / `followup-due`：无回复提醒创建/修改/收到回复自动取消/到期时推送，[`App.tsx`](../apps/rustyfox-desktop/src/App.tsx) 刷新待跟进清单并配合桌面通知开关提醒一次。

---

## 4. MCP 工具（24 个 `rmcp`）、资源与 SEP-2640 Skills 权限映射

定义于 [`crates/rustyfox-mcp-core/src/router/mod.rs`](../crates/rustyfox-mcp-core/src/router/mod.rs)、[`schema.rs`](../crates/rustyfox-mcp-core/src/router/schema.rs)、[`skill.rs`](../crates/rustyfox-mcp-core/src/skill.rs) 与 [`policy.rs`](../crates/rustyfox-mcp-core/src/policy.rs)。24 个工具均具备 `ToolAnnotations`、严格 `#[serde(deny_unknown_fields)]` 参数校验、带示例的 `inputSchema` 描述与 `outputSchema`（`2025-06-18`+ 返回 `structuredContent`，大于 4 KiB 时 `content` 返回精简摘要避免重复占双倍上下文；`2025-03-26` 省略 `structuredContent`）。桌面端内嵌监听 `127.0.0.1:47291`；独立 `rustyfox-mcp` 支持先启 AI 客户端后启桌面端自动升级连接、桌面端关闭后只读工具回退本机 SQLite 并在重开后恢复，发信类工具绝不回退或重试，不确定结果的写操作亦不自动重试。

| 工具 / 资源 | 所需 `mcp_policy.toml` 开关 | 默认值 | 安全守卫与行为说明 |
| :--- | :--- | :--- | :--- |
| `list_accounts`, `list_folders`, `list_sync_divergences`, `search_messages`, `get_message`, `get_thread`, `list_labels`, `list_filters`, `list_drafts`, `get_draft`, `sync_now` | `allow_read`（+ `hide_auth_messages` 默认 `true`） | `true` | 按 `allowed_accounts` 过滤账户、分页总数与 `local_coverage`；开启 `hide_auth_messages`（默认）时，最近 30 天内的验证码、登录链接、重置密码、应用授权码与临时/初始密码邮件（及引用/回复它们的草稿）在 SQL 层排除于 `search_messages`/`get_thread`/`list_drafts` 与收件箱资源之外（不泄漏隐藏计数，仅返回固定策略说明），按 ID 的一切读写与资源访问均返回固定策略拒绝并写不含正文/验证码的审计记录；`sync_now` 亦从 `newly_fetched_inbox_ids` 过滤隐藏邮件 ID；超过 30 天的历史验证码邮件照常可见；`list_sync_divergences` 仅返回文件夹汇总计数不含正文/主题。**已知边界（尽力而为，非绝对保证）**：本地启发式识别可能有遗漏；例如当登录链接被群发/追踪平台包裹为不透明跳转地址（如 `click.example.org/ls/click?upn=...`）且锚文字仅有 `Sign in` 等泛用词时，无法与普通简报中的通用登录入口可靠区分，可能不会被隐藏 |
| `resolve_sync_divergence` | `allow_delete`（`accept_server`）或 `allow_move_archive_label`（`keep_local_archive`/`merge_upload`）+ **强制桌面审批** | `false` | 按账户同步锁串行执行用户选定的差异处理（均不删除服务器邮件）；AI 严禁代替用户自动选择，即使策略设为 `true` 也始终强制弹窗确认（桌面端未运行时返回 `approval_unavailable`） |
| `extract_attachment` | `allow_read`（写本地另需 `allow_attachment_write`） | `true` / `false` | 内联 base64 上限 256 KiB（超出提示改用 `output_path` 导出）；写文件仅允许单一安全文件名落盘至 `<data_dir>/McpExports/`（`create_new` + `:Zone.Identifier`） |
| `create_draft`, `create_reply_draft`, `update_draft` | `allow_draft`（`create_reply_draft` / `update_draft` 另需 `allow_read`） | `false` | `create_reply_draft` 遵循 `Reply-To`、支持 `reply_all` 与额外 `cc`、自动排除己方地址并去重；`to`/`cc` 兼容逗号字符串或数组 |
| `set_message_flags` | `allow_mark_read_flag` | `false` | 受 `authorize_message` 保护，修改 SQLite 已读/星标并对 IMAP 账户入队 `imap_pending_ops` |
| `move_message`, `archive_message`, `manage_labels` | `allow_move_archive_label`（移入 Trash 另需 `allow_delete`） | `false` | `move_message` 校验邮件与目标文件夹属于同一已授权账户；移动同步迁移磁盘 `.eml` 并对 IMAP 账户入队写回 |
| `delete_message` | `allow_delete`（永久删另需 `allow_permanent_delete`） | `false` / `false` | 三态开关（`false` / `"ask"` / `true`）；默认移至 Trash；仅显式 `permanent=true` 且双开关放行时删除磁盘 `.eml` 与索引 |
| `send_email`, `reply_email`, `forward_email` | `allow_send`（`reply_email` / `forward_email` 另需 `allow_read`） | `false` | 三态开关（`false` / `"ask"` / `true`）；`reply_email` 遵循 `Reply-To`、支持 `reply_all`（默认 `false`）与额外 `cc`；全部收件人经域名白名单、人数上限、SHA-256 哈希绑定审批与 SQLite 滚动 1h 限流校验 |
| `rustyfox://accounts`, `rustyfox://policy`, `rustyfox://mailbox/inbox`, `rustyfox://account/{account_id}/inbox`, `rustyfox://message/{id}` | `allow_read` | `true` | 资源与订阅（`resources/subscribe`）均按 `allowed_accounts` 过滤且事件分发前二次校验策略（Fail-closed）；单封邮件与收件箱资源均带不可信边界标记 |
| SEP-2640 `skills/list`, `skills/get`, `skill://rustyfox/SKILL.md` | 无需邮件数据权限（静态文档） | 开启 | 基于 `rmcp 3.16.0` 原生实现 `io.modelcontextprotocol/skills`；不含用户邮件数据；同时提供 `<=2,000` 字 `initialize.instructions` 覆盖不支持 Skill 的客户端 |

> 注：MCP 协议故意不提供任何修改 `mcp_policy.toml`、批准审批请求、删除账户、触发软件更新，或**从其他邮件客户端导入（Thunderbird / Betterbird / SeaMonkey 等）**的工具：从其他客户端导入会批量读取本机其他程序的私人邮件、通讯录与配置文件，必须由用户在桌面界面主动发起并逐项确认，不向 MCP 暴露。未纳入本次范围的批量移动/归档与令牌轮换亦暂不开放给 MCP。**桌面本地展示与隐私偏好（如“始终拦截追踪像素”开关与“任务栏未读角标”模式）亦故意不提供 MCP 工具**：它们仅控制桌面阅读窗格的图像渲染边界与 Windows 任务栏外壳视觉角标，若允许 AI 关闭追踪像素拦截会直接削弱用户隐私防护，而任务栏角标与邮件数据或 AI 代理工作流无关。**第一版亦故意不通过 MCP 暴露“创建/修改定时发送”与“无回复提醒管理”工具**：允许 AI 延迟排期发送会绕过桌面端即时审批时效与滚动 1 小时发信速率上限（`max_sends_per_hour`）约束；定时发信与无回复提醒属于桌面端工作流能力，需由用户在桌面界面确认设置（独立模式 MCP 与 CLI 均只操作自身新建的即时发信记录，绝不触发、取消或修改用户的 `user_scheduled` 定时邮件与 `followup_reminders` 记录）。**会议邀请能力在 MCP 侧仅于 `get_message` 暴露只读的 `calendar_event` 字段（归入不可信外部内容，严格在账户授权与 30 天验证码隐藏校验之后从本地 `.eml` 解析，绝不联网），故意不新增任何接受/谢绝回复或写入系统日历的工具**。另：当前 MCP 的 `create_draft`、`create_reply_draft`、`send_email`、`reply_email`、`forward_email` 严格按调用方传入的正文落库或发送，不会自动追加桌面富文本签名（以保持审批哈希透明、避免隐式改写正文）；如需附带企业 HTML 签名，建议通过 `create_draft` / `create_reply_draft` 保存草稿后在桌面写信窗口选择签名并发送。

---

## 5. CLI 子命令映射（`rustyfox-cli`）与 Agent 技能

入口位于 [`crates/rustyfox-cli/src/main.rs`](../crates/rustyfox-cli/src/main.rs)（支持全局 `--json` 稳定单行信封 `schema_version=1`、`RUSTYFOX_DATA_DIR` 与 `SMTP_HOST`/`SMTP_PORT` 等测试环境变量），配套 Agent 技能文档见 [`skills/rustyfox/SKILL.md`](../skills/rustyfox/SKILL.md)：

| 子命令 | 用途 | 底层调用 |
| :--- | :--- | :--- |
| `add-account` | 新增或更新 IMAP+SMTP 账户（未填主机时匹配预设） | `rustyfox-core::presets`, `StorageStore::upsert_account` |
| `list-accounts` | 列出全部已配置账户（IMAP 与 LocalArchive） | `StorageStore::list_accounts` |
| `list-folders` | 列出指定账户的文件夹与未读计数（只读） | `StorageStore::list_folders` |
| `search` | 执行桌面同款 CJK 双路 + DSL 检索 | `StorageStore::search_messages` |
| `get-message` | 读取单封邮件并包裹不可信外部内容边界（只读） | `StorageStore::get_message_detail`, `rustyfox_core::html::sanitize_email_html` |
| `import-mbox` | 流式导入 Thunderbird `mbox` 或含 `.sbd` 的目录树 | `rustyfox-storage::import_mbox_path` |
| `import-eml` | 导入标准 `.eml` 目录树到 `Mail/` 与索引 | `rustyfox-storage::import_eml_dir` |
| `export-mbox` | 无损导出指定文件夹为标准 `mboxrd` 文件 | `rustyfox-storage::export_mbox_folder` |
| `rebuild-index` | 清空索引并从 `Mail/` `.eml` 目录树全量重建 | `rustyfox-storage::rebuild_index` |
| `send` | 通过 SMTP 发信并将已发送邮件落盘 `.eml` 入库 | `rustyfox-proto::smtp::send_email` |
| `sync` | 触发指定 IMAP 账户两阶段增量 UID 同步 | `rustyfox-proto::sync::sync_account_imap` |

---

## 6. 数据库 Schema、工具脚本与回归门禁

- **SQLite 迁移脚本（`crates/rustyfox-storage/migrations/`）**：
  - [`0001_init.sql`](../crates/rustyfox-storage/migrations/0001_init.sql)：`accounts`, `folders`, `messages`（含部分唯一索引与双路搜索字段）, `message_bodies`, `attachments`, `labels`, `message_labels`, `drafts`, `mcp_audit_log`, `messages_fts`（FTS5 trigram）
  - [`0002_filters_and_labels.sql`](../crates/rustyfox-storage/migrations/0002_filters_and_labels.sql)：`filters`
  - [`0003_phase2_sync_and_prefs.sql`](../crates/rustyfox-storage/migrations/0003_phase2_sync_and_prefs.sql)：`imap_pending_ops`, `trusted_remote_senders`, `account_signatures`
  - [`0004_signatures_contacts_draft_atts.sql`](../crates/rustyfox-storage/migrations/0004_signatures_contacts_draft_atts.sql)：`signatures`, `contacts`, `draft_attachments`
  - [`0005_threading_and_search_indexes.sql`](../crates/rustyfox-storage/migrations/0005_threading_and_search_indexes.sql)：`messages.norm_subject`、线程双索引（`idx_messages_acct_in_reply_to`、`idx_messages_acct_norm_subject`）及 `messages_fts.rowid` 对齐
  - [`0020_signature_separator.sql`](../crates/rustyfox-storage/migrations/0020_signature_separator.sql)：`signatures.include_separator` 每签名分隔线开关（既有签名默认保留 `1`，新建/导入 HTML 签名默认 `0`）
  - [`0021_scheduled_send_and_followup.sql`](../crates/rustyfox-storage/migrations/0021_scheduled_send_and_followup.sql)：`outbox_messages` 增加 `schedule_kind`（`undo` / `user_scheduled`）、`interrupted_reason`、`followup_delay_secs`、`followup_remind_at`；`messages` 增加 `is_auto_reply`；新建 `followup_reminders` 表（按 `(account_id, rfc_message_id_norm)` 唯一索引）
  - [`0022_auth_message_privacy.sql`](../crates/rustyfox-storage/migrations/0022_auth_message_privacy.sql)：`messages` 增加三态列 `is_auth_message`（`-1` 未判定、`0` 非认证、`1` 含验证码/登录或重置密码链接），迁移仅回填最近 30 天并在正文本地补拉/导入/`rebuild-index` 时重算
  - [`0023_calendar_events.sql`](../crates/rustyfox-storage/migrations/0023_calendar_events.sql)：新建 `message_calendar_events` 轻量索引表（按 `(account_id, ics_uid, recurrence_id)` 建索引），仅在入库与打开邮件时写入，不对存量邮件做全库扫描
- **工程脚本与测试门禁**：
  - 构建/校验脚本与 CI：[`cargo-arm64.ps1`](../scripts/cargo-arm64.ps1)、[`check-all.ps1`](../scripts/check-all.ps1)、[`release-arm64.ps1`](../scripts/release-arm64.ps1)、[`verify_pe_arm64.py`](../scripts/verify_pe_arm64.py)、[`check_ui_hygiene.py`](../scripts/check_ui_hygiene.py)、[`generate_updater_manifest.py`](../scripts/generate_updater_manifest.py)、[`bootstrap-env.ps1`](../scripts/bootstrap-env.ps1)、[`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
  - 单元门禁（`specs/oracles/`）：`mime-headers`、`search-query`
  - 整应用行为门禁（`specs/app-gates/`）：`mail-send`（CLI 发信 + SMTP/SQLite 验证）、`mcp-policy`（MCP 策略鉴权 + 限流验证）
  - Workspace 与宿主单测：Workspace 99 项（含安全单测、8 组 `proptest`、`rmcp` 注解/结构化输出与 SSE 订阅测试、`cli_json` 回归测试、IMAP IDLE 断连重连/流超时/增量同步/SMTP 回环与线程边界校验）+ `src-tauri` 11 项 + 前端 Vitest 42 项（共 152 项）
