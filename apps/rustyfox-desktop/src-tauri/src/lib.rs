#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use base64::Engine;
use chrono::Utc;
use rustyfox_core::{
    eml::{ParseEmlParams, extract_attachment_bytes, extract_reply_to, parse_eml_bytes},
    filters::{FilterAction, FilterCondition, FilterField, FilterMatchMode, FilterOp, FilterRule},
    html::{build_reply_quote, resolve_cid_images, sanitize_email_html},
    mime::{decode_bytes_with_charset, encode_mutf7_folder, sanitize_windows_filename},
    model::{
        Account, AccountKind, AttachmentCenterPage, AttachmentMeta, Contact, ContactSuggestion,
        Draft, DraftAttachmentMeta, Folder, FolderRole, Label, LabelWithCounts, MessageDetail,
        MessageHeader, MessageSortBy, Signature, ThreadSummary, TlsMode,
    },
    presets::{ProviderPreset, PROVIDER_PRESETS, lookup_preset_by_email},
    vcard::{export_vcard, parse_vcard},
};
use rustyfox_mcp_core::{
    McpContext, McpPolicy,
    http::{spawn_embedded_http_server, validate_bearer_token},
    policy::{default_policy_path, load_or_default_policy, save_policy},
};
use rustyfox_proto::{
    idle::run_account_idle_loop,
    imap::{
        imap_append_message, imap_create_folder, imap_delete_folder, imap_delete_permanently,
        imap_move_messages, imap_rename_folder, imap_set_flags, probe_imap_tls,
    },
    remote_img::fetch_remote_images_data_uris,
    smtp::{OutgoingAttachment, OutgoingEmail, build_mime_message, send_email},
    sync::{SyncSummary, sync_account_imap},
};
use rustyfox_storage::{
    AuditLogEntry, EmlStore, FilterRunReport, ImportOptions, ImportStats, McpAuditRecord,
    PooledStorage, SecretStore, StoragePool, StorageStore, WindowsCredentialStore,
    export_mbox_folder, import_eml_dir_with_progress, import_mbox_path_with_progress,
    rebuild_index,
};
use serde::{Deserialize, Serialize};
use tauri::{
    Emitter, Manager, State,
    menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::StateFlags;
use uuid::Uuid;

const TRAY_ID: &str = "rustyfox-tray";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
struct MailtoPayload {
    to: String,
    cc: String,
    bcc: String,
    subject: String,
    body: String,
}

struct AppState {
    data_dir: PathBuf,
    policy_path: PathBuf,
    db_pool: StoragePool,
    demo_mode: bool,
    mica_applied: bool,
    mica_status: String,
    decorum_status: String,
    mcp_bearer_token: String,
    mcp_token_warning: Option<String>,
    mcp_endpoint: Mutex<String>,
    mcp_running: Mutex<bool>,
    idle_handles: Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
    close_to_tray: AtomicBool,
    desktop_notifications: AtomicBool,
    last_notified_message: Mutex<Option<NewMailTarget>>,
    pending_mailto: Mutex<Option<MailtoPayload>>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
struct NewMailTarget {
    account_id: String,
    folder_id: String,
    message_id: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
struct NewMailArrivedEvent {
    count: usize,
    account_id: String,
    folder_id: String,
    message_id: String,
    title: String,
    body: String,
}

impl AppState {
    fn open_store(&self) -> Result<PooledStorage, String> {
        self.db_pool.get().map_err(|e| e.to_string())
    }

    fn eml_store(&self) -> Result<EmlStore, String> {
        EmlStore::new(&self.data_dir).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Serialize, specta::Type)]
struct ShellStatus {
    app_name: &'static str,
    arch: &'static str,
    demo_mode: bool,
    data_dir: String,
    mica_applied: bool,
    mica_status: String,
    decorum_status: String,
    mcp_endpoint: String,
    mcp_running: bool,
    mcp_mode: String,
    policy_path: String,
}

#[derive(Debug, Serialize, specta::Type)]
struct ThreadItem {
    header: MessageHeader,
    text_body: String,
    sanitized_html: Option<String>,
    attachments: Vec<AttachmentMeta>,
}

#[derive(Debug, Serialize, specta::Type)]
struct RenderedMessage {
    header: MessageHeader,
    text_body: String,
    sanitized_html: Option<String>,
    attachments: Vec<AttachmentMeta>,
    labels: Vec<Label>,
    thread: Vec<ThreadItem>,
    reply_to: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
struct MessageListPage {
    items: Vec<MessageHeader>,
    threads: Vec<ThreadSummary>,
    total: usize,
    offset: usize,
    has_more: bool,
}

#[derive(Debug, Serialize, specta::Type)]
struct AttachmentPreviewPayload {
    filename: String,
    content_type: String,
    size_bytes: u64,
    /// "image" | "pdf" | "text" | "unsupported"
    kind: &'static str,
    data_uri: Option<String>,
    text_content: Option<String>,
    message: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct RestoreFolderItem {
    message_id: String,
    folder_id: String,
}

#[derive(Debug, Deserialize, specta::Type)]
struct AddImapAccountInput {
    email: String,
    display_name: String,
    password: String,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_tls: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_tls: Option<String>,
    send_imap_id: Option<bool>,
    auto_append_sent: Option<bool>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct TestImapConnectionInput {
    account_id: Option<String>,
    email: String,
    password: Option<String>,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_tls: Option<String>,
    send_imap_id: Option<bool>,
}

#[derive(Debug, Serialize, specta::Type)]
struct ImapConnectionTestResult {
    ok: bool,
    idle_supported: bool,
    id_handshake_sent: bool,
    folder_count: usize,
    capabilities: Vec<String>,
    sample_folders: Vec<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct UpdateImapAccountInput {
    id: String,
    display_name: String,
    password: Option<String>,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_tls: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_tls: Option<String>,
    send_imap_id: Option<bool>,
    auto_append_sent: Option<bool>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct DraftAttachmentInput {
    id: Option<String>,
    filename: String,
    content_type: Option<String>,
    base64: Option<String>,
    source_message_id: Option<String>,
    source_part_index: Option<usize>,
    draft_attachment_id: Option<String>,
    content_id: Option<String>,
    is_inline: Option<bool>,
}

#[derive(Debug, Serialize, specta::Type)]
struct DraftAttachmentView {
    id: String,
    draft_id: String,
    filename: String,
    content_type: String,
    size_bytes: u64,
    content_id: Option<String>,
    is_inline: bool,
    data_uri: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct DraftInput {
    id: Option<String>,
    account_id: String,
    to_addrs: String,
    cc_addrs: Option<String>,
    bcc_addrs: Option<String>,
    subject: String,
    html_body: Option<String>,
    text_body: String,
    in_reply_to: Option<String>,
    attachments: Option<Vec<DraftAttachmentInput>>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct SendAttachmentInput {
    filename: String,
    content_type: Option<String>,
    base64: Option<String>,
    source_message_id: Option<String>,
    source_part_index: Option<usize>,
    draft_attachment_id: Option<String>,
    content_id: Option<String>,
    is_inline: Option<bool>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct SignatureInput {
    id: Option<String>,
    name: String,
    account_id: Option<String>,
    html_body: String,
    text_body: String,
    is_default_new: Option<bool>,
    is_default_reply: Option<bool>,
}

#[derive(Debug, Deserialize, specta::Type)]
struct ContactInput {
    id: Option<String>,
    display_name: String,
    email: String,
    group_name: Option<String>,
    notes: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
struct VcardImportResult {
    imported: usize,
    updated: usize,
}

#[derive(Debug, Deserialize, specta::Type)]
struct SendEmailInput {
    account_id: String,
    to: Vec<String>,
    cc: Option<Vec<String>>,
    bcc: Option<Vec<String>>,
    subject: String,
    text_body: String,
    html_body: Option<String>,
    in_reply_to: Option<String>,
    references: Option<Vec<String>>,
    attachments: Option<Vec<SendAttachmentInput>>,
    draft_id: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
struct SendEmailOutput {
    message_id: String,
    eml_rel_path: String,
    mode: &'static str,
    warning: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
struct McpSettingsSnapshot {
    policy: McpPolicy,
    bearer_token: String,
    token_warning: Option<String>,
    endpoint: String,
    running: bool,
    mode_badge: String,
    policy_path: String,
    stdio_config_json: String,
}

#[derive(Debug, Deserialize, specta::Type)]
struct FilterRuleInput {
    id: Option<String>,
    name: String,
    enabled: bool,
    priority: Option<i32>,
    match_mode: FilterMatchMode,
    account_id: Option<String>,
    conditions: Vec<FilterCondition>,
    actions: Vec<FilterAction>,
    stop_processing: bool,
}

const DEMO_MARKER_FILE: &str = ".rustyfox-demo";

fn resolve_data_dir(
    demo_mode: bool,
    custom_data_dir: Option<&str>,
    local_appdata: Option<&str>,
) -> PathBuf {
    // Demo mode MUST ignore RUSTYFOX_DATA_DIR so a stray env var never points seed_demo_data at real mail.
    if demo_mode {
        return std::env::temp_dir().join("rustyfox-demo-data");
    }
    if let Some(custom) = custom_data_dir
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Some(local) = local_appdata
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("RustyFox");
    }
    PathBuf::from(".rustyfox-data")
}

fn default_data_dir(demo_mode: bool) -> PathBuf {
    let custom = std::env::var("RUSTYFOX_DATA_DIR").ok();
    let local = std::env::var("LOCALAPPDATA").ok();
    resolve_data_dir(demo_mode, custom.as_deref(), local.as_deref())
}

fn prepare_demo_dir(data_dir: &Path) -> Result<(), String> {
    if data_dir.exists() {
        let marker = data_dir.join(DEMO_MARKER_FILE);
        if !marker.is_file() {
            return Err(format!(
                "Refusing to delete non-demo directory missing {DEMO_MARKER_FILE}: {}",
                data_dir.display()
            ));
        }
        std::fs::remove_dir_all(data_dir).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    std::fs::write(data_dir.join(DEMO_MARKER_FILE), b"rustyfox-demo\n").map_err(|e| e.to_string())?;
    Ok(())
}

fn resolve_bearer_token_with<FGet, FSet>(
    env_token: Option<&str>,
    get_cred: FGet,
    set_cred: FSet,
) -> (String, Option<String>)
where
    FGet: FnOnce() -> Result<String, String>,
    FSet: FnOnce(&str) -> Result<(), String>,
{
    let mut warnings = Vec::new();
    if let Some(raw) = env_token
        && !raw.trim().is_empty()
    {
        match validate_bearer_token(raw) {
            Ok(()) => return (raw.to_string(), None),
            Err(err) => {
                eprintln!("[rustyfox-mcp] ignoring invalid RUSTYFOX_MCP_TOKEN: {err}");
                warnings.push(
                    "环境变量 RUSTYFOX_MCP_TOKEN 不符合安全要求（需不少于 32 字节且不含空白/控制字符），已忽略并改用自动管理的令牌"
                        .to_string(),
                );
            }
        }
    }
    if let Ok(existing) = get_cred()
        && validate_bearer_token(&existing).is_ok()
    {
        let warning = (!warnings.is_empty()).then(|| warnings.join("；"));
        return (existing, warning);
    }
    let generated = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    if let Err(err) = set_cred(&generated) {
        eprintln!(
            "[rustyfox-mcp] failed to persist mcp:bearer_token to Windows Credential Manager: {err}"
        );
        warnings.push(format!(
            "无法将 MCP Bearer Token 写入 Windows 凭据管理器（{err}），当前会话将使用临时令牌，stdio 代理无法自动读取"
        ));
    }
    let warning = (!warnings.is_empty()).then(|| warnings.join("；"));
    (generated, warning)
}

fn load_or_create_bearer_token() -> (String, Option<String>) {
    let env_tok = std::env::var("RUSTYFOX_MCP_TOKEN").ok();
    resolve_bearer_token_with(
        env_tok.as_deref(),
        || {
            WindowsCredentialStore
                .get("mcp:bearer_token")
                .map_err(|e| e.to_string())
        },
        |tok| {
            WindowsCredentialStore
                .set("mcp:bearer_token", tok)
                .map_err(|e| e.to_string())
        },
    )
}

#[tauri::command]
fn get_shell_status(state: State<'_, AppState>) -> ShellStatus {
    let policy = load_or_default_policy(&state.policy_path).unwrap_or_default();
    let endpoint = state
        .mcp_endpoint
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| policy.server.http_bind.clone());
    let running = state.mcp_running.lock().map(|g| *g).unwrap_or(false);
    ShellStatus {
        app_name: "RustyFox",
        arch: std::env::consts::ARCH,
        demo_mode: state.demo_mode,
        data_dir: state.data_dir.to_string_lossy().to_string(),
        mica_applied: state.mica_applied,
        mica_status: state.mica_status.clone(),
        decorum_status: state.decorum_status.clone(),
        mcp_endpoint: endpoint,
        mcp_running: running,
        mcp_mode: if !policy.server.http_enabled {
            "OFF".to_string()
        } else {
            policy.mode_badge().to_string()
        },
        policy_path: state.policy_path.to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, is_dark: bool) -> Result<(), String> {
    let theme = if is_dark {
        tauri::Theme::Dark
    } else {
        tauri::Theme::Light
    };
    let _ = window.set_theme(Some(theme));
    #[cfg(target_os = "windows")]
    {
        let _ = window_vibrancy::apply_mica(&window, Some(is_dark));
    }
    Ok(())
}

#[tauri::command]
fn list_presets() -> Vec<ProviderPreset> {
    PROVIDER_PRESETS.to_vec()
}

#[tauri::command]
fn lookup_preset(email: String) -> Option<ProviderPreset> {
    lookup_preset_by_email(&email).cloned()
}

#[tauri::command]
fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    let store = state.open_store()?;
    store.list_accounts().map_err(|e| e.to_string())
}

fn format_tray_tooltip(unread_total: u32) -> String {
    if unread_total > 0 {
        format!("RustyFox · {unread_total} 封未读")
    } else {
        "RustyFox · 全部已读".to_string()
    }
}

fn update_tray_tooltip(app: &tauri::AppHandle, unread_total: u32) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(format_tray_tooltip(unread_total)));
    }
}

fn compute_total_unread(pool: &StoragePool) -> u32 {
    let Ok(store) = pool.get() else {
        return 0;
    };
    let Ok(accounts) = store.list_accounts() else {
        return 0;
    };
    let mut total = 0u32;
    for acct in accounts {
        if let Ok(folders) = store.list_folders(&acct.id) {
            for f in folders {
                if !matches!(f.role, FolderRole::Trash | FolderRole::Junk | FolderRole::Drafts) {
                    total = total.saturating_add(f.unread_count);
                }
            }
        }
    }
    total
}

fn reveal_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn format_new_mail_notification(items: &[MessageHeader]) -> Option<(String, String)> {
    if items.is_empty() {
        return None;
    }
    if items.len() == 1 {
        let m = &items[0];
        let sender = m
            .from_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(m.from_addr.as_str());
        let subj = if m.subject.trim().is_empty() {
            "(无主题)"
        } else {
            m.subject.trim()
        };
        let snippet = m.snippet.trim();
        let body = if snippet.is_empty() {
            subj.to_string()
        } else {
            format!("{subj}\n{snippet}")
        };
        return Some((sender.to_string(), body));
    }
    let title = format!("RustyFox · 收到 {} 封新邮件", items.len());
    let preview: Vec<String> = items
        .iter()
        .take(2)
        .map(|m| {
            let sender = m
                .from_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(m.from_addr.as_str());
            let subj = if m.subject.trim().is_empty() {
                "(无主题)"
            } else {
                m.subject.trim()
            };
            format!("{sender}: {subj}")
        })
        .collect();
    Some((title, preview.join("\n")))
}

fn notify_new_inbox_messages(app: &tauri::AppHandle, _data_dir: &Path, new_ids: &[String]) {
    if new_ids.is_empty() {
        return;
    }
    let st = app.state::<AppState>();
    let enabled = st.desktop_notifications.load(Ordering::Relaxed);
    let Ok(store) = st.db_pool.get() else {
        return;
    };
    let mut unread_headers = Vec::new();
    for id in new_ids {
        if let Ok(Some(detail)) = store.get_message_detail(id)
            && !detail.header.is_read
        {
            unread_headers.push(detail.header);
        }
    }
    unread_headers.sort_by_key(|h| std::cmp::Reverse(h.date_ts));
    let Some((title, body)) = format_new_mail_notification(&unread_headers) else {
        return;
    };
    let latest = &unread_headers[0];
    let target = NewMailTarget {
        account_id: latest.account_id.clone(),
        folder_id: latest.folder_id.clone(),
        message_id: latest.id.clone(),
    };
    if let Ok(mut guard) = st.last_notified_message.lock() {
        *guard = Some(target.clone());
    }
    let _ = app.emit(
        "new-mail-arrived",
        NewMailArrivedEvent {
            count: unread_headers.len(),
            account_id: target.account_id,
            folder_id: target.folder_id,
            message_id: target.message_id,
            title: title.clone(),
            body: body.clone(),
        },
    );
    if enabled {
        let _ = app.notification().builder().title(&title).body(&body).show();
    }
}

#[tauri::command]
fn set_app_behavior_prefs(
    state: State<'_, AppState>,
    close_to_tray: bool,
    desktop_notifications: bool,
) -> Result<(), String> {
    state.close_to_tray.store(close_to_tray, Ordering::Relaxed);
    state
        .desktop_notifications
        .store(desktop_notifications, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
fn update_tray_unread_count(app: tauri::AppHandle, unread_total: u32) -> Result<(), String> {
    update_tray_tooltip(&app, unread_total);
    Ok(())
}

#[tauri::command]
fn send_test_notification(app: tauri::AppHandle) -> Result<(), String> {
    app.notification()
        .builder()
        .title("RustyFox 桌面通知已就绪")
        .body("当 IMAP IDLE 后台收到新邮件时，将在此处第一时间提醒您。")
        .show()
        .map_err(|e| format!("发送系统通知失败: {e}"))
}

#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

fn spawn_idle_for_account(
    app_handle: tauri::AppHandle,
    data_dir: PathBuf,
    idle_handles: &Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
    account: Account,
) {
    if account.kind != AccountKind::Imap {
        return;
    }
    let Ok(password) = WindowsCredentialStore.get(&format!("account:{}", account.id)) else {
        return;
    };
    if password.trim().is_empty() {
        return;
    }

    let (tx, rx) = tokio::sync::watch::channel(false);
    if let Ok(mut guard) = idle_handles.lock()
        && let Some(prev) = guard.insert(account.id.clone(), tx)
    {
        let _ = prev.send(true);
    }

    let app_for_cb = app_handle.clone();
    let dir_for_cb = data_dir.clone();
    tauri::async_runtime::spawn(async move {
        run_account_idle_loop(account, password, rx, move |aid| {
            let app2 = app_for_cb.clone();
            let dir2 = dir_for_cb.clone();
            tauri::async_runtime::spawn(async move {
                let dir_bg = dir2.clone();
                let pool_bg = app2.state::<AppState>().db_pool.clone();
                let sync_res = tokio::task::spawn_blocking(move || {
                    let store = pool_bg.get().ok()?;
                    let eml_store = EmlStore::new(&dir_bg).ok()?;
                    let acct = store.get_account(&aid).ok()??;
                    let pw = WindowsCredentialStore.get(&format!("account:{}", acct.id)).ok()?;
                    let rt = tokio::runtime::Handle::current();
                    rt.block_on(sync_account_imap(&store, &eml_store, &acct, &pw, 100)).ok()
                })
                .await
                .ok()
                .flatten();
                if let Some(summary) = sync_res {
                    let _ = app2.emit("mailbox-updated", ());
                    let unread = compute_total_unread(&app2.state::<AppState>().db_pool);
                    update_tray_tooltip(&app2, unread);
                    if !summary.newly_fetched_inbox_ids.is_empty() {
                        notify_new_inbox_messages(&app2, &dir2, &summary.newly_fetched_inbox_ids);
                    }
                }
            });
        })
        .await;
    });
}

fn parse_tls_mode_opt(raw: Option<&str>, fallback: TlsMode) -> Result<TlsMode, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(fallback),
        Some(v) if v.eq_ignore_ascii_case("start_tls") || v.eq_ignore_ascii_case("starttls") => {
            Ok(TlsMode::StartTls)
        }
        Some(v) if v.eq_ignore_ascii_case("implicit_tls") || v.eq_ignore_ascii_case("ssl") => {
            Ok(TlsMode::ImplicitTls)
        }
        Some(other) => Err(format!("不支持的 TLS 模式: {other}")),
    }
}

fn validate_folder_leaf_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("文件夹名称不能为空".into());
    }
    if trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        return Err("文件夹名称不能包含 ..".into());
    }
    if trimmed.contains(['/', '\\', '*', '%']) || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("文件夹名称不能包含路径分隔符、通配符或控制字符".into());
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
async fn test_imap_connection(
    state: State<'_, AppState>,
    input: TestImapConnectionInput,
) -> Result<ImapConnectionTestResult, String> {
    let email = input.email.trim().to_string();
    if !email.contains('@') {
        return Err("请输入有效的邮箱地址".into());
    }
    let preset = lookup_preset_by_email(&email);
    let imap_host = input
        .imap_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.imap_host.to_string()))
        .ok_or_else(|| "请填写 IMAP 服务器地址".to_string())?;
    let imap_port = input
        .imap_port
        .or_else(|| preset.map(|p| p.imap_port))
        .unwrap_or(993);
    let imap_tls = parse_tls_mode_opt(
        input.imap_tls.as_deref(),
        preset.map(|p| p.imap_tls).unwrap_or(TlsMode::ImplicitTls),
    )?;
    let send_imap_id = input
        .send_imap_id
        .or_else(|| preset.map(|p| p.send_imap_id))
        .unwrap_or(false);

    if state.demo_mode {
        return Ok(ImapConnectionTestResult {
            ok: true,
            idle_supported: true,
            id_handshake_sent: send_imap_id,
            folder_count: 5,
            capabilities: vec!["IMAP4rev1".into(), "IDLE".into(), "ID".into(), "MOVE".into()],
            sample_folders: vec![
                "收件箱".into(),
                "已发送".into(),
                "草稿箱".into(),
                "归档".into(),
                "已删除".into(),
            ],
        });
    }

    let password = match input.password.filter(|p| !p.trim().is_empty()) {
        Some(p) => p,
        None => {
            if let Some(ref aid) = input.account_id {
                WindowsCredentialStore
                    .get(&format!("account:{aid}"))
                    .map_err(|_| "请填写客户端授权码 / 应用密码".to_string())?
            } else {
                return Err("请填写客户端授权码 / 应用密码".into());
            }
        }
    };

    let temp_acct = Account {
        id: input
            .account_id
            .unwrap_or_else(|| format!("probe_{}", Uuid::new_v4().simple())),
        kind: AccountKind::Imap,
        email: email.clone(),
        display_name: email.clone(),
        imap_host,
        imap_port,
        imap_tls,
        smtp_host: String::new(),
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        username: email,
        send_imap_id,
        auto_append_sent: true,
    };

    let report = probe_imap_tls(&temp_acct, &password)
        .await
        .map_err(|e| format!("IMAP 连接测试失败: {e}"))?;
    let sample_folders = report
        .folders
        .iter()
        .take(8)
        .map(|f| f.display_name.clone())
        .collect();
    Ok(ImapConnectionTestResult {
        ok: true,
        idle_supported: report.idle_supported,
        id_handshake_sent: report.id_handshake_sent,
        folder_count: report.folders.len(),
        capabilities: report.capabilities,
        sample_folders,
    })
}

#[tauri::command]
fn add_imap_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: AddImapAccountInput,
) -> Result<Account, String> {
    let email = input.email.trim().to_string();
    if !email.contains('@') {
        return Err("请输入有效的邮箱地址".into());
    }
    let preset = lookup_preset_by_email(&email);
    let imap_host = input
        .imap_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.imap_host.to_string()))
        .ok_or_else(|| "请填写 IMAP 服务器地址".to_string())?;
    let smtp_host = input
        .smtp_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.smtp_host.to_string()))
        .ok_or_else(|| "请填写 SMTP 服务器地址".to_string())?;
    let imap_port = input
        .imap_port
        .or_else(|| preset.map(|p| p.imap_port))
        .unwrap_or(993);
    let smtp_port = input
        .smtp_port
        .or_else(|| preset.map(|p| p.smtp_port))
        .unwrap_or(465);
    let imap_tls = parse_tls_mode_opt(
        input.imap_tls.as_deref(),
        preset.map(|p| p.imap_tls).unwrap_or(TlsMode::ImplicitTls),
    )?;
    let smtp_tls = parse_tls_mode_opt(
        input.smtp_tls.as_deref(),
        preset.map(|p| p.smtp_tls).unwrap_or(TlsMode::ImplicitTls),
    )?;

    let account = Account {
        id: format!("acc_{}", Uuid::new_v4().simple()),
        kind: AccountKind::Imap,
        email: email.clone(),
        display_name: if input.display_name.trim().is_empty() {
            email.clone()
        } else {
            input.display_name.trim().to_string()
        },
        imap_host,
        imap_port,
        imap_tls,
        smtp_host,
        smtp_port,
        smtp_tls,
        username: email,
        send_imap_id: input
            .send_imap_id
            .or_else(|| preset.map(|p| p.send_imap_id))
            .unwrap_or(false),
        auto_append_sent: input
            .auto_append_sent
            .or_else(|| preset.map(|p| p.auto_append_sent))
            .unwrap_or(true),
    };

    let store = state.open_store()?;
    store.upsert_account(&account).map_err(|e| e.to_string())?;
    for (imap_name, display_name, role) in [
        ("INBOX", "收件箱", FolderRole::Inbox),
        ("Sent", "已发送", FolderRole::Sent),
        ("Drafts", "草稿箱", FolderRole::Drafts),
        ("Archive", "归档", FolderRole::Archive),
        ("Trash", "已删除", FolderRole::Trash),
    ] {
        let mut fld = store
            .get_or_create_folder(&account.id, imap_name, role)
            .map_err(|e| e.to_string())?;
        fld.display_name = display_name.to_string();
        store.upsert_folder(&fld).map_err(|e| e.to_string())?;
    }

    if !input.password.is_empty() {
        WindowsCredentialStore
            .set(&format!("account:{}", account.id), &input.password)
            .map_err(|e| format!("无法保存授权码到 Windows 凭据管理器: {e}"))?;
        if !state.demo_mode {
            spawn_idle_for_account(
                app,
                state.data_dir.clone(),
                &state.idle_handles,
                account.clone(),
            );
        }
    }

    Ok(account)
}

#[tauri::command]
fn update_imap_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: UpdateImapAccountInput,
) -> Result<Account, String> {
    let store = state.open_store()?;
    let mut acct = store
        .get_account(&input.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("账户不存在: {}", input.id))?;

    let display = input.display_name.trim();
    if !display.is_empty() {
        acct.display_name = display.to_string();
    }

    if acct.kind == AccountKind::Imap {
        if let Some(ref host) = input.imap_host
            && !host.trim().is_empty()
        {
            acct.imap_host = host.trim().to_string();
        }
        if let Some(port) = input.imap_port {
            acct.imap_port = port;
        }
        acct.imap_tls = parse_tls_mode_opt(input.imap_tls.as_deref(), acct.imap_tls)?;

        if let Some(ref host) = input.smtp_host
            && !host.trim().is_empty()
        {
            acct.smtp_host = host.trim().to_string();
        }
        if let Some(port) = input.smtp_port {
            acct.smtp_port = port;
        }
        acct.smtp_tls = parse_tls_mode_opt(input.smtp_tls.as_deref(), acct.smtp_tls)?;

        if let Some(v) = input.send_imap_id {
            acct.send_imap_id = v;
        }
        if let Some(v) = input.auto_append_sent {
            acct.auto_append_sent = v;
        }
    }

    if let Some(ref pw) = input.password
        && !pw.trim().is_empty()
    {
        WindowsCredentialStore
            .set(&format!("account:{}", acct.id), pw.trim())
            .map_err(|e| format!("无法保存授权码到 Windows 凭据管理器: {e}"))?;
    }

    store.upsert_account(&acct).map_err(|e| e.to_string())?;
    if !state.demo_mode && acct.kind == AccountKind::Imap {
        spawn_idle_for_account(
            app,
            state.data_dir.clone(),
            &state.idle_handles,
            acct.clone(),
        );
    }
    Ok(acct)
}

#[tauri::command]
fn delete_account(
    state: State<'_, AppState>,
    account_id: String,
    delete_local_emls: Option<bool>,
) -> Result<bool, String> {
    if let Ok(mut guard) = state.idle_handles.lock()
        && let Some(tx) = guard.remove(&account_id)
    {
        let _ = tx.send(true);
    }
    let _ = WindowsCredentialStore.delete(&format!("account:{account_id}"));
    let store = state.open_store()?;
    store
        .delete_account(&account_id, delete_local_emls.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_folders(state: State<'_, AppState>, account_id: String) -> Result<Vec<Folder>, String> {
    let store = state.open_store()?;
    store.list_folders(&account_id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_folder(
    state: State<'_, AppState>,
    account_id: String,
    name: String,
    parent_folder_id: Option<String>,
) -> Result<Folder, String> {
    let leaf = validate_folder_leaf_name(&name)?;
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let aid = account_id.clone();
    let parent_id = parent_folder_id.clone();

    let (acct, display_name, imap_name) =
        tokio::task::spawn_blocking(move || -> Result<(Account, String, String), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let acct = store
                .get_account(&aid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {aid}"))?;
            let encoded_leaf = encode_mutf7_folder(&leaf);
            let (disp, imap) = if let Some(pid) = parent_id.as_deref().filter(|s| !s.is_empty()) {
                let parent = store
                    .get_folder(pid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("父文件夹不存在: {pid}"))?;
                if parent.account_id != acct.id {
                    return Err("父文件夹不属于当前账户".into());
                }
                (
                    format!("{}/{leaf}", parent.display_name),
                    format!("{}/{}", parent.imap_name, encoded_leaf),
                )
            } else {
                if leaf.eq_ignore_ascii_case("INBOX") {
                    return Err("INBOX 为系统保留目录名称".into());
                }
                (leaf.clone(), encoded_leaf)
            };
            let existing = store.list_folders(&acct.id).map_err(|e| e.to_string())?;
            if existing.iter().any(|f| {
                f.imap_name.eq_ignore_ascii_case(&imap) || f.display_name.eq_ignore_ascii_case(&disp)
            }) {
                return Err(format!("同名文件夹已存在：{disp}"));
            }
            Ok((acct, disp, imap))
        })
        .await
        .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            imap_create_folder(&acct, &pw, &imap_name)
                .await
                .map_err(|e| format!("远端创建文件夹失败: {e}"))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || -> Result<Folder, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut fld = store
            .get_or_create_folder(&acct.id, &imap_name, FolderRole::Custom)
            .map_err(|e| e.to_string())?;
        fld.display_name = display_name;
        fld.role = FolderRole::Custom;
        store.upsert_folder(&fld).map_err(|e| e.to_string())?;
        Ok(fld)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rename_folder(
    state: State<'_, AppState>,
    folder_id: String,
    new_name: String,
) -> Result<Folder, String> {
    let leaf = validate_folder_leaf_name(&new_name)?;
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (acct, old_folder, new_imap, new_display) =
        tokio::task::spawn_blocking(move || -> Result<(Account, Folder, String, String), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
            if folder.role != FolderRole::Custom {
                return Err("系统内置文件夹不允许重命名".into());
            }
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;

            let encoded_leaf = encode_mutf7_folder(&leaf);
            let new_disp = match folder.display_name.rsplit_once('/') {
                Some((prefix, _)) if !prefix.is_empty() => format!("{prefix}/{leaf}"),
                _ => leaf.clone(),
            };
            let new_imap = match folder.imap_name.rsplit_once('/') {
                Some((prefix, _)) if !prefix.is_empty() => format!("{prefix}/{encoded_leaf}"),
                _ => {
                    if leaf.eq_ignore_ascii_case("INBOX") {
                        return Err("INBOX 为系统保留目录名称".into());
                    }
                    encoded_leaf
                }
            };
            let existing = store.list_folders(&acct.id).map_err(|e| e.to_string())?;
            if existing.iter().any(|f| {
                f.id != folder.id
                    && (f.imap_name.eq_ignore_ascii_case(&new_imap)
                        || f.display_name.eq_ignore_ascii_case(&new_disp))
            }) {
                return Err(format!("目标名称的文件夹已存在：{new_disp}"));
            }
            Ok((acct, folder, new_imap, new_disp))
        })
        .await
        .map_err(|e| e.to_string())??;

    if old_folder.imap_name == new_imap && old_folder.display_name == new_display {
        return Ok(old_folder);
    }

    if !demo_mode && acct.kind == AccountKind::Imap && old_folder.imap_name != new_imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            imap_rename_folder(&acct, &pw, &old_folder.imap_name, &new_imap)
                .await
                .map_err(|e| format!("远端重命名文件夹失败: {e}"))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .rename_folder(&folder_id, &new_imap, &new_display)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn delete_folder(state: State<'_, AppState>, folder_id: String) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (acct, folder) = tokio::task::spawn_blocking(move || -> Result<(Account, Folder), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let folder = store
            .get_folder(&fid)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
        if folder.role != FolderRole::Custom {
            return Err("系统内置文件夹不允许删除".into());
        }
        let acct = store
            .get_account(&folder.account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;
        Ok((acct, folder))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            imap_delete_folder(&acct, &pw, &folder.imap_name)
                .await
                .map_err(|e| format!("远端删除文件夹失败: {e}"))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_folder(&folder_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mark_folder_all_read(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (updated, acct, folder_imap, uids) = tokio::task::spawn_blocking(
        move || -> Result<(usize, Account, String, Vec<u32>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;
            let (updated, uids) = store
                .mark_folder_all_read(&fid)
                .map_err(|e| e.to_string())?;
            Ok((updated, acct, folder.imap_name, uids))
        },
    )
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty()
            && let Err(err) =
                imap_set_flags(&acct, &pw, &folder_imap, &uids, Some(true), None).await
        {
            let pool = state.db_pool.clone();
            let err_str = err.to_string();
            let payload = serde_json::json!({ "is_read": true, "is_starred": null }).to_string();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(store) = pool.get() {
                    for uid in uids {
                        let _ = store.enqueue_imap_op(
                            &acct.id,
                            "set_flags",
                            &folder_imap,
                            None,
                            uid,
                            &payload,
                            &err_str,
                        );
                    }
                }
            })
            .await;
        }
    }

    Ok(updated)
}

#[tauri::command]
async fn empty_trash_folder(state: State<'_, AppState>, folder_id: String) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (deleted, acct, folder_imap, uids) = tokio::task::spawn_blocking(
        move || -> Result<(usize, Account, String, Vec<u32>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;
            let (deleted, uids) = store
                .empty_trash_folder(&fid)
                .map_err(|e| e.to_string())?;
            Ok((deleted, acct, folder.imap_name, uids))
        },
    )
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty()
            && let Err(err) = imap_delete_permanently(&acct, &pw, &folder_imap, &uids).await
        {
            let pool = state.db_pool.clone();
            let err_str = err.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(store) = pool.get() {
                    for uid in uids {
                        let _ = store.enqueue_imap_op(
                            &acct.id,
                            "delete_permanent",
                            &folder_imap,
                            None,
                            uid,
                            "{}",
                            &err_str,
                        );
                    }
                }
            })
            .await;
        }
    }

    Ok(deleted)
}

#[tauri::command]
async fn move_messages_to_folder(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_folder_id: String,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    type ImapMoveGroup = (Account, String, String, Vec<u32>);
    let (moved, groups) = tokio::task::spawn_blocking(
        move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let target = store
                .get_folder(&target_folder_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("目标文件夹不存在: {target_folder_id}"))?;
            let mut moved = 0usize;
            let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

            for id in &message_ids {
                let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())? else {
                    continue;
                };
                if detail.header.account_id != target.account_id {
                    continue;
                }
                if !demo_mode
                    && let Some(uid) = detail.header.imap_uid
                    && let Some(acct) = store
                        .get_account(&detail.header.account_id)
                        .map_err(|e| e.to_string())?
                    && acct.kind == AccountKind::Imap
                    && let Some(src_fld) = store
                        .get_folder(&detail.header.folder_id)
                        .map_err(|e| e.to_string())?
                    && src_fld.imap_name != target.imap_name
                {
                    let key = (
                        acct.id.clone(),
                        src_fld.imap_name.clone(),
                        target.imap_name.clone(),
                    );
                    grouped
                        .entry(key)
                        .or_insert_with(|| (acct, src_fld.imap_name, target.imap_name.clone(), Vec::new()))
                        .3
                        .push(uid);
                }
                if store
                    .move_message_to_folder(id, &target.id)
                    .map_err(|e| e.to_string())?
                {
                    moved += 1;
                }
            }
            Ok((moved, grouped.into_values().collect()))
        })
        .await
        .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_move_messages(&acct, &pw, &src_imap, &dst_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "move",
                                &src_imap,
                                Some(&dst_imap),
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(moved)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn search_messages(
    state: State<'_, AppState>,
    query: String,
    account_id: Option<String>,
    folder_id: Option<String>,
    special_view: Option<String>,
    sort_by: Option<String>,
    group_by_thread: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<MessageListPage, String> {
    let store = state.open_store()?;
    let page_size = limit.unwrap_or(100).clamp(1, 500);
    let page_offset = offset.unwrap_or(0);
    let trimmed = query.trim();
    let sort = MessageSortBy::from_opt(sort_by.as_deref());
    let grouped = group_by_thread.unwrap_or(false);

    let is_global_view = matches!(special_view.as_deref(), Some("all" | "unread" | "starred"))
        || special_view.as_deref().is_some_and(|v| v.starts_with("label:"));

    let effective_account = if is_global_view || !trimmed.is_empty() {
        None
    } else {
        account_id.as_deref().filter(|s| !s.is_empty())
    };
    let effective_folder = if is_global_view {
        None
    } else {
        folder_id.as_deref().filter(|s| !s.is_empty())
    };

    let effective_query: String = if !trimmed.is_empty() {
        trimmed.to_string()
    } else if let Some(ref view) = special_view {
        if let Some(label_name) = view.strip_prefix("label:") {
            if label_name.contains(' ') {
                format!("label:\"{label_name}\"")
            } else {
                format!("label:{label_name}")
            }
        } else {
            match view.as_str() {
                "starred" => "is:starred".to_string(),
                "unread" => "is:unread".to_string(),
                _ => String::new(),
            }
        }
    } else {
        String::new()
    };

    if grouped {
        let (threads, total) = store
            .search_threads_page(
                &effective_query,
                effective_account,
                effective_folder,
                sort,
                page_size,
                page_offset,
            )
            .map_err(|e| e.to_string())?;
        let items: Vec<MessageHeader> = threads.iter().map(|t| t.latest_message.clone()).collect();
        let has_more = page_offset.saturating_add(threads.len()) < total;
        return Ok(MessageListPage {
            items,
            threads,
            total,
            offset: page_offset,
            has_more,
        });
    }

    let (items, total) = store
        .search_messages_page_sorted(
            &effective_query,
            effective_account,
            effective_folder,
            sort,
            page_size,
            page_offset,
        )
        .map_err(|e| e.to_string())?;

    let has_more = page_offset.saturating_add(items.len()) < total;
    Ok(MessageListPage {
        items,
        threads: Vec::new(),
        total,
        offset: page_offset,
        has_more,
    })
}

#[tauri::command]
fn list_thread_headers(
    state: State<'_, AppState>,
    thread_id: String,
) -> Result<Vec<MessageHeader>, String> {
    let store = state.open_store()?;
    store
        .list_thread_headers(&thread_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_attachments_center(
    state: State<'_, AppState>,
    query: Option<String>,
    kind: Option<String>,
    account_id: Option<String>,
    sort_by: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<AttachmentCenterPage, String> {
    let store = state.open_store()?;
    let page_size = limit.unwrap_or(100).clamp(1, 500);
    let page_offset = offset.unwrap_or(0);
    store
        .list_attachments_center(
            query.as_deref().unwrap_or(""),
            kind.as_deref(),
            account_id.as_deref(),
            sort_by.as_deref(),
            page_size,
            page_offset,
        )
        .map_err(|e| e.to_string())
}

fn render_html_with_cids(
    eml_store: Option<&EmlStore>,
    detail: &MessageDetail,
    raw_eml_opt: Option<&[u8]>,
) -> Option<String> {
    let sanitized = detail.html_body.as_deref().map(sanitize_email_html)?;
    let has_cids = detail
        .attachments
        .iter()
        .any(|a| a.content_id.is_some());
    if !has_cids {
        return Some(sanitized);
    }

    let owned_raw;
    let raw_bytes = match raw_eml_opt {
        Some(r) => r,
        None => {
            let store = eml_store?;
            owned_raw = store.read_eml(&detail.header.eml_rel_path).ok()?;
            &owned_raw
        }
    };

    const MAX_CID_PART_BYTES: usize = 5 * 1024 * 1024;
    const MAX_CID_TOTAL_BYTES: usize = 15 * 1024 * 1024;
    let mut total_bytes = 0usize;
    let mut cid_map = HashMap::new();
    for att in &detail.attachments {
        let Some(ref cid) = att.content_id else {
            continue;
        };
        if att.size_bytes as usize > MAX_CID_PART_BYTES {
            continue;
        }
        if let Some((_, bytes)) = extract_attachment_bytes(raw_bytes, att.part_index) {
            if bytes.len() > MAX_CID_PART_BYTES
                || total_bytes.saturating_add(bytes.len()) > MAX_CID_TOTAL_BYTES
            {
                continue;
            }
            total_bytes += bytes.len();
            let ct = if att.content_type.starts_with("image/") {
                att.content_type.as_str()
            } else {
                "application/octet-stream"
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            cid_map.insert(cid.clone(), format!("data:{ct};base64,{b64}"));
        }
    }
    Some(resolve_cid_images(&sanitized, &cid_map))
}

#[tauri::command]
fn get_message_detail(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<RenderedMessage>, String> {
    let store = state.open_store()?;
    let eml_store = state.eml_store().ok();
    let Some(detail) = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };

    let raw_main = eml_store
        .as_ref()
        .and_then(|es| es.read_eml(&detail.header.eml_rel_path).ok());
    let reply_to = raw_main.as_deref().and_then(extract_reply_to);

    let labels_map = store
        .get_labels_for_messages(std::slice::from_ref(&detail.header.id))
        .map_err(|e| e.to_string())?;
    let labels = labels_map.get(&detail.header.id).cloned().unwrap_or_default();

    let raw_thread = store
        .get_thread_messages(&detail.header.thread_id)
        .map_err(|e| e.to_string())?;
    let thread = raw_thread
        .into_iter()
        .map(|item| {
            let html = render_html_with_cids(eml_store.as_ref(), &item, None);
            ThreadItem {
                header: item.header,
                text_body: item.text_body,
                sanitized_html: html,
                attachments: item.attachments,
            }
        })
        .collect();

    let sanitized_html = render_html_with_cids(eml_store.as_ref(), &detail, raw_main.as_deref());
    Ok(Some(RenderedMessage {
        header: detail.header,
        text_body: detail.text_body,
        sanitized_html,
        attachments: detail.attachments,
        labels,
        thread,
        reply_to,
    }))
}

#[tauri::command]
async fn get_message_raw_source(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<tauri::ipc::Response, String> {
    const MAX_RAW_SOURCE_BYTES: usize = 2 * 1024 * 1024;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&message_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("message not found: {message_id}"))?;
        let raw = eml_store
            .read_eml(&detail.header.eml_rel_path)
            .map_err(|e| e.to_string())?;
        if raw.len() > MAX_RAW_SOURCE_BYTES {
            let mut end = MAX_RAW_SOURCE_BYTES;
            while end > 0 && (raw[end] & 0b1100_0000) == 0b1000_0000 {
                end -= 1;
            }
            let mut out = String::from_utf8_lossy(&raw[..end]).into_owned();
            out.push_str("\n\n--- [已截断：原始邮件超过 2 MB，仅显示前 2 MB 内容] ---");
            Ok(out.into_bytes())
        } else {
            Ok(String::from_utf8_lossy(&raw).into_owned().into_bytes())
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn set_message_flags(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    is_read: Option<bool>,
    is_starred: Option<bool>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    // Phase A: capture IMAP UIDs & folder names, then update SQLite synchronously.
    type ImapFlagGroup = (Account, String, Vec<u32>);
    let (updated, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapFlagGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut updated = 0usize;
        let mut grouped: HashMap<(String, String), (Account, String, Vec<u32>)> = HashMap::new();

        for id in &message_ids {
            if !demo_mode
                && let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())?
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(folder) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
            {
                let key = (acct.id.clone(), folder.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, folder.imap_name, Vec::new()))
                    .2
                    .push(uid);
            }
            if store
                .set_message_flags(id, is_read, is_starred)
                .map_err(|e| e.to_string())?
            {
                updated += 1;
            }
        }
        Ok((updated, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Phase B: write back to IMAP without holding SQLite, queuing failed ops for next sync.
    if !demo_mode {
        for (acct, folder_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_set_flags(&acct, &pw, &folder_imap, &uids, is_read, is_starred).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let payload = serde_json::json!({ "is_read": is_read, "is_starred": is_starred }).to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "set_flags",
                                &folder_imap,
                                None,
                                uid,
                                &payload,
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(updated)
}

#[tauri::command]
async fn move_messages_to_role(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_role: String,
) -> Result<usize, String> {
    let (imap_name, display_name, role) = match target_role.as_str() {
        "archive" => ("Archive", "归档", FolderRole::Archive),
        "trash" => ("Trash", "已删除", FolderRole::Trash),
        "junk" => ("Junk", "垃圾邮件", FolderRole::Junk),
        "inbox" => ("INBOX", "收件箱", FolderRole::Inbox),
        other => return Err(format!("不支持的目标角色: {other}")),
    };
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    type ImapMoveGroup = (Account, String, String, Vec<u32>);
    let (moved, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut moved = 0usize;
        let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

        for id in &message_ids {
            let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())? else {
                continue;
            };
            let mut target = match store
                .find_folder_by_role(&detail.header.account_id, role)
                .map_err(|e| e.to_string())?
            {
                Some(f) => f,
                None => store
                    .get_or_create_folder(&detail.header.account_id, imap_name, role)
                    .map_err(|e| e.to_string())?,
            };
            if target.display_name == imap_name && display_name != imap_name {
                target.display_name = display_name.to_string();
                let _ = store.upsert_folder(&target);
            }
            if !demo_mode
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(src_fld) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
                && src_fld.imap_name != target.imap_name
            {
                let key = (acct.id.clone(), src_fld.imap_name.clone(), target.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, src_fld.imap_name, target.imap_name.clone(), Vec::new()))
                    .3
                    .push(uid);
            }
            if store
                .move_message_to_folder(id, &target.id)
                .map_err(|e| e.to_string())?
            {
                moved += 1;
            }
        }
        Ok((moved, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_move_messages(&acct, &pw, &src_imap, &dst_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "move",
                                &src_imap,
                                Some(&dst_imap),
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(moved)
}

#[tauri::command]
async fn restore_messages_to_folders(
    state: State<'_, AppState>,
    items: Vec<RestoreFolderItem>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    type ImapMoveGroup = (Account, String, String, Vec<u32>);

    let (restored, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut restored = 0usize;
        let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

        for item in items {
            let Some(detail) = store
                .get_message_detail(&item.message_id)
                .map_err(|e| e.to_string())?
            else {
                continue;
            };
            let Some(target) = store.get_folder(&item.folder_id).map_err(|e| e.to_string())? else {
                continue;
            };
            if target.account_id != detail.header.account_id {
                continue;
            }
            if !demo_mode
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(src_fld) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
                && src_fld.imap_name != target.imap_name
            {
                let key = (acct.id.clone(), src_fld.imap_name.clone(), target.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, src_fld.imap_name, target.imap_name.clone(), Vec::new()))
                    .3
                    .push(uid);
            }
            if store
                .move_message_to_folder(&item.message_id, &item.folder_id)
                .map_err(|e| e.to_string())?
            {
                restored += 1;
            }
        }
        Ok((restored, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_move_messages(&acct, &pw, &src_imap, &dst_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "move",
                                &src_imap,
                                Some(&dst_imap),
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(restored)
}

#[tauri::command]
async fn delete_messages_permanently(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    type ImapDelGroup = (Account, String, Vec<u32>);
    let (deleted, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapDelGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        let mut grouped: HashMap<(String, String), ImapDelGroup> = HashMap::new();

        for id in &message_ids {
            if !demo_mode
                && let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())?
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(fld) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
            {
                let key = (acct.id.clone(), fld.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, fld.imap_name, Vec::new()))
                    .2
                    .push(uid);
            }
            if store
                .delete_message_permanently(id)
                .map_err(|e| e.to_string())?
            {
                deleted += 1;
            }
        }
        Ok((deleted, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, folder_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_delete_permanently(&acct, &pw, &folder_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "delete_permanent",
                                &folder_imap,
                                None,
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(deleted)
}

#[tauri::command]
fn list_labels(state: State<'_, AppState>) -> Result<Vec<LabelWithCounts>, String> {
    let store = state.open_store()?;
    store.list_labels_with_counts().map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_label(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    color: String,
) -> Result<Label, String> {
    if name.trim().is_empty() {
        return Err("标签名称不能为空".into());
    }
    let store = state.open_store()?;
    store
        .upsert_label(id.as_deref(), &name, &color)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_label(state: State<'_, AppState>, label_id: String) -> Result<bool, String> {
    let store = state.open_store()?;
    store.delete_label(&label_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_labels_for_messages(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<HashMap<String, Vec<Label>>, String> {
    let store = state.open_store()?;
    store
        .get_labels_for_messages(&message_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_messages_label(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    label_name: String,
    attach: bool,
) -> Result<usize, String> {
    let store = state.open_store()?;
    store
        .set_messages_label(&message_ids, &label_name, attach)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_filters(state: State<'_, AppState>) -> Result<Vec<FilterRule>, String> {
    let store = state.open_store()?;
    store.list_filters().map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_filter(
    state: State<'_, AppState>,
    input: FilterRuleInput,
) -> Result<FilterRule, String> {
    if input.name.trim().is_empty() {
        return Err("规则名称不能为空".into());
    }
    if input.conditions.is_empty() {
        return Err("请至少配置一个匹配条件".into());
    }
    if input.actions.is_empty() {
        return Err("请至少配置一个执行动作".into());
    }
    let store = state.open_store()?;
    let existing = store.list_filters().map_err(|e| e.to_string())?;
    let now = Utc::now().timestamp();
    let id = input
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("flt_{}", Uuid::new_v4().simple()));
    let existing_rule = existing.iter().find(|r| r.id == id);
    let priority = input.priority.unwrap_or_else(|| {
        existing_rule
            .map(|r| r.priority)
            .unwrap_or(((existing.len() + 1) * 10) as i32)
    });
    let rule = FilterRule {
        id,
        name: input.name.trim().to_string(),
        enabled: input.enabled,
        priority,
        match_mode: input.match_mode,
        account_id: input.account_id.filter(|s| !s.trim().is_empty()),
        conditions: input.conditions,
        actions: input.actions,
        stop_processing: input.stop_processing,
        created_at: existing_rule.map(|r| r.created_at).unwrap_or(now),
        updated_at: now,
    };
    store.upsert_filter(&rule).map_err(|e| e.to_string())?;
    Ok(rule)
}

#[tauri::command]
fn delete_filter(state: State<'_, AppState>, filter_id: String) -> Result<bool, String> {
    let store = state.open_store()?;
    store.delete_filter(&filter_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn reorder_filters(state: State<'_, AppState>, ordered_ids: Vec<String>) -> Result<(), String> {
    let store = state.open_store()?;
    store
        .reorder_filters(&ordered_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn run_filters_on_folder(
    state: State<'_, AppState>,
    folder_id: String,
    filter_ids: Option<Vec<String>>,
    dry_run: bool,
) -> Result<FilterRunReport, String> {
    let store = state.open_store()?;
    store
        .run_filters_on_folder(&folder_id, filter_ids.as_deref(), dry_run)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_draft(state: State<'_, AppState>, input: DraftInput) -> Result<Draft, String> {
    let store = state.open_store()?;
    let draft = Draft {
        id: input
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("drf_{}", Uuid::new_v4().simple())),
        account_id: input.account_id,
        to_addrs: input.to_addrs,
        cc_addrs: input.cc_addrs.unwrap_or_default(),
        bcc_addrs: input.bcc_addrs.unwrap_or_default(),
        subject: input.subject,
        html_body: input.html_body.unwrap_or_default(),
        text_body: input.text_body,
        in_reply_to: input.in_reply_to,
        updated_at: Utc::now().timestamp(),
    };
    store.save_draft(&draft).map_err(|e| e.to_string())?;

    if let Some(att_inputs) = input.attachments {
        let eml_store = state.eml_store()?;
        let existing_atts: HashMap<String, DraftAttachmentMeta> = store
            .list_draft_attachments(&draft.id)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|a| (a.id.clone(), a))
            .collect();
        let mut next_metas: Vec<DraftAttachmentMeta> = Vec::new();

        for att in att_inputs {
            if let Some(ref existing_id) = att.draft_attachment_id
                && let Some(prev) = existing_atts.get(existing_id)
            {
                next_metas.push(prev.clone());
                continue;
            }
            let safe_name = sanitize_windows_filename(&att.filename);
            let ct = att
                .content_type
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let bytes = if let Some(ref b64) = att.base64 {
                base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .map_err(|e| format!("草稿附件 {} 解码失败: {e}", att.filename))?
            } else if let (Some(src_mid), Some(part_idx)) =
                (att.source_message_id.as_deref(), att.source_part_index)
            {
                let src_detail = store
                    .get_message_detail(src_mid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("找不到源邮件 {src_mid}"))?;
                let raw_src = eml_store
                    .read_eml(&src_detail.header.eml_rel_path)
                    .map_err(|e| e.to_string())?;
                let (_, bytes) = extract_attachment_bytes(&raw_src, part_idx)
                    .ok_or_else(|| format!("源邮件缺少附件索引 {part_idx}"))?;
                bytes
            } else {
                continue;
            };
            let att_id = att
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("da_{}", Uuid::new_v4().simple()));
            let rel = eml_store
                .write_draft_attachment(&draft.id, &att_id, &safe_name, &bytes)
                .map_err(|e| format!("暂存草稿附件失败: {e}"))?;
            next_metas.push(DraftAttachmentMeta {
                id: att_id,
                draft_id: draft.id.clone(),
                filename: safe_name,
                content_type: ct,
                size_bytes: bytes.len() as u64,
                staging_rel_path: rel,
                content_id: att.content_id.filter(|s| !s.trim().is_empty()),
                is_inline: att.is_inline.unwrap_or(false),
            });
        }
        store
            .replace_draft_attachments(&draft.id, &next_metas)
            .map_err(|e| e.to_string())?;
    }

    Ok(draft)
}

#[tauri::command]
fn list_draft_attachments(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<Vec<DraftAttachmentView>, String> {
    let store = state.open_store()?;
    let eml_store = state.eml_store()?;
    let metas = store
        .list_draft_attachments(&draft_id)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(metas.len());
    for m in metas {
        let data_uri = if m.is_inline
            && m.size_bytes <= 5 * 1024 * 1024
            && m.content_type.to_ascii_lowercase().starts_with("image/")
        {
            eml_store.read_draft_attachment(&m.staging_rel_path).ok().map(|bytes| {
                let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                format!("data:{};base64,{b64}", m.content_type)
            })
        } else {
            None
        };
        out.push(DraftAttachmentView {
            id: m.id,
            draft_id: m.draft_id,
            filename: m.filename,
            content_type: m.content_type,
            size_bytes: m.size_bytes,
            content_id: m.content_id,
            is_inline: m.is_inline,
            data_uri,
        });
    }
    Ok(out)
}

#[tauri::command]
fn list_drafts(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<Draft>, String> {
    let store = state.open_store()?;
    store
        .list_drafts(account_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_draft(state: State<'_, AppState>, draft_id: String) -> Result<Option<Draft>, String> {
    let store = state.open_store()?;
    store.get_draft(&draft_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_draft(state: State<'_, AppState>, draft_id: String) -> Result<bool, String> {
    let store = state.open_store()?;
    store.delete_draft(&draft_id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn fetch_remote_images(urls: Vec<String>) -> Result<HashMap<String, String>, String> {
    Ok(fetch_remote_images_data_uris(urls, 4).await)
}

#[tauri::command]
fn list_trusted_remote_senders(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let store = state.open_store()?;
    store
        .list_trusted_remote_senders()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn trust_remote_sender(
    state: State<'_, AppState>,
    sender_addr: String,
) -> Result<Vec<String>, String> {
    let store = state.open_store()?;
    store
        .trust_remote_sender(&sender_addr)
        .map_err(|e| e.to_string())?;
    store
        .list_trusted_remote_senders()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn untrust_remote_sender(
    state: State<'_, AppState>,
    sender_addr: String,
) -> Result<Vec<String>, String> {
    let store = state.open_store()?;
    store
        .untrust_remote_sender(&sender_addr)
        .map_err(|e| e.to_string())?;
    store
        .list_trusted_remote_senders()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_account_signatures(state: State<'_, AppState>) -> Result<HashMap<String, String>, String> {
    let store = state.open_store()?;
    store.list_account_signatures().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_account_signature(
    state: State<'_, AppState>,
    account_id: String,
    signature_text: String,
) -> Result<(), String> {
    let store = state.open_store()?;
    store
        .set_account_signature(&account_id, &signature_text)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_signatures(state: State<'_, AppState>) -> Result<Vec<Signature>, String> {
    let store = state.open_store()?;
    store.list_signatures().map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_signature(
    state: State<'_, AppState>,
    input: SignatureInput,
) -> Result<Signature, String> {
    let store = state.open_store()?;
    let sig = Signature {
        id: input.id.unwrap_or_default(),
        name: input.name,
        account_id: input.account_id.filter(|s| !s.trim().is_empty()),
        html_body: sanitize_email_html(&input.html_body),
        text_body: input.text_body,
        is_default_new: input.is_default_new.unwrap_or(false),
        is_default_reply: input.is_default_reply.unwrap_or(false),
        updated_at: Utc::now().timestamp(),
    };
    store.upsert_signature(&sig).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_signature(state: State<'_, AppState>, signature_id: String) -> Result<bool, String> {
    let store = state.open_store()?;
    store
        .delete_signature(&signature_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_default_signature(
    state: State<'_, AppState>,
    account_id: Option<String>,
    kind: String,
    signature_id: Option<String>,
) -> Result<(), String> {
    let store = state.open_store()?;
    store
        .set_default_signature(account_id.as_deref(), &kind, signature_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_contacts(
    state: State<'_, AppState>,
    query: Option<String>,
    group_name: Option<String>,
) -> Result<Vec<Contact>, String> {
    let store = state.open_store()?;
    store
        .list_contacts(query.as_deref(), group_name.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_contact(state: State<'_, AppState>, input: ContactInput) -> Result<Contact, String> {
    let store = state.open_store()?;
    let contact = Contact {
        id: input.id.unwrap_or_default(),
        display_name: input.display_name,
        email: input.email,
        group_name: input.group_name.unwrap_or_default(),
        notes: input.notes.unwrap_or_default(),
        frequency: 0,
        last_used_at: 0,
        created_at: Utc::now().timestamp(),
    };
    store.upsert_contact(&contact).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_contact(state: State<'_, AppState>, contact_id: String) -> Result<bool, String> {
    let store = state.open_store()?;
    store.delete_contact(&contact_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn suggest_contacts(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<ContactSuggestion>, String> {
    let store = state.open_store()?;
    store
        .suggest_contacts(&query, limit.unwrap_or(10))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn import_contacts_vcf(
    state: State<'_, AppState>,
    source_path: String,
) -> Result<VcardImportResult, String> {
    let path = PathBuf::from(source_path.trim());
    let raw = std::fs::read(&path).map_err(|e| format!("读取 vCard 文件失败: {e}"))?;
    let parsed = parse_vcard(&raw);
    if parsed.is_empty() {
        return Err("未在 .vcf 文件中解析到有效邮箱联系人".into());
    }
    let store = state.open_store()?;
    let (imported, updated) = store
        .import_contacts_batch(&parsed)
        .map_err(|e| e.to_string())?;
    Ok(VcardImportResult { imported, updated })
}

#[tauri::command]
fn export_contacts_vcf(
    state: State<'_, AppState>,
    dest_path: String,
) -> Result<usize, String> {
    let store = state.open_store()?;
    let contacts = store.list_contacts(None, None).map_err(|e| e.to_string())?;
    let vcf = export_vcard(&contacts);
    let path = PathBuf::from(dest_path.trim());
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, vcf.as_bytes()).map_err(|e| format!("写入 vCard 文件失败: {e}"))?;
    Ok(contacts.len())
}

#[tauri::command]
async fn send_email_ui(
    state: State<'_, AppState>,
    input: SendEmailInput,
) -> Result<SendEmailOutput, String> {
    if input.to.is_empty() {
        return Err("请填写至少一个收件人".into());
    }

    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let account_id = input.account_id.clone();

    let (account, attachments) = tokio::task::spawn_blocking(move || -> Result<(Account, Vec<OutgoingAttachment>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let account = store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("找不到账户 {account_id}"))?;
        if !demo_mode && account.kind == AccountKind::LocalArchive {
            return Err("本地归档账户不能用于发送邮件，请选择 IMAP/SMTP 账户".into());
        }

        let mut resolved_atts = Vec::new();
        for att in input.attachments.unwrap_or_default() {
            let safe_name = sanitize_windows_filename(&att.filename);
            let ct = att
                .content_type
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let bytes = if let Some(ref b64) = att.base64 {
                base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .map_err(|e| format!("附件 {} 解码失败: {e}", att.filename))?
            } else if let Some(ref draft_att_id) = att.draft_attachment_id {
                let meta = store
                    .get_draft_attachment(draft_att_id)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("找不到暂存草稿附件 {draft_att_id}"))?;
                eml_store
                    .read_draft_attachment(&meta.staging_rel_path)
                    .map_err(|e| format!("读取草稿附件 {} 失败: {e}", att.filename))?
            } else if let (Some(src_mid), Some(part_idx)) =
                (att.source_message_id.as_deref(), att.source_part_index)
            {
                let src_detail = store
                    .get_message_detail(src_mid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("找不到转发源邮件 {src_mid}"))?;
                let raw_src = eml_store
                    .read_eml(&src_detail.header.eml_rel_path)
                    .map_err(|e| e.to_string())?;
                let (_, bytes) = extract_attachment_bytes(&raw_src, part_idx)
                    .ok_or_else(|| format!("源邮件缺少附件索引 {part_idx}"))?;
                bytes
            } else {
                return Err(format!("附件 {} 缺少内容", att.filename));
            };
            resolved_atts.push(OutgoingAttachment {
                filename: safe_name,
                content_type: ct,
                bytes,
                content_id: att.content_id.filter(|s| !s.trim().is_empty()),
                is_inline: att.is_inline.unwrap_or(false),
            });
        }

        Ok((account, resolved_atts))
    })
    .await
    .map_err(|e| e.to_string())??;

    let now_ts = Utc::now().timestamp();
    let msg_id = format!("msg_{}", Uuid::new_v4().simple());
    let domain = account
        .email
        .split('@')
        .nth(1)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or("rustyfox.local");
    let rfc_id = format!("<{msg_id}@{domain}>");
    let from_header = if account.display_name.trim().is_empty()
        || account.display_name == account.email
    {
        account.email.clone()
    } else {
        format!("{} <{}>", account.display_name, account.email)
    };
    let outgoing = OutgoingEmail {
        from: from_header,
        to: input.to.clone(),
        cc: input.cc.clone().unwrap_or_default(),
        bcc: input.bcc.clone().unwrap_or_default(),
        subject: input.subject.clone(),
        text_body: input.text_body.clone(),
        html_body: input.html_body.clone(),
        in_reply_to: input.in_reply_to.clone(),
        references: input.references.clone().unwrap_or_default(),
        attachments,
        message_id: Some(rfc_id),
    };

    let (raw_eml, mode, password_opt): (Vec<u8>, &'static str, Option<String>) =
        if demo_mode || account.kind == AccountKind::LocalArchive {
            let bytes = build_mime_message(&outgoing)
                .map_err(|e| e.to_string())?
                .formatted();
            (bytes, "demo-local", None)
        } else {
            let password = WindowsCredentialStore
                .get(&format!("account:{}", account.id))
                .map_err(|e| format!("未找到账户授权码（Windows 凭据管理器）: {e}"))?;
            let bytes = send_email(&account, &password, &outgoing)
                .await
                .map_err(|e| e.to_string())?;
            (bytes, "smtp-live", Some(password))
        };

    let data_dir_c = state.data_dir.clone();
    let acct_id_c = account.id.clone();
    let draft_id = input.draft_id.clone();
    let msg_id_c = msg_id.clone();
    let raw_for_append = raw_eml.clone();
    let to_for_contacts = input.to.clone();
    let cc_for_contacts = input.cc.clone().unwrap_or_default();
    let bcc_for_contacts = input.bcc.clone().unwrap_or_default();

    let pool_c = state.db_pool.clone();
    let (rel_path, sent_imap_name) = tokio::task::spawn_blocking(move || -> Result<(String, String), String> {
        let store = pool_c.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir_c).map_err(|e| e.to_string())?;

        let mut sent_folder = match store
            .find_folder_by_role(&acct_id_c, FolderRole::Sent)
            .map_err(|e| e.to_string())?
        {
            Some(f) => f,
            None => store
                .get_or_create_folder(&acct_id_c, "Sent", FolderRole::Sent)
                .map_err(|e| e.to_string())?,
        };
        if sent_folder.display_name == "Sent" {
            sent_folder.display_name = "已发送".to_string();
            let _ = store.upsert_folder(&sent_folder);
        }

        let sent_folder_seg = if !sent_folder.display_name.trim().is_empty() {
            sent_folder.display_name.as_str()
        } else {
            sent_folder.imap_name.as_str()
        };
        let (rel_path, sha256) = eml_store
            .write_eml(&acct_id_c, sent_folder_seg, now_ts, &msg_id_c, &raw_eml)
            .map_err(|e| e.to_string())?;

        let mut detail = parse_eml_bytes(
            &raw_eml,
            ParseEmlParams {
                id: msg_id_c,
                account_id: &acct_id_c,
                folder_id: &sent_folder.id,
                imap_uid: None,
                eml_rel_path: rel_path.clone(),
                content_sha256: sha256,
                is_read: true,
                is_starred: false,
            },
        );
        if detail.header.date_ts == 0 {
            detail.header.date_ts = now_ts;
        }
        store.insert_message(&detail).map_err(|e| e.to_string())?;
        let mut all_rcpts = Vec::new();
        all_rcpts.extend(to_for_contacts);
        all_rcpts.extend(cc_for_contacts);
        all_rcpts.extend(bcc_for_contacts);
        let _ = store.record_contact_usage(&all_rcpts);
        if let Some(ref did) = draft_id {
            let _ = store.delete_draft(did);
        }
        Ok((rel_path, sent_folder.imap_name))
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut warning = None;
    if !demo_mode
        && account.kind == AccountKind::Imap
        && account.auto_append_sent
        && std::env::var("SMTP_HOST").is_err()
        && let Some(pw) = password_opt
        && let Err(e) =
            imap_append_message(&account, &pw, &sent_imap_name, &raw_for_append, true).await
    {
        warning = Some(format!("邮件已发送，但同步写入远端「已发送」失败：{e}"));
    }

    Ok(SendEmailOutput {
        message_id: msg_id,
        eml_rel_path: rel_path,
        mode,
        warning,
    })
}

#[tauri::command]
async fn sync_account_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> Result<SyncSummary, String> {
    let account = {
        let store = state.open_store()?;
        store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("找不到账户 {account_id}"))?
    };
    if account.kind == AccountKind::LocalArchive || state.demo_mode {
        return Ok(SyncSummary {
            account_id,
            folders_synced: 1,
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
        });
    }
    let password = WindowsCredentialStore
        .get(&format!("account:{}", account.id))
        .map_err(|e| format!("未找到 IMAP 授权码: {e}"))?;
    let data_dir = state.data_dir.clone();
    let dir_after = data_dir.clone();
    let pool = state.db_pool.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        rt.block_on(sync_account_imap(&store, &eml_store, &account, &password, 100))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let unread = compute_total_unread(&state.db_pool);
    update_tray_tooltip(&app, unread);
    if !summary.newly_fetched_inbox_ids.is_empty() {
        notify_new_inbox_messages(&app, &dir_after, &summary.newly_fetched_inbox_ids);
    }
    Ok(summary)
}

#[tauri::command]
async fn import_mbox_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source_path: String,
    archive_name: String,
    merge_account_id: Option<String>,
) -> Result<ImportStats, String> {
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let src = PathBuf::from(source_path.trim());
    let opts = ImportOptions {
        merge_account_id: merge_account_id.filter(|s| !s.trim().is_empty()),
        archive_name: if archive_name.trim().is_empty() {
            "本地归档".to_string()
        } else {
            archive_name.trim().to_string()
        },
        batch_size: 500,
        ..ImportOptions::default()
    };
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        import_mbox_path_with_progress(&store, &eml_store, &src, &opts, |progress| {
            let _ = app.emit("import-progress", progress);
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn import_eml_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source_dir: String,
    archive_name: String,
    merge_account_id: Option<String>,
) -> Result<ImportStats, String> {
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let src = PathBuf::from(source_dir.trim());
    let opts = ImportOptions {
        merge_account_id: merge_account_id.filter(|s| !s.trim().is_empty()),
        archive_name: if archive_name.trim().is_empty() {
            "本地归档".to_string()
        } else {
            archive_name.trim().to_string()
        },
        batch_size: 500,
        ..ImportOptions::default()
    };
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        import_eml_dir_with_progress(&store, &eml_store, &src, &opts, |progress| {
            let _ = app.emit("import-progress", progress);
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_mbox_ui(
    state: State<'_, AppState>,
    folder_id: String,
    dest_path: String,
) -> Result<usize, String> {
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let dst = PathBuf::from(dest_path.trim());
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        export_mbox_folder(&store, &eml_store, &folder_id, &dst).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rebuild_index_ui(state: State<'_, AppState>) -> Result<ImportStats, String> {
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        rebuild_index(&store, &eml_store, 500).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn write_attachment_safely(dir: &Path, raw_filename: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let safe_name = sanitize_windows_filename(raw_filename);
    let (stem, ext) = match safe_name.rfind('.') {
        Some(idx) if idx > 0 => (&safe_name[..idx], &safe_name[idx..]),
        _ => (safe_name.as_str(), ""),
    };

    for idx in 0..10_000usize {
        let candidate = if idx == 0 {
            safe_name.clone()
        } else {
            format!("{stem} ({idx}){ext}")
        };
        let dest = dir.join(candidate);
        match OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(mut file) => {
                file.write_all(bytes).map_err(|e| e.to_string())?;
                #[cfg(target_os = "windows")]
                {
                    let mut ads = dest.as_os_str().to_os_string();
                    ads.push(":Zone.Identifier");
                    let _ = std::fs::write(PathBuf::from(ads), b"[ZoneTransfer]\r\nZoneId=3\r\n");
                }
                return Ok(dest);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Too many colliding attachment filenames in Downloads".to_string())
}

fn write_bytes_with_motw(dest: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(dest, bytes).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    {
        let mut ads = dest.as_os_str().to_os_string();
        ads.push(":Zone.Identifier");
        let _ = std::fs::write(PathBuf::from(ads), b"[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    Ok(dest.to_path_buf())
}

#[cfg(test)]
fn build_attachment_preview(
    filename: String,
    content_type: String,
    bytes: &[u8],
) -> AttachmentPreviewPayload {
    build_attachment_preview_with_mode(filename, content_type, bytes, false)
}

fn build_attachment_preview_with_mode(
    filename: String,
    content_type: String,
    bytes: &[u8],
    binary_transfer: bool,
) -> AttachmentPreviewPayload {
    const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
    let size_bytes = bytes.len() as u64;
    if bytes.len() > MAX_PREVIEW_BYTES {
        return AttachmentPreviewPayload {
            filename,
            content_type,
            size_bytes,
            kind: "unsupported",
            data_uri: None,
            text_content: None,
            message: Some("附件超过 5 MB 预览上限，请使用「另存为…」保存后查看".to_string()),
        };
    }

    let ct_lower = content_type.to_lowercase();
    let ext = filename
        .rsplit('.')
        .next()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Block SVG from inline image/data-URI preview to avoid embedded script vectors.
    if ct_lower.contains("svg") || ext == "svg" {
        let txt = std::str::from_utf8(bytes)
            .map(str::to_string)
            .unwrap_or_else(|_| decode_bytes_with_charset(bytes, "gb18030"));
        return AttachmentPreviewPayload {
            filename,
            content_type,
            size_bytes,
            kind: "text",
            data_uri: None,
            text_content: Some(txt),
            message: Some("出于安全考虑，SVG 以纯源码方式预览".to_string()),
        };
    }

    let safe_img_ct = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "avif" => Some("image/avif"),
        _ if ct_lower.starts_with("image/") && !ct_lower.contains("svg") => {
            Some(content_type.as_str())
        }
        _ => None,
    };
    if let Some(img_ct) = safe_img_ct {
        let data_uri = if binary_transfer {
            None
        } else {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Some(format!("data:{img_ct};base64,{b64}"))
        };
        return AttachmentPreviewPayload {
            filename,
            content_type: img_ct.to_string(),
            size_bytes,
            kind: "image",
            data_uri,
            text_content: None,
            message: None,
        };
    }

    if ct_lower.contains("pdf") || ext == "pdf" {
        let data_uri = if binary_transfer {
            None
        } else {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Some(format!("data:application/pdf;base64,{b64}"))
        };
        return AttachmentPreviewPayload {
            filename,
            content_type: "application/pdf".to_string(),
            size_bytes,
            kind: "pdf",
            data_uri,
            text_content: None,
            message: None,
        };
    }

    let is_text = ct_lower.starts_with("text/")
        || ct_lower.contains("json")
        || ct_lower.contains("xml")
        || matches!(
            ext.as_str(),
            "txt"
                | "md"
                | "markdown"
                | "csv"
                | "tsv"
                | "json"
                | "log"
                | "xml"
                | "yaml"
                | "yml"
                | "toml"
                | "ini"
                | "conf"
                | "rs"
                | "ts"
                | "tsx"
                | "js"
                | "py"
                | "sql"
                | "sh"
                | "ps1"
                | "vcf"
                | "ics"
        );
    if is_text {
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => decode_bytes_with_charset(bytes, "gb18030"),
        };
        return AttachmentPreviewPayload {
            filename,
            content_type,
            size_bytes,
            kind: "text",
            data_uri: None,
            text_content: Some(text),
            message: None,
        };
    }

    AttachmentPreviewPayload {
        filename,
        content_type,
        size_bytes,
        kind: "unsupported",
        data_uri: None,
        text_content: None,
        message: Some("暂不支持在应用内直接预览该格式，请点击「另存为…」保存后用本地应用打开".to_string()),
    }
}

#[tauri::command]
fn extract_attachment_to_downloads(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    filename: String,
) -> Result<String, String> {
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (part_name, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;

    let downloads = std::env::var("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Downloads"))
        .unwrap_or_else(|_| state.data_dir.join("Downloads"));
    let requested = if filename.trim().is_empty() {
        part_name.as_str()
    } else {
        filename.as_str()
    };
    let dest = write_attachment_safely(&downloads, requested, &bytes)?;
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
fn extract_attachment_to_path(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    dest_path: String,
) -> Result<String, String> {
    let trimmed = dest_path.trim();
    if trimmed.is_empty() {
        return Err("保存路径不能为空".to_string());
    }
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (_, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;
    let saved = write_bytes_with_motw(Path::new(trimmed), &bytes)?;
    Ok(saved.to_string_lossy().to_string())
}

#[tauri::command]
fn extract_all_attachments_to_dir(
    state: State<'_, AppState>,
    message_id: String,
    dest_dir: String,
) -> Result<Vec<String>, String> {
    let trimmed = dest_dir.trim();
    if trimmed.is_empty() {
        return Err("目标目录不能为空".to_string());
    }
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;

    let non_inline: Vec<&AttachmentMeta> = detail
        .attachments
        .iter()
        .filter(|a| a.content_id.is_none())
        .collect();
    let targets: Vec<&AttachmentMeta> = if non_inline.is_empty() {
        detail.attachments.iter().collect()
    } else {
        non_inline
    };
    if targets.is_empty() {
        return Err("该邮件没有可保存的附件".to_string());
    }

    let dir_path = Path::new(trimmed);
    let mut saved = Vec::with_capacity(targets.len());
    for att in targets {
        if let Some((part_name, bytes)) = extract_attachment_bytes(&raw, att.part_index) {
            let name = if att.filename.trim().is_empty() {
                part_name.as_str()
            } else {
                att.filename.as_str()
            };
            let path = write_attachment_safely(dir_path, name, &bytes)?;
            saved.push(path.to_string_lossy().to_string());
        }
    }
    Ok(saved)
}

#[tauri::command]
fn read_attachment_preview(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    binary_transfer: Option<bool>,
) -> Result<AttachmentPreviewPayload, String> {
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let meta = detail
        .attachments
        .iter()
        .find(|a| a.part_index == part_index);
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (part_name, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;
    let filename = meta
        .map(|m| m.filename.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(part_name);
    let content_type = meta
        .map(|m| m.content_type.clone())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let payload = build_attachment_preview_with_mode(
        filename,
        content_type,
        &bytes,
        binary_transfer.unwrap_or(false),
    );
    Ok(payload)
}

fn validate_binary_attachment_preview(
    filename: &str,
    content_type: &str,
    byte_len: usize,
) -> Result<(), String> {
    const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
    let ct_lower = content_type.to_lowercase();
    let ext = filename
        .rsplit('.')
        .next()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if ct_lower.contains("svg") || ext == "svg" {
        return Err("SVG 附件禁止二进制内联渲染，仅支持纯文本源码预览".to_string());
    }
    if byte_len > MAX_PREVIEW_BYTES {
        return Err("附件超过 5 MB 预览上限，请使用「另存为…」保存后查看".to_string());
    }
    Ok(())
}

#[tauri::command]
fn read_attachment_binary(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
) -> Result<tauri::ipc::Response, String> {
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let meta = detail
        .attachments
        .iter()
        .find(|a| a.part_index == part_index);
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (part_name, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;
    let filename = meta
        .map(|m| m.filename.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(part_name);
    let content_type = meta
        .map(|m| m.content_type.clone())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    validate_binary_attachment_preview(&filename, &content_type, bytes.len())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn export_message_eml(
    state: State<'_, AppState>,
    message_id: String,
    dest_path: String,
) -> Result<String, String> {
    let trimmed = dest_path.trim();
    if trimmed.is_empty() {
        return Err("导出路径不能为空".to_string());
    }
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let dest = Path::new(trimmed);
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(dest, &raw).map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
fn get_mcp_settings(state: State<'_, AppState>) -> Result<McpSettingsSnapshot, String> {
    let policy = load_or_default_policy(&state.policy_path).map_err(|e| e.to_string())?;
    let endpoint = state
        .mcp_endpoint
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| policy.server.http_bind.clone());
    let running = state.mcp_running.lock().map(|g| *g).unwrap_or(false);
    let stdio_config_json = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "rustyfox": {
                "command": "rustyfox-mcp.exe",
                "args": []
            }
        }
    }))
    .unwrap_or_default();
    Ok(McpSettingsSnapshot {
        mode_badge: if !policy.server.http_enabled {
            "OFF".into()
        } else {
            policy.mode_badge().into()
        },
        policy,
        bearer_token: state.mcp_bearer_token.clone(),
        token_warning: state.mcp_token_warning.clone(),
        endpoint,
        running,
        policy_path: state.policy_path.to_string_lossy().to_string(),
        stdio_config_json,
    })
}

#[tauri::command]
fn save_mcp_policy_ui(state: State<'_, AppState>, policy: McpPolicy) -> Result<McpPolicy, String> {
    policy.validate()?;
    save_policy(&state.policy_path, &policy).map_err(|e| e.to_string())?;
    Ok(policy)
}

#[tauri::command]
fn list_mcp_audit_log(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<AuditLogEntry>, String> {
    let store = state.open_store()?;
    store
        .list_mcp_audit_log(limit.unwrap_or(50).clamp(1, 500))
        .map_err(|e| e.to_string())
}

fn validate_external_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = tauri::Url::parse(trimmed)
        .map_err(|e| format!("Blocked malformed external URL '{trimmed}': {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(format!("Blocked unsupported external URL scheme: {trimmed}"));
    }
    Ok(parsed.to_string())
}

#[tauri::command]
fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let safe_url = validate_external_http_url(&url)?;
    app.opener()
        .open_url(&safe_url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_dir(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    std::fs::create_dir_all(&state.data_dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(state.data_dir.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| e.to_string())
}

fn escape_plain_text_as_html(text: &str) -> String {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!("<p>{}</p>", escaped.replace("\r\n", "\n").replace('\n', "<br/>"))
}

#[tauri::command]
fn build_reply_quote_ui(
    chinese_locale: bool,
    from: String,
    date_display: String,
    to: String,
    subject: String,
    original_html: Option<String>,
    original_text: String,
) -> String {
    let safe_body = match original_html {
        Some(ref html) if !html.trim().is_empty() => sanitize_email_html(html),
        _ => escape_plain_text_as_html(&original_text),
    };
    build_reply_quote(
        chinese_locale,
        &from,
        &date_display,
        &to,
        &subject,
        &safe_body,
    )
}

fn build_demo_multipart_invoice_eml(text_body: &str) -> Vec<u8> {
    // Real RFC 5322 multipart/mixed payload so clicking attachment chips in Demo Mode
    // extracts genuine bytes on-demand via `extract_attachment_bytes`.
    let boundary = "----=_RustyFox_Demo_Part_001";
    format!(
        "From: 周明 · 财务部 <finance@partner.cn>\r\n\
         To: demo@rustyfox.local\r\n\
         Cc: ops@partner.cn\r\n\
         Subject: 2026年Q3增值税专用发票确认与预算清单\r\n\
         Message-ID: <demo1@partner.cn>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: text/plain; charset=\"utf-8\"\r\n\
         \r\n\
         {text_body}\r\n\
         --{boundary}\r\n\
         Content-Type: text/csv; name=\"2026预算清单.csv\"\r\n\
         Content-Disposition: attachment; filename=\"2026预算清单.csv\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         77u/6aG555uuLOaAvehineOAgQrmirHkuJzljLrmioDmnK/mnI3liqHotLksMTI4MDAwLjAwCkFSTTY06YCC6YWN5LiO6aqM5pS25pSv5oyBLDQyMDAwLjAwCg==\r\n\
         --{boundary}\r\n\
         Content-Type: application/pdf; name=\"增值税发票_2026Q3.pdf\"\r\n\
         Content-Disposition: attachment; filename=\"增值税发票_2026Q3.pdf\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         JVBERi0xLjQKJSBSdXN0eUZveCBEZW1vIEludm9pY2UgUERGIDEuNAolJUVPRgo=\r\n\
         --{boundary}--\r\n"
    )
    .into_bytes()
}

fn seed_demo_data(data_dir: &Path) -> Result<(), String> {
    prepare_demo_dir(data_dir)?;
    let store =
        StorageStore::open_file(&data_dir.join("rustyfox.db")).map_err(|e| e.to_string())?;
    let eml_store = EmlStore::new(data_dir).map_err(|e| e.to_string())?;

    store
        .upsert_account(&Account {
            id: "demo_acc_1".into(),
            kind: AccountKind::Imap,
            email: "demo@rustyfox.local".into(),
            display_name: "Yulin".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "demo@rustyfox.local".into(),
            send_imap_id: false,
            auto_append_sent: true,
        })
        .map_err(|e| e.to_string())?;

    store
        .upsert_account(&Account::new_local_archive(
            "demo_archive_tb",
            "Thunderbird 历史归档",
        ))
        .map_err(|e| e.to_string())?;

    let folders = [
        ("demo_inbox", "demo_acc_1", "INBOX", "收件箱", FolderRole::Inbox),
        ("demo_sent", "demo_acc_1", "Sent", "已发送", FolderRole::Sent),
        ("demo_drafts", "demo_acc_1", "Drafts", "草稿箱", FolderRole::Drafts),
        ("demo_archive", "demo_acc_1", "Archive", "归档", FolderRole::Archive),
        ("demo_trash", "demo_acc_1", "Trash", "已删除", FolderRole::Trash),
        ("arch_2025", "demo_archive_tb", "2025/项目合同", "2025/项目合同", FolderRole::Custom),
    ];
    for (id, aid, imap_name, display_name, role) in folders {
        store
            .upsert_folder(&Folder {
                id: id.into(),
                account_id: aid.into(),
                imap_name: imap_name.into(),
                display_name: display_name.into(),
                role,
                uid_validity: Some(100),
                last_uid: 10,
                unread_count: 0,
            })
            .map_err(|e| e.to_string())?;
    }

    let html_invoice = "<div>\
        <p>你好，</p>\
        <p>请核对附件中的 <strong>2026年Q3增值税专用发票</strong> 与 <strong>2026预算清单.csv</strong>，如有税号或金额出入请直接回复此邮件，或联系 <a href=\"mailto:finance@partner.cn\">finance@partner.cn</a>。</p>\
        <table cellpadding=\"7\" cellspacing=\"0\" border=\"1\" style=\"border-collapse: collapse; border-color: #d4d1c9; font-size: 13px; margin: 12px 0; width: 100%; max-width: 540px;\">\
        <tr bgcolor=\"#f3f2ef\"><th align=\"left\">费用明细</th><th align=\"right\">不含税金额</th><th align=\"right\">税额 (6%)</th></tr>\
        <tr><td>华东区技术服务费</td><td align=\"right\">¥128,000.00</td><td align=\"right\">¥7,680.00</td></tr>\
        <tr><td>ARM64 适配与验收支持</td><td align=\"right\">¥42,000.00</td><td align=\"right\">¥2,520.00</td></tr>\
        </table>\
        <p>参考对账入口：<a href=\"https://example.com/invoice-check\">打开对账页面</a>（外链由系统默认浏览器打开，远程追踪像素与脚本已被 CSP 拦截）。</p>\
        <img src=\"https://tracker.example.com/pixel.png\" alt=\"远程追踪像素\" />\
        <script>alert('blocked')</script>\
        </div>";

    let html_arch = "<div>\
        <p>团队好，</p>\
        <p>本次架构评审确认三项基线：</p>\
        <ol>\
        <li>协议聚焦 <strong>IMAP + SMTP</strong>，彻底移除 POP3 与腾讯企业邮箱分支；</li>\
        <li>邮件主存储以标准 RFC 5322 <code>.eml</code> 目录树为单一事实源，SQLite FTS5 支持随时 <code>rebuild-index</code>；</li>\
        <li>MCP 写操作默认关闭，仅通过本地设置或 <code>mcp_policy.toml</code> 显式授权，全部写入审计日志。</li>\
        </ol>\
        <blockquote>原始会议纪要：建议优先覆盖 63.7 GB Thunderbird 离线归档的流式 <code>import-mbox</code> 场景，单文件 20 GB 不可整文件加载进内存。</blockquote>\
        </div>";

    let html_reply = "<div>\
        <p>已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。</p>\
        <blockquote>在 2026-12-20 09:30，陈工 &lt;chen@163.com&gt; 写道：<br/>本次架构评审确认三项基线：IMAP+SMTP 单轨、开放 .eml 存储、MCP 默认只读。</blockquote>\
        </div>";

    let demo_specs: Vec<(MessageDetail, &'static str, Option<Vec<u8>>)> = vec![
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m1".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(101),
                    rfc_message_id: Some("<demo1@partner.cn>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_1".into(),
                    subject: "2026年Q3增值税专用发票确认与预算清单".into(),
                    from_name: Some("周明 · 财务部".into()),
                    from_addr: "finance@partner.cn".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: "ops@partner.cn".into(),
                    date_ts: 1_797_758_000,
                    snippet: "请核对附件中的 2026年Q3增值税专用发票 与 2026预算清单.csv，周五前确认。".into(),
                    is_read: false,
                    is_starred: true,
                    has_attachment: true,
                    size_bytes: 184_320,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                },
                text_body: "你好，请核对 2026 年 Q3 增值税专用发票及预算表，确认无误后请在周五前回复。".into(),
                html_body: Some(html_invoice.into()),
                attachments: vec![
                    AttachmentMeta {
                        id: "att_1".into(),
                        message_id: "demo_m1".into(),
                        filename: "2026预算清单.csv".into(),
                        content_type: "text/csv".into(),
                        size_bytes: 94,
                        content_id: None,
                        part_index: 0,
                    },
                    AttachmentMeta {
                        id: "att_2".into(),
                        message_id: "demo_m1".into(),
                        filename: "增值税发票_2026Q3.pdf".into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 45,
                        content_id: None,
                        part_index: 1,
                    },
                ],
            },
            "INBOX",
            Some(build_demo_multipart_invoice_eml(
                "你好，请核对 2026 年 Q3 增值税专用发票及预算表，确认无误后请在周五前回复。",
            )),
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m2".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(102),
                    rfc_message_id: Some("<demo2@163.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_2".into(),
                    subject: "RustyFox Windows ARM64 架构评审纪要".into(),
                    from_name: Some("陈工".into()),
                    from_addr: "chen@163.com".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: "linhua@qq.com".into(),
                    date_ts: 1_797_742_000,
                    snippet: "本次架构评审确认 IMAP+SMTP 单轨、开放 .eml 存储、中文双路径检索与 MCP 审计日志。".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 6_400,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                },
                text_body: "团队好，本次架构评审确认 IMAP+SMTP 单轨、标准 .eml 目录树存储与 MCP 审计日志。".into(),
                html_body: Some(html_arch.into()),
                attachments: vec![],
            },
            "INBOX",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m3".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(103),
                    rfc_message_id: Some("<demo3@qq.com>".into()),
                    in_reply_to: Some("<demo2@163.com>".into()),
                    references: vec!["<demo2@163.com>".into()],
                    thread_id: "thr_demo_2".into(),
                    subject: "回复：RustyFox Windows ARM64 架构评审纪要".into(),
                    from_name: Some("林华".into()),
                    from_addr: "linhua@qq.com".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: "chen@163.com".into(),
                    date_ts: 1_797_752_000,
                    snippet: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 2_800,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                },
                text_body: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。".into(),
                html_body: Some(html_reply.into()),
                attachments: vec![],
            },
            "INBOX",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m4".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(104),
                    rfc_message_id: Some("<demo4@github.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_4".into(),
                    subject: "[rustyfox] Release v0.2.0-arm64 build checklist".into(),
                    from_name: Some("GitHub Actions".into()),
                    from_addr: "noreply@github.com".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_797_660_000,
                    snippet: "PE Machine 0xAA64 verified for rustyfox.exe, rustyfox-mcp.exe, rustyfox-cli.exe.".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 1_900,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                },
                text_body: "All three Windows ARM64 binaries passed PE 0xAA64 header verification and clippy -D warnings.".into(),
                html_body: None,
                attachments: vec![],
            },
            "INBOX",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m5".into(),
                    account_id: "demo_archive_tb".into(),
                    folder_id: "arch_2025".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<arch2025@vendor.cn>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_arch_1".into(),
                    subject: "【历史归档】2025年度设备采购合同扫描件（GB18030）".into(),
                    from_name: Some("采购部档案".into()),
                    from_addr: "procurement@vendor.cn".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_750_000_000,
                    snippet: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，无 IMAP UID 依赖，可直接全文检索。".into(),
                    is_read: true,
                    is_starred: true,
                    has_attachment: false,
                    size_bytes: 4_200,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                },
                text_body: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，保留原始 RFC 5322 .eml 文件，可随时导出为标准 mbox 或重建索引。".into(),
                html_body: None,
                attachments: vec![],
            },
            "2025/项目合同",
            None,
        ),
    ];

    for (mut detail, folder_seg, custom_raw) in demo_specs {
        let raw_bytes = custom_raw.unwrap_or_else(|| {
            format!(
                "From: {} <{}>\r\nTo: {}\r\nSubject: {}\r\nMessage-ID: {}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n",
                detail.header.from_name.as_deref().unwrap_or(""),
                detail.header.from_addr,
                detail.header.to_addrs,
                detail.header.subject,
                detail.header.rfc_message_id.as_deref().unwrap_or("<demo@local>"),
                detail.text_body
            )
            .into_bytes()
        });
        let (rel_path, sha256) = eml_store
            .write_eml(
                &detail.header.account_id,
                folder_seg,
                detail.header.date_ts,
                &detail.header.id,
                &raw_bytes,
            )
            .map_err(|e| e.to_string())?;
        detail.header.eml_rel_path = rel_path;
        detail.header.content_sha256 = sha256;
        store.insert_message(&detail).map_err(|e| e.to_string())?;
    }

    // Demo colored labels & assignments
    let _ = store.upsert_label(Some("lbl_finance"), "财务发票", "#d97706");
    let _ = store.upsert_label(Some("lbl_arch"), "架构评审", "#2563eb");
    let _ = store.upsert_label(Some("lbl_contract"), "合同归档", "#16a34a");
    let _ = store.add_label_to_message("demo_m1", "财务发票");
    let _ = store.add_label_to_message("demo_m2", "架构评审");
    let _ = store.add_label_to_message("demo_m3", "架构评审");
    let _ = store.add_label_to_message("demo_m5", "合同归档");

    // Demo filter rules
    let _ = store.upsert_filter(&FilterRule {
        id: "flt_demo_invoice".into(),
        name: "财务发票自动贴标并星标".into(),
        enabled: true,
        priority: 10,
        match_mode: FilterMatchMode::All,
        account_id: None,
        conditions: vec![
            FilterCondition {
                field: FilterField::Subject,
                op: FilterOp::Contains,
                value: "发票".into(),
            },
            FilterCondition {
                field: FilterField::HasAttachment,
                op: FilterOp::IsTrue,
                value: String::new(),
            },
        ],
        actions: vec![
            FilterAction::AddLabel {
                label_name: "财务发票".into(),
            },
            FilterAction::Star,
        ],
        stop_processing: true,
        created_at: 1_797_700_000,
        updated_at: 1_797_700_000,
    });
    let _ = store.upsert_filter(&FilterRule {
        id: "flt_demo_ci".into(),
        name: "GitHub 构建通知自动标为已读".into(),
        enabled: true,
        priority: 20,
        match_mode: FilterMatchMode::Any,
        account_id: Some("demo_acc_1".into()),
        conditions: vec![FilterCondition {
            field: FilterField::From,
            op: FilterOp::Contains,
            value: "noreply@github.com".into(),
        }],
        actions: vec![FilterAction::MarkRead],
        stop_processing: false,
        created_at: 1_797_700_100,
        updated_at: 1_797_700_100,
    });

    store
        .save_draft(&Draft {
            id: "demo_draft_1".into(),
            account_id: "demo_acc_1".into(),
            to_addrs: "finance@partner.cn".into(),
            cc_addrs: "ops@partner.cn".into(),
            bcc_addrs: String::new(),
            subject: "回复：2026年Q3增值税专用发票确认".into(),
            html_body: "<p>周明你好，两笔金额已核对无误，可安排开票。</p>".into(),
            text_body: "周明你好，两笔金额已核对无误，可安排开票。".into(),
            in_reply_to: Some("<demo1@partner.cn>".into()),
            updated_at: 1_797_759_000,
        })
        .map_err(|e| e.to_string())?;

    let _ = store.record_mcp_audit(&McpAuditRecord {
        ts: 1_797_758_500,
        transport: "http",
        tool_name: "search_messages",
        account_id: Some("demo_acc_1"),
        args_digest: "query=发票",
        allowed: true,
        outcome: "ok",
        detail: "returned 1 message(s)",
    });
    let _ = store.record_mcp_audit(&McpAuditRecord {
        ts: 1_797_758_900,
        transport: "stdio",
        tool_name: "send_email",
        account_id: Some("demo_acc_1"),
        args_digest: "to=finance@partner.cn",
        allowed: false,
        outcome: "denied",
        detail: "policy denied: permissions.allow_send = false",
    });

    store
        .refresh_folder_unread_counts()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strip_header_controls(s: &str) -> String {
    s.chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '\0') && (c as u32) >= 0x20)
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_mailto_uri(raw: &str) -> Option<MailtoPayload> {
    let trimmed = raw.trim();
    if !trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"mailto:"))
    {
        return None;
    }
    let rest = &trimmed[7..];
    let (path_part, query_part) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };

    let mut to_parts: Vec<String> = Vec::new();
    let base_to = strip_header_controls(&percent_decode_utf8(path_part));
    if !base_to.is_empty() {
        to_parts.push(base_to);
    }

    let mut cc_parts: Vec<String> = Vec::new();
    let mut bcc_parts: Vec<String> = Vec::new();
    let mut subject = String::new();
    let mut body = String::new();

    if let Some(query) = query_part {
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k_raw, v_raw) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            let key = percent_decode_utf8(k_raw).trim().to_ascii_lowercase();
            let decoded_val = percent_decode_utf8(v_raw);
            match key.as_str() {
                "to" => {
                    let clean = strip_header_controls(&decoded_val);
                    if !clean.is_empty() {
                        to_parts.push(clean);
                    }
                }
                "cc" => {
                    let clean = strip_header_controls(&decoded_val);
                    if !clean.is_empty() {
                        cc_parts.push(clean);
                    }
                }
                "bcc" => {
                    let clean = strip_header_controls(&decoded_val);
                    if !clean.is_empty() {
                        bcc_parts.push(clean);
                    }
                }
                "subject" if subject.is_empty() => {
                    subject = strip_header_controls(&decoded_val);
                }
                "body" if body.is_empty() => {
                    body = decoded_val
                        .chars()
                        .filter(|&c| c != '\0')
                        .take(65_536)
                        .collect();
                }
                _ => {}
            }
        }
    }

    Some(MailtoPayload {
        to: to_parts.join(", "),
        cc: cc_parts.join(", "),
        bcc: bcc_parts.join(", "),
        subject,
        body,
    })
}

fn extract_mailto_from_args(args: &[String]) -> Option<MailtoPayload> {
    args.iter().find_map(|arg| parse_mailto_uri(arg))
}

#[tauri::command]
fn take_pending_mailto(state: State<'_, AppState>) -> Option<MailtoPayload> {
    state.pending_mailto.lock().ok().and_then(|mut guard| guard.take())
}

fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            get_shell_status,
            set_window_theme,
            set_app_behavior_prefs,
            update_tray_unread_count,
            send_test_notification,
            quit_app,
            take_pending_mailto,
            list_presets,
            lookup_preset,
            list_accounts,
            test_imap_connection,
            add_imap_account,
            update_imap_account,
            delete_account,
            list_folders,
            create_folder,
            rename_folder,
            delete_folder,
            mark_folder_all_read,
            empty_trash_folder,
            search_messages,
            list_thread_headers,
            list_attachments_center,
            get_message_detail,
            get_message_raw_source,
            export_message_eml,
            set_message_flags,
            move_messages_to_role,
            move_messages_to_folder,
            restore_messages_to_folders,
            delete_messages_permanently,
            list_labels,
            upsert_label,
            delete_label,
            get_labels_for_messages,
            set_messages_label,
            list_filters,
            upsert_filter,
            delete_filter,
            reorder_filters,
            run_filters_on_folder,
            save_draft,
            get_draft,
            list_drafts,
            delete_draft,
            list_draft_attachments,
            send_email_ui,
            sync_account_ui,
            import_mbox_ui,
            import_eml_ui,
            export_mbox_ui,
            rebuild_index_ui,
            extract_attachment_to_downloads,
            extract_attachment_to_path,
            extract_all_attachments_to_dir,
            read_attachment_preview,
            read_attachment_binary,
            fetch_remote_images,
            list_trusted_remote_senders,
            trust_remote_sender,
            untrust_remote_sender,
            list_account_signatures,
            set_account_signature,
            list_signatures,
            upsert_signature,
            delete_signature,
            set_default_signature,
            list_contacts,
            upsert_contact,
            delete_contact,
            suggest_contacts,
            import_contacts_vcf,
            export_contacts_vcf,
            get_mcp_settings,
            save_mcp_policy_ui,
            list_mcp_audit_log,
            open_external_url,
            open_data_dir,
            build_reply_quote_ui,
        ])
        .dangerously_cast_bigints_to_number()
        .error_handling(tauri_specta::ErrorHandlingMode::Throw)
        .mocks()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let specta_ipc = specta_builder();
    #[cfg(debug_assertions)]
    {
        let bindings_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
        let _ = specta_ipc.export(specta_typescript::Typescript::default(), &bindings_path);
    }
    let demo_mode = std::env::var("RUSTYFOX_DEMO_DATA")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let data_dir = default_data_dir(demo_mode);
    let policy_path = if demo_mode {
        data_dir.join("mcp_policy.toml")
    } else {
        default_policy_path()
    };

    if demo_mode {
        seed_demo_data(&data_dir).expect("failed to seed demo dataset");
    } else {
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = StorageStore::open_file(&data_dir.join("rustyfox.db"));
    }

    let (bearer_token, token_warning) = load_or_create_bearer_token();
    let policy = load_or_default_policy(&policy_path).unwrap_or_default();
    let initial_bind = policy.server.http_bind.clone();
    let launch_args: Vec<String> = std::env::args().collect();
    let initial_mailto = extract_mailto_from_args(&launch_args);

    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut builder = tauri::Builder::default()
        // Register single-instance FIRST so duplicate launches exit before binding MCP HTTP/SQLite
        // and forward any Windows `mailto:` argument to the already-running instance.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            reveal_main_window(app);
            if let Some(payload) = extract_mailto_from_args(&argv) {
                let _ = app.emit("open-mailto", payload);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        // Persist multi-monitor size/position/maximized only; omit VISIBLE (tray-safe) and DECORATIONS (frameless-safe).
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_decorum::init());

    #[cfg(debug_assertions)]
    {
        builder = builder.plugin(
            tauri_plugin_mcp_bridge::Builder::new()
                .bind_address("127.0.0.1")
                .build(),
        );
    }

    builder
        .setup(move |app| {
            let mut mica_applied = false;
            let mut mica_status = String::from("not-windows");
            // Do NOT call `window.create_overlay_titlebar()`: decorum injects a fixed full-width
            // z-index:100 drag div over the top 32px that blocks all custom titlebar buttons.
            // Instead we keep `tauri_plugin_decorum` registered so the Maximize button can invoke
            // `plugin:decorum|show_snap_overlay` directly on hover while custom drag spacers handle dragging.
            let decorum_status = String::from("Snap Layouts command ready (no overlay blocker)");

            if let Some(window) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                {
                    match window_vibrancy::apply_mica(&window, None) {
                        Ok(()) => {
                            mica_applied = true;
                            mica_status = String::from("Windows 11 Mica active");
                        }
                        Err(e) => {
                            mica_status = format!("Solid surface fallback: {e}");
                        }
                    }
                }
            }

            let cold_mailto = initial_mailto.or_else(|| {
                app.deep_link()
                    .get_current()
                    .ok()
                    .flatten()
                    .and_then(|urls| urls.iter().find_map(|u| parse_mailto_uri(u.as_str())))
            });

            let db_pool = StoragePool::for_data_dir(&data_dir);
            app.manage(AppState {
                data_dir: data_dir.clone(),
                policy_path: policy_path.clone(),
                db_pool: db_pool.clone(),
                demo_mode,
                mica_applied,
                mica_status,
                decorum_status,
                mcp_bearer_token: bearer_token.clone(),
                mcp_token_warning: token_warning,
                mcp_endpoint: Mutex::new(initial_bind.clone()),
                mcp_running: Mutex::new(false),
                idle_handles: Mutex::new(HashMap::new()),
                close_to_tray: AtomicBool::new(true),
                desktop_notifications: AtomicBool::new(true),
                last_notified_message: Mutex::new(None),
                pending_mailto: Mutex::new(cold_mailto),
            });

            let deep_link_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                if let Some(payload) = event
                    .urls()
                    .iter()
                    .find_map(|u| parse_mailto_uri(u.as_str()))
                {
                    reveal_main_window(&deep_link_handle);
                    let _ = deep_link_handle.emit("open-mailto", payload);
                }
            });

            // Build Windows system tray icon & context menu
            if let Ok(item_show) = MenuItemBuilder::with_id("tray_show_hide", "显示 / 隐藏 RustyFox").build(app)
                && let Ok(item_sync) = MenuItemBuilder::with_id("tray_sync_all", "立即同步全部账户").build(app)
                && let Ok(item_compose) = MenuItemBuilder::with_id("tray_compose", "新建邮件").build(app)
                && let Ok(sep) = PredefinedMenuItem::separator(app)
                && let Ok(item_quit) = MenuItemBuilder::with_id("tray_quit", "退出 RustyFox").build(app)
                && let Ok(tray_menu) = MenuBuilder::new(app)
                    .items(&[&item_show, &item_sync, &item_compose, &sep, &item_quit])
                    .build()
            {
                let initial_unread = compute_total_unread(&db_pool);
                let mut builder = TrayIconBuilder::with_id(TRAY_ID)
                    .menu(&tray_menu)
                    .show_menu_on_left_click(false)
                    .tooltip(format_tray_tooltip(initial_unread))
                    .on_menu_event(|app_handle, event| match event.id().as_ref() {
                        "tray_show_hide" => {
                            if let Some(win) = app_handle.get_webview_window("main") {
                                let visible = win.is_visible().unwrap_or(false);
                                let minimized = win.is_minimized().unwrap_or(false);
                                if visible && !minimized {
                                    let _ = win.hide();
                                } else {
                                    reveal_main_window(app_handle);
                                }
                            }
                        }
                        "tray_sync_all" => {
                            let _ = app_handle.emit("tray-action", "sync_all");
                        }
                        "tray_compose" => {
                            reveal_main_window(app_handle);
                            let _ = app_handle.emit("tray-action", "compose");
                        }
                        "tray_quit" => {
                            let _ = app_handle.emit("tray-action", "quit");
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                        | TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => {
                            let app_handle = tray.app_handle();
                            reveal_main_window(app_handle);
                            let st = app_handle.state::<AppState>();
                            if let Ok(mut guard) = st.last_notified_message.lock()
                                && let Some(target) = guard.take()
                            {
                                let _ = app_handle.emit("open-message", target);
                            }
                        }
                        _ => {}
                    });
                if let Some(icon) = app.default_window_icon().cloned() {
                    builder = builder.icon(icon);
                }
                let _ = builder.build(app);
            }

            if !demo_mode
                && let Ok(store) = db_pool.get()
                && let Ok(accounts) = store.list_accounts()
            {
                let st = app.state::<AppState>();
                for acct in accounts {
                    if acct.kind == AccountKind::Imap {
                        spawn_idle_for_account(
                            app.handle().clone(),
                            data_dir.clone(),
                            &st.idle_handles,
                            acct,
                        );
                    }
                }
            }

            // Spawn embedded localhost Streamable HTTP MCP server sharing the desktop SQLite pool
            let app_handle = app.handle().clone();
            let ctx = McpContext::new(data_dir, policy_path, "http").with_pool(db_pool);
            tauri::async_runtime::spawn(async move {
                match spawn_embedded_http_server(ctx, &initial_bind, bearer_token).await {
                    Ok(handle) => {
                        let st = app_handle.state::<AppState>();
                        if let Ok(mut ep) = st.mcp_endpoint.lock() {
                            *ep = handle.bind_addr.to_string();
                        }
                        if let Ok(mut running) = st.mcp_running.lock() {
                            *running = true;
                        }
                        std::mem::forget(handle);
                    }
                    Err(e) => {
                        let st = app_handle.state::<AppState>();
                        if let Ok(mut ep) = st.mcp_endpoint.lock() {
                            *ep = format!("bind failed: {e}");
                        }
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(specta_ipc.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running RustyFox");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_mode_ignores_custom_data_dir_and_requires_marker_before_wipe() {
        let resolved = resolve_data_dir(true, Some("D:\\RealMailbox"), Some("C:\\Users\\x\\AppData\\Local"));
        assert!(resolved.starts_with(std::env::temp_dir()));
        assert_ne!(resolved, PathBuf::from("D:\\RealMailbox"));

        let prod = resolve_data_dir(false, Some("D:\\RealMailbox"), Some("C:\\Users\\x\\AppData\\Local"));
        assert_eq!(prod, PathBuf::from("D:\\RealMailbox"));

        let real_dir = std::env::temp_dir().join(format!("rustyfox_real_guard_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&real_dir).unwrap();
        let sentinel = real_dir.join("precious.db");
        std::fs::write(&sentinel, b"do-not-delete").unwrap();

        let err = prepare_demo_dir(&real_dir).expect_err("must refuse deleting dir without marker");
        assert!(err.contains(DEMO_MARKER_FILE));
        assert!(sentinel.is_file());
        let _ = std::fs::remove_dir_all(&real_dir);

        let demo_dir = std::env::temp_dir().join(format!("rustyfox_demo_guard_{}", Uuid::new_v4().simple()));
        prepare_demo_dir(&demo_dir).expect("initial create");
        assert!(demo_dir.join(DEMO_MARKER_FILE).is_file());
        std::fs::write(demo_dir.join("stale.txt"), b"old").unwrap();
        prepare_demo_dir(&demo_dir).expect("marked dir resets cleanly");
        assert!(!demo_dir.join("stale.txt").exists());
        assert!(demo_dir.join(DEMO_MARKER_FILE).is_file());
        let _ = std::fs::remove_dir_all(&demo_dir);
    }

    #[test]
    fn attachment_write_sanitizes_deduplicates_and_writes_motw() {
        let dir = std::env::temp_dir().join(format!("rustyfox_dl_test_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();

        let p1 = write_attachment_safely(&dir, "report.pdf", b"first").unwrap();
        let p2 = write_attachment_safely(&dir, "report.pdf", b"second").unwrap();
        assert_eq!(p1.file_name().unwrap().to_str().unwrap(), "report.pdf");
        assert_eq!(p2.file_name().unwrap().to_str().unwrap(), "report (1).pdf");
        assert_eq!(std::fs::read(&p1).unwrap(), b"first");
        assert_eq!(std::fs::read(&p2).unwrap(), b"second");

        let ads = write_attachment_safely(&dir, "foo.pdf:evil.exe", b"x").unwrap();
        assert!(!ads.file_name().unwrap().to_str().unwrap().contains(':'));

        let reserved = write_attachment_safely(&dir, "CON.txt", b"x").unwrap();
        assert_eq!(reserved.file_name().unwrap().to_str().unwrap(), "_CON.txt");

        let exact = write_bytes_with_motw(&dir.join("custom.txt"), b"hello").unwrap();
        assert_eq!(std::fs::read(&exact).unwrap(), b"hello");

        let img_preview = build_attachment_preview("pic.png".into(), "image/png".into(), b"\x89PNG");
        assert_eq!(img_preview.kind, "image");
        assert!(img_preview.data_uri.unwrap().starts_with("data:image/png;base64,"));

        let svg_preview = build_attachment_preview(
            "vector.svg".into(),
            "image/svg+xml".into(),
            b"<svg><script>alert(1)</script></svg>",
        );
        assert_eq!(svg_preview.kind, "text");
        assert!(svg_preview.data_uri.is_none());

        let huge = vec![0u8; 5 * 1024 * 1024 + 1];
        let huge_preview = build_attachment_preview("big.pdf".into(), "application/pdf".into(), &huge);
        assert_eq!(huge_preview.kind, "unsupported");

        assert_eq!(format_tray_tooltip(0), "RustyFox · 全部已读");
        assert_eq!(format_tray_tooltip(7), "RustyFox · 7 封未读");
        assert!(format_new_mail_notification(&[]).is_none());

        let sample_hdr = |id: &str, name: Option<&str>, subj: &str, snippet: &str| MessageHeader {
            id: id.into(),
            account_id: "a1".into(),
            folder_id: "f1".into(),
            imap_uid: Some(1),
            rfc_message_id: None,
            in_reply_to: None,
            references: vec![],
            thread_id: id.into(),
            subject: subj.into(),
            from_name: name.map(Into::into),
            from_addr: "alice@example.com".into(),
            to_addrs: "me@example.com".into(),
            cc_addrs: String::new(),
            date_ts: 1_797_700_000,
            snippet: snippet.into(),
            is_read: false,
            is_starred: false,
            has_attachment: false,
            size_bytes: 128,
            eml_rel_path: "Mail/a1/INBOX/2026-12/m.eml".into(),
            content_sha256: "sha".into(),
        };
        let (t1, b1) = format_new_mail_notification(&[sample_hdr("m1", Some("周明"), "发票核对", "请查看附件")]).unwrap();
        assert_eq!(t1, "周明");
        assert!(b1.contains("发票核对") && b1.contains("请查看附件"));

        let (t2, b2) = format_new_mail_notification(&[
            sample_hdr("m1", Some("周明"), "发票核对", ""),
            sample_hdr("m2", None, "会议纪要", ""),
            sample_hdr("m3", Some("李雷"), "项目进度", ""),
        ])
        .unwrap();
        assert_eq!(t2, "RustyFox · 收到 3 封新邮件");
        assert!(b2.contains("周明: 发票核对") && b2.contains("alice@example.com: 会议纪要"));

        #[cfg(target_os = "windows")]
        {
            let mut z = p1.as_os_str().to_os_string();
            z.push(":Zone.Identifier");
            let motw = std::fs::read_to_string(PathBuf::from(z)).unwrap();
            assert!(motw.contains("ZoneId=3"));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_external_urls_and_mcp_policy() {
        assert!(validate_external_http_url("https://example.com/a?x=1").is_ok());
        assert!(validate_external_http_url("HTTP://localhost:8080").is_ok());
        for bad in [
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "mailto:alice@qq.com",
            "ms-msdt:/id",
            "https://",
        ] {
            assert!(validate_external_http_url(bad).is_err(), "expected reject for {bad}");
        }

        let mut p = McpPolicy::default();
        assert!(p.validate().is_ok());
        p.server.http_bind = "0.0.0.0:47291".into();
        assert!(p.validate().is_err());

        p.server.http_bind = "127.0.0.1:47291".into();
        p.limits.max_sends_per_hour = 0;
        assert!(p.validate().is_err());

        p.limits.max_sends_per_hour = 20;
        p.limits.allowed_recipient_domains = vec!["bad@domain.com".into()];
        assert!(p.validate().is_err());
    }

    #[test]
    fn validates_mcp_bearer_token_length_and_reports_credman_write_failure() {
        let valid_cred = "k".repeat(40);
        // Short RUSTYFOX_MCP_TOKEN is rejected with warning and falls back to valid credential store token
        let (tok1, warn1) = resolve_bearer_token_with(
            Some("short-token"),
            || Ok(valid_cred.clone()),
            |_| panic!("should not overwrite existing valid cred"),
        );
        assert_eq!(tok1, valid_cred);
        assert!(warn1.as_deref().unwrap_or("").contains("RUSTYFOX_MCP_TOKEN"));

        // Valid >=32-byte RUSTYFOX_MCP_TOKEN succeeds with zero warnings
        let valid_env = "e".repeat(32);
        let (tok2, warn2) = resolve_bearer_token_with(
            Some(&valid_env),
            || Err("missing".into()),
            |_| panic!("should not write when valid env token provided"),
        );
        assert_eq!(tok2, valid_env);
        assert!(warn2.is_none());

        // Missing cred + write failure generates 64-char token and surfaces warning
        let (tok3, warn3) = resolve_bearer_token_with(
            None,
            || Err("not found".into()),
            |_| Err("Access denied".into()),
        );
        assert_eq!(tok3.len(), 64);
        assert!(warn3.as_deref().unwrap_or("").contains("Windows 凭据管理器"));
    }

    #[test]
    fn validates_folder_leaf_names_safely() {
        assert_eq!(validate_folder_leaf_name(" 项目归档 ").unwrap(), "项目归档");
        assert_eq!(validate_folder_leaf_name("Q4-Bills").unwrap(), "Q4-Bills");
        for bad in ["", "   ", ".", "..", "a..b", "a/b", "a\\b", "a*b", "a%b", "bad\nname"] {
            assert!(validate_folder_leaf_name(bad).is_err(), "expected reject for {bad:?}");
        }
    }

    #[test]
    fn parses_mailto_uris_safely_with_rfc6068_and_crlf_scrubbing() {
        let parsed = parse_mailto_uri(
            "MAILTO:alice+work@example.com?cc=bob%40example.com&bcc=sec@example.com&subject=2026%E5%8F%91%E7%A5%A8%0D%0ABcc:evil&body=Line1%0ALine2",
        )
        .expect("valid mailto");
        assert_eq!(parsed.to, "alice+work@example.com");
        assert_eq!(parsed.cc, "bob@example.com");
        assert_eq!(parsed.bcc, "sec@example.com");
        assert_eq!(parsed.subject, "2026发票Bcc:evil");
        assert_eq!(parsed.body, "Line1\nLine2");

        // Non-mailto and multi-byte UTF-8 args must safely return None without panicking
        assert!(parse_mailto_uri("https://example.com").is_none());
        assert!(parse_mailto_uri("中文路径参数").is_none());
        assert!(parse_mailto_uri("𐀀0ࠀ").is_none());

        let args = vec![
            "rustyfox.exe".to_string(),
            "--flag".to_string(),
            "mailto:finance@partner.cn?subject=Hello%20World".to_string(),
        ];
        let found = extract_mailto_from_args(&args).expect("should extract from argv");
        assert_eq!(found.to, "finance@partner.cn");
        assert_eq!(found.subject, "Hello World");
    }

    #[test]
    fn binary_attachment_preview_skips_base64_and_enforces_svg_and_size_guards() {
        let png_bytes = b"\x89PNG\r\n\x1a\nfake";
        let bin_img = build_attachment_preview_with_mode(
            "photo.png".into(),
            "image/png".into(),
            png_bytes,
            true,
        );
        assert_eq!(bin_img.kind, "image");
        assert!(bin_img.data_uri.is_none(), "binary mode must skip base64 encoding");

        let bin_pdf = build_attachment_preview_with_mode(
            "invoice.pdf".into(),
            "application/pdf".into(),
            b"%PDF-1.4",
            true,
        );
        assert_eq!(bin_pdf.kind, "pdf");
        assert!(bin_pdf.data_uri.is_none(), "binary PDF must defer bytes to read_attachment_binary");

        // SVG stays forced to plain-text source preview even when binary_transfer=true
        let svg_preview = build_attachment_preview_with_mode(
            "diagram.svg".into(),
            "image/svg+xml".into(),
            b"<svg><script>alert(1)</script></svg>",
            true,
        );
        assert_eq!(svg_preview.kind, "text");
        assert!(svg_preview.data_uri.is_none());

        assert!(validate_binary_attachment_preview("diagram.svg", "image/svg+xml", 64).is_err());
        assert!(validate_binary_attachment_preview("x.png", "image/svg+xml", 64).is_err());
        assert!(validate_binary_attachment_preview("big.pdf", "application/pdf", 5 * 1024 * 1024 + 1).is_err());
        assert!(validate_binary_attachment_preview("ok.pdf", "application/pdf", 5 * 1024 * 1024).is_ok());
    }

    #[test]
    fn exports_typescript_bindings_for_all_ipc_commands() {
        let bindings_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
        specta_builder()
            .export(specta_typescript::Typescript::default(), &bindings_path)
            .expect("tauri-specta should export valid TypeScript bindings");
        let generated = std::fs::read_to_string(&bindings_path).expect("bindings.ts readable");
        assert!(generated.contains("getShellStatus"));
        assert!(generated.contains("readAttachmentBinary"));
        assert!(generated.contains("getMessageRawSource"));
        assert!(generated.contains("takePendingMailto"));
    }
}
