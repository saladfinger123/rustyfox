use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, atomic::Ordering},
    time::Duration,
};

use rustyfox_core::{
    model::{Account, AccountKind, FolderRole, MessageHeader},
    otp::detect_auth_info,
};
use rustyfox_mcp_core::{MailboxChangeEvent, policy::load_or_default_policy};
use rustyfox_proto::{
    idle::{IdleConnectionState, is_auth_error_msg, run_account_idle_loop_with_status},
    imap::ImapError,
    sync::{SyncMode, SyncProgressEvent, sync_account_imap_with_progress_and_cancel},
};
use rustyfox_storage::{EmlStore, StoragePool, WindowsCredentialStore};
use tauri::{
    Emitter, Manager, State,
    menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem},
};
use tauri_plugin_notification::NotificationExt;

use crate::state::{
    AccountConnectionStatus, AppState, MailtoPayload, NewMailArrivedEvent, NewMailTarget,
    RecentOtpEntry, ShellStatus,
};

pub(crate) const TRAY_ID: &str = "rustyfox-tray";

#[tauri::command]
pub(crate) fn get_shell_status(state: State<'_, AppState>) -> ShellStatus {
    let policy = load_or_default_policy(&state.policy_path).unwrap_or_default();
    let endpoint = state
        .mcp_endpoint
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| policy.server.http_bind.clone());
    let running = state.mcp_running.lock().map(|g| *g).unwrap_or(false);
    ShellStatus {
        app_name: "RustyFox",
        app_version: env!("CARGO_PKG_VERSION"),
        arch: std::env::consts::ARCH,
        demo_mode: state.demo_mode,
        data_dir: state.data_dir.to_string_lossy().to_string(),
        data_dir_conflict: state.data_dir_conflict.clone(),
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
pub(crate) fn set_window_theme(window: tauri::WebviewWindow, is_dark: bool) -> Result<(), String> {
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

pub(crate) fn format_tray_otp_label(entry: &RecentOtpEntry, is_zh: bool) -> String {
    let source = if entry.source_name.trim().is_empty() {
        if is_zh { "邮件" } else { "Mail" }
    } else {
        entry.source_name.trim()
    };
    if is_zh {
        format!("复制验证码 {} · {}", entry.code, source)
    } else {
        format!("Copy code {} · {}", entry.code, source)
    }
}

pub(crate) fn write_ascii_to_clipboard(text: &str) -> Result<(), String> {
    if text.is_empty() || text.len() > 16 || !text.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Invalid clipboard code payload".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new("clip")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to spawn clip.exe: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("Failed to write clipboard stdin: {e}"))?;
        }
        let status = child
            .wait()
            .map_err(|e| format!("Failed waiting on clip.exe: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("clip.exe exited with {status}"))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Clipboard write is only supported on Windows".to_string())
    }
}

pub(crate) fn build_tray_menu(app: &tauri::AppHandle, is_zh: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let recent_otps = app
        .try_state::<AppState>()
        .map(|st| st.recent_otp_snapshots())
        .unwrap_or_default();
    let (l_show, l_sync, l_compose, l_quit) = if is_zh {
        (
            "显示 / 隐藏 RustyFox",
            "立即同步全部账户",
            "新建邮件",
            "退出 RustyFox",
        )
    } else {
        (
            "Show / Hide RustyFox",
            "Sync All Accounts",
            "New Message",
            "Quit RustyFox",
        )
    };
    let mut builder = MenuBuilder::new(app);
    for (idx, entry) in recent_otps.iter().take(3).enumerate() {
        let id = format!("tray_otp_{idx}");
        let label = format_tray_otp_label(entry, is_zh);
        let item = MenuItemBuilder::with_id(id, label).build(app)?;
        builder = builder.item(&item);
    }
    if !recent_otps.is_empty() {
        let otp_sep = PredefinedMenuItem::separator(app)?;
        builder = builder.item(&otp_sep);
    }
    let item_show = MenuItemBuilder::with_id("tray_show_hide", l_show).build(app)?;
    let item_sync = MenuItemBuilder::with_id("tray_sync_all", l_sync).build(app)?;
    let item_compose = MenuItemBuilder::with_id("tray_compose", l_compose).build(app)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let item_quit = MenuItemBuilder::with_id("tray_quit", l_quit).build(app)?;
    builder
        .items(&[&item_show, &item_sync, &item_compose, &sep, &item_quit])
        .build()
}

pub(crate) fn refresh_tray_menu(app: &tauri::AppHandle) {
    let is_zh = app.state::<AppState>().is_zh();
    if let Some(tray) = app.tray_by_id(TRAY_ID)
        && let Ok(menu) = build_tray_menu(app, is_zh)
    {
        let _ = tray.set_menu(Some(menu));
    }
}

pub(crate) fn handle_tray_otp_click(app: &tauri::AppHandle, index: usize) {
    let Some(entry) = app.state::<AppState>().recent_otp_at(index) else {
        return;
    };
    if write_ascii_to_clipboard(&entry.code).is_ok() {
        let _ = app.emit("otp-copied", entry.code);
    }
}

pub(crate) fn format_tray_tooltip(unread_total: u32, is_zh: bool) -> String {
    if unread_total > 0 {
        if is_zh {
            format!("RustyFox · {unread_total} 封未读")
        } else {
            format!("RustyFox · {unread_total} unread")
        }
    } else if is_zh {
        "RustyFox · 全部已读".to_string()
    } else {
        "RustyFox · All read".to_string()
    }
}

pub(crate) fn update_tray_tooltip(app: &tauri::AppHandle, unread_total: u32) {
    update_tray_tooltip_with_badge_force(app, unread_total, false);
}

fn update_tray_tooltip_with_badge_force(
    app: &tauri::AppHandle,
    unread_total: u32,
    force_badge: bool,
) {
    let is_zh = app.state::<AppState>().is_zh();
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(format_tray_tooltip(unread_total, is_zh)));
    }
    crate::taskbar_badge::apply_taskbar_badge(app, unread_total, force_badge);
}

pub(crate) fn compute_total_unread(pool: &StoragePool) -> u32 {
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

pub(crate) fn reveal_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    // Windows recreates the taskbar button when a window is restored from tray;
    // reapply immediately, at 160ms, and once more at ~1s after Explorer attaches the button.
    crate::taskbar_badge::schedule_taskbar_badge_reapply(app);
}

pub(crate) fn format_new_mail_notification(
    items: &[MessageHeader],
    is_zh: bool,
) -> Option<(String, String)> {
    if items.is_empty() {
        return None;
    }
    let no_subject = if is_zh { "(无主题)" } else { "(No Subject)" };
    if items.len() == 1 {
        let m = &items[0];
        let sender = m
            .from_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(m.from_addr.as_str());
        let subj = if m.subject.trim().is_empty() {
            no_subject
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
    let title = if is_zh {
        format!("RustyFox · 收到 {} 封新邮件", items.len())
    } else {
        format!("RustyFox · {} new messages", items.len())
    };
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
                no_subject
            } else {
                m.subject.trim()
            };
            format!("{sender}: {subj}")
        })
        .collect();
    Some((title, preview.join("\n")))
}

pub(crate) fn notify_new_inbox_messages(app: &tauri::AppHandle, _data_dir: &Path, new_ids: &[String]) {
    if new_ids.is_empty() {
        return;
    }
    let st = app.state::<AppState>();
    let enabled = st.desktop_notifications.load(Ordering::Relaxed);
    let Ok(store) = st.db_pool.get() else {
        return;
    };
    let mut unread_headers = Vec::new();
    let mut detected_otps: Vec<RecentOtpEntry> = Vec::new();
    for id in new_ids {
        if let Ok(Some(detail)) = store.get_message_detail(id)
            && !detail.header.is_read
        {
            let auth = detect_auth_info(
                &detail.header.subject,
                &detail.text_body,
                detail.html_body.as_deref(),
            );
            if let Some(code) = auth.otp_code {
                let source_name = detail
                    .header
                    .from_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        detail
                            .header
                            .from_addr
                            .rsplit_once('@')
                            .map(|(_, d)| d.to_string())
                            .unwrap_or_else(|| detail.header.from_addr.clone())
                    });
                let source_short: String = source_name.chars().take(24).collect();
                detected_otps.push(RecentOtpEntry {
                    code,
                    source_name: source_short,
                    received_ts: detail.header.date_ts,
                    message_id: detail.header.id.clone(),
                });
            }
            unread_headers.push(detail.header);
        }
    }
    drop(store);
    detected_otps.sort_by_key(|e| e.received_ts);
    let mut otp_changed = false;
    for entry in detected_otps {
        if st.record_recent_otp(entry) {
            otp_changed = true;
        }
    }
    if otp_changed {
        refresh_tray_menu(app);
    }
    unread_headers.sort_by_key(|h| std::cmp::Reverse(h.date_ts));
    let is_zh = st.is_zh();
    let Some((title, body)) = format_new_mail_notification(&unread_headers, is_zh) else {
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
pub(crate) fn set_app_behavior_prefs(
    state: State<'_, AppState>,
    _close_to_tray: bool,
    desktop_notifications: bool,
) -> Result<(), String> {
    state
        .desktop_notifications
        .store(desktop_notifications, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub(crate) fn update_tray_unread_count(app: tauri::AppHandle, unread_total: u32) -> Result<(), String> {
    let first_frontend_report = !app
        .state::<AppState>()
        .badge_frontend_synced
        .swap(true, Ordering::AcqRel);
    update_tray_tooltip_with_badge_force(&app, unread_total, first_frontend_report);
    if first_frontend_report {
        crate::taskbar_badge::schedule_taskbar_badge_delayed_reapply(&app);
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_taskbar_badge_mode(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    mode: crate::taskbar_badge::TaskbarBadgeMode,
) -> Result<(), String> {
    if let Ok(mut guard) = state.taskbar_badge_mode.lock() {
        *guard = mode;
    }
    let unread = state.last_unread_total.load(Ordering::Relaxed);
    // Force reapply (reusing cached RGBA without redrawing) so frontend startup mode sync
    // never drops the badge when Explorer finishes creating the taskbar button late.
    crate::taskbar_badge::apply_taskbar_badge(&app, unread, true);
    Ok(())
}

#[tauri::command]
pub(crate) fn set_app_language(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    language: String,
) -> Result<(), String> {
    let is_zh = language.trim().to_ascii_lowercase().starts_with("zh");
    state.locale_is_zh.store(is_zh, Ordering::Relaxed);
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = build_tray_menu(&app, is_zh) {
            let _ = tray.set_menu(Some(menu));
        }
        let unread = compute_total_unread(&state.db_pool);
        let _ = tray.set_tooltip(Some(format_tray_tooltip(unread, is_zh)));
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn send_test_notification(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (title, body, err_prefix) = if state.is_zh() {
        (
            "RustyFox 桌面通知已就绪",
            "当 IMAP IDLE 后台收到新邮件时，将在此处第一时间提醒您。",
            "发送系统通知失败",
        )
    } else {
        (
            "RustyFox Desktop Notifications Ready",
            "You will be alerted here when new mail arrives via IMAP IDLE.",
            "Failed to send system notification",
        )
    };
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| format!("{err_prefix}: {e}"))
}

#[tauri::command]
pub(crate) fn quit_app(app: tauri::AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.wait_for_client_import_shutdown(std::time::Duration::from_millis(1500));
    }
    app.exit(0);
}

pub(crate) const MAX_DIRTY_RERUNS: usize = 3;
const DISABLED_RECONCILE_POLL_SECS: u64 = 60;

#[tauri::command]
pub(crate) fn list_account_statuses(state: State<'_, AppState>) -> Vec<AccountConnectionStatus> {
    state.list_account_status_snapshots()
}

fn fnv1a_u64(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = 0xcbf29ce484222325u64 ^ seed;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Per-account jitter bounded to `min(interval / 5, 180s)` so multiple accounts
/// do not trigger periodic full reconciliations at the exact same instant.
pub(crate) fn compute_reconcile_jitter(account_id: &str, interval: Duration, seed: u64) -> Duration {
    let max_jitter_secs = (interval.as_secs() / 5).min(180);
    if max_jitter_secs == 0 {
        return Duration::ZERO;
    }
    let offset = fnv1a_u64(account_id.as_bytes(), seed) % (max_jitter_secs + 1);
    Duration::from_secs(offset)
}

/// Staggered delay before the first periodic full reconcile after startup (15s..60s,
/// capped by `interval`), leaving immediate startup bandwidth for incremental INBOX catch-up.
pub(crate) fn compute_initial_reconcile_delay(
    account_id: &str,
    interval: Duration,
    seed: u64,
) -> Duration {
    if interval.is_zero() {
        return Duration::ZERO;
    }
    let extra = fnv1a_u64(account_id.as_bytes(), seed.wrapping_add(1)) % 46;
    Duration::from_secs(15 + extra).min(interval)
}

async fn sleep_reconcile_interruptible(
    dur: Duration,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(dur) => false,
        res = shutdown_rx.changed() => res.is_err() || *shutdown_rx.borrow(),
    }
}

/// Independent periodic full-reconciliation timer loop decoupled from IMAP IDLE pushes.
pub(crate) async fn run_periodic_reconcile_loop<I, J, F>(
    initial_delay: Duration,
    mut interval_fn: I,
    mut jitter_fn: J,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    mut on_tick: F,
) where
    I: FnMut() -> Option<Duration>,
    J: FnMut(Duration) -> Duration,
    F: FnMut(Duration),
{
    if *shutdown_rx.borrow() {
        return;
    }
    if !initial_delay.is_zero()
        && sleep_reconcile_interruptible(initial_delay, &mut shutdown_rx).await
    {
        return;
    }

    loop {
        if *shutdown_rx.borrow() {
            return;
        }
        let next_sleep = match interval_fn() {
            Some(interval) if !interval.is_zero() => {
                on_tick(interval);
                interval.saturating_add(jitter_fn(interval))
            }
            _ => Duration::from_secs(DISABLED_RECONCILE_POLL_SECS),
        };
        if sleep_reconcile_interruptible(next_sleep, &mut shutdown_rx).await {
            return;
        }
    }
}

pub(crate) fn trigger_background_account_sync(
    app2: tauri::AppHandle,
    dir2: PathBuf,
    aid: String,
    initial_mode: SyncMode,
) {
    // Deduplicate against an already-running or lock-waiting background sync for this account,
    // while awaiting `account_sync_lock` / `global_storage_lock` when held by non-sync operations
    // (flag/move/send/rename) so IDLE pushes are never stranded in `sync_dirty`.
    if app2.state::<AppState>().is_account_deleting(&aid) {
        return;
    }
    if !app2.state::<AppState>().try_claim_bg_sync(&aid) {
        if !app2.state::<AppState>().is_account_deleting(&aid) {
            app2.state::<AppState>().mark_sync_dirty_mode(&aid, initial_mode);
        }
        return;
    }
    struct BgSyncGuard {
        app: tauri::AppHandle,
        aid: String,
    }
    impl Drop for BgSyncGuard {
        fn drop(&mut self) {
            self.app.state::<AppState>().release_bg_sync(&self.aid);
        }
    }
    tauri::async_runtime::spawn(async move {
        let _bg_guard = BgSyncGuard {
            app: app2.clone(),
            aid: aid.clone(),
        };
        let cancel_rx = app2.state::<AppState>().subscribe_sync_cancel(&aid);
        if cancel_rx.is_cancelled() || app2.state::<AppState>().is_account_deleting(&aid) {
            return;
        }
        let global_lock = app2.state::<AppState>().global_storage_lock.clone();
        let _global_guard = global_lock.read_owned().await;
        let lock = app2.state::<AppState>().account_sync_lock(&aid);
        let _sync_guard = lock.lock_owned().await;
        if cancel_rx.is_cancelled() || app2.state::<AppState>().is_account_deleting(&aid) {
            return;
        }
        let mut mode = initial_mode;
        if let Some(dirty_mode) = app2.state::<AppState>().take_sync_dirty_mode(&aid)
            && dirty_mode == SyncMode::Full
        {
            mode = SyncMode::Full;
        }
        for _ in 0..=MAX_DIRTY_RERUNS {
            let st = app2.state::<AppState>();
            if cancel_rx.is_cancelled() || st.is_account_deleting(&aid) {
                break;
            }
            let pool_pol = st.db_pool.clone();
            let aid_pol = aid.clone();
            let (account_exists, policy) = tokio::task::spawn_blocking(move || {
                let Ok(s) = pool_pol.get() else {
                    return (false, rustyfox_core::model::AccountSyncPolicy::default_for_account(&aid_pol));
                };
                let exists = matches!(s.get_account(&aid_pol), Ok(Some(_)));
                let pol = s
                    .get_account_sync_policy(&aid_pol)
                    .unwrap_or_else(|_| rustyfox_core::model::AccountSyncPolicy::default_for_account(&aid_pol));
                (exists, pol)
            })
            .await
            .unwrap_or_else(|_| (false, rustyfox_core::model::AccountSyncPolicy::default_for_account(&aid)));
            if !account_exists {
                st.remove_account_status(&aid);
                break;
            }
            if !policy.auto_sync_enabled {
                break;
            }
            st.begin_account_sync(&app2, &aid);
            let max_per_folder = policy.max_messages_per_folder as usize;
            let dir_bg = dir2.clone();
            let aid_bg = aid.clone();
            let pool_bg = st.db_pool.clone();
            let app_prog = app2.clone();
            let cancel_bg = cancel_rx.clone();
            enum BgSyncOutcome {
                Done(rustyfox_proto::sync::SyncSummary),
                AccountGone,
                Cancelled,
                Failed(String),
            }
            let outcome: BgSyncOutcome =
                tokio::task::spawn_blocking(move || -> BgSyncOutcome {
                    let store = match pool_bg.get() {
                        Ok(s) => s,
                        Err(e) => return BgSyncOutcome::Failed(e.to_string()),
                    };
                    let eml_store = match EmlStore::new(&dir_bg) {
                        Ok(e) => e,
                        Err(e) => return BgSyncOutcome::Failed(e.to_string()),
                    };
                    let acct = match store.get_account(&aid_bg) {
                        Ok(Some(a)) => a,
                        Ok(None) => return BgSyncOutcome::AccountGone,
                        Err(e) => return BgSyncOutcome::Failed(e.to_string()),
                    };
                    let pw = match WindowsCredentialStore.get(&format!("account:{}", acct.id)) {
                        Ok(p) => p,
                        Err(e) => return BgSyncOutcome::Failed(e.to_string()),
                    };
                    let on_progress = |ev: SyncProgressEvent| {
                        let _ = app_prog.emit("sync-progress", ev);
                    };
                    let rt = tokio::runtime::Handle::current();
                    match rt.block_on(sync_account_imap_with_progress_and_cancel(
                        &store,
                        &eml_store,
                        &acct,
                        &pw,
                        max_per_folder,
                        mode,
                        Some(&on_progress),
                        cancel_bg,
                    )) {
                        Ok(sum) => BgSyncOutcome::Done(sum),
                        Err(ImapError::Cancelled) => BgSyncOutcome::Cancelled,
                        Err(e) => BgSyncOutcome::Failed(e.to_string()),
                    }
                })
                .await
                .unwrap_or_else(|e| BgSyncOutcome::Failed(format!("background sync task failed: {e}")));
            match outcome {
                BgSyncOutcome::Done(summary) => {
                    st.finish_account_sync(
                        &app2,
                        &aid,
                        Some(chrono::Utc::now().timestamp()),
                        None,
                    );
                    let _ = app2.emit(
                        "sync-progress",
                        SyncProgressEvent {
                            account_id: aid.clone(),
                            stage: "done".to_string(),
                            folder_index: summary.folders_synced,
                            folder_total: summary.folders_synced,
                            fetched: summary.messages_fetched,
                            total: summary.messages_fetched,
                            ..SyncProgressEvent::default()
                        },
                    );
                    if mode == SyncMode::Full {
                        st.record_full_reconcile(&aid);
                    }
                    if summary.merged_ghost_folders > 0 {
                        let _ = app2.emit(
                            "folders-merged",
                            serde_json::json!({
                                "account_id": aid,
                                "count": summary.merged_ghost_folders,
                            }),
                        );
                    }
                    for created_imap in &summary.auto_created_folders {
                        crate::commands::messages::emit_folder_auto_created(
                            Some(&app2),
                            &aid,
                            created_imap,
                        );
                    }
                    if !summary.rolled_back_moves.is_empty() {
                        crate::commands::messages::emit_imap_moves_rolled_back(
                            Some(&app2),
                            &summary.rolled_back_moves,
                        );
                    }
                    if !summary.reset_role_overrides.is_empty() {
                        crate::commands::messages::emit_folder_role_override_reset(
                            Some(&app2),
                            &summary.reset_role_overrides,
                        );
                    }
                    let _ = app2.emit(
                        "folder-divergence-changed",
                        serde_json::json!({
                            "account_id": aid,
                            "diverged_folder_ids": summary.diverged_folder_ids,
                        }),
                    );
                    if mode == SyncMode::Full
                        || summary.messages_fetched > 0
                        || !summary.newly_fetched_inbox_ids.is_empty()
                        || !summary.auto_created_folders.is_empty()
                        || !summary.rolled_back_moves.is_empty()
                    {
                        let _ = app2.emit("mailbox-updated", ());
                        let unread = compute_total_unread(&st.db_pool);
                        update_tray_tooltip(&app2, unread);
                        if !summary.newly_fetched_inbox_ids.is_empty() {
                            notify_new_inbox_messages(&app2, &dir2, &summary.newly_fetched_inbox_ids);
                        }
                        if summary.messages_fetched > 0 || !summary.newly_fetched_inbox_ids.is_empty() {
                            st.mcp_event_bus.publish(MailboxChangeEvent {
                                account_id: summary.account_id.clone(),
                                newly_fetched_inbox_ids: summary.newly_fetched_inbox_ids.clone(),
                                messages_fetched: summary.messages_fetched,
                            });
                        }
                        st.scheduler_notify.notify_one();
                    }
                }
                BgSyncOutcome::AccountGone => {
                    st.remove_account_status(&aid);
                    break;
                }
                BgSyncOutcome::Cancelled => {
                    st.finish_account_sync(&app2, &aid, None, None);
                    let _ = app2.emit(
                        "sync-progress",
                        SyncProgressEvent {
                            account_id: aid.clone(),
                            stage: "cancelled".to_string(),
                            ..SyncProgressEvent::default()
                        },
                    );
                    break;
                }
                BgSyncOutcome::Failed(err) => {
                    eprintln!("[idle-sync] account {aid} sync failed: {err}");
                    let next_state = if is_auth_error_msg(&err) {
                        "auth_error"
                    } else {
                        "error"
                    };
                    st.finish_account_sync(
                        &app2,
                        &aid,
                        None,
                        Some((next_state, err.clone())),
                    );
                    let _ = app2.emit(
                        "sync-progress",
                        SyncProgressEvent {
                            account_id: aid.clone(),
                            stage: "error".to_string(),
                            detail: Some(err.clone()),
                            ..SyncProgressEvent::default()
                        },
                    );
                    let _ = app2.emit(
                        "sync-error",
                        serde_json::json!({ "account_id": aid, "error": err }),
                    );
                }
            }
            if cancel_rx.is_cancelled() || st.is_account_deleting(&aid) {
                break;
            }
            let Some(next_mode) = st.take_sync_dirty_mode(&aid) else {
                break;
            };
            mode = next_mode;
        }
    });
}

pub(crate) fn spawn_idle_for_account(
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

    let rx_reconcile = rx.clone();
    let app_for_reconcile = app_handle.clone();
    let dir_for_reconcile = data_dir.clone();
    let aid_for_reconcile = account.id.clone();
    let jitter_seed = uuid::Uuid::new_v4().as_u128() as u64;

    tauri::async_runtime::spawn(async move {
        let initial_interval = {
            let st = app_for_reconcile.state::<AppState>();
            st.db_pool
                .get()
                .ok()
                .and_then(|s| s.get_account_sync_policy(&aid_for_reconcile).ok())
                .filter(|p| p.auto_sync_enabled && p.sync_interval_mins > 0)
                .map(|p| Duration::from_secs(u64::from(p.sync_interval_mins) * 60))
                .unwrap_or_else(|| Duration::from_secs(30 * 60))
        };
        let initial_delay =
            compute_initial_reconcile_delay(&aid_for_reconcile, initial_interval, jitter_seed);
        let mut tick_count = 0u64;
        run_periodic_reconcile_loop(
            initial_delay,
            || {
                let st = app_for_reconcile.state::<AppState>();
                st.db_pool
                    .get()
                    .ok()
                    .and_then(|s| s.get_account_sync_policy(&aid_for_reconcile).ok())
                    .filter(|p| p.auto_sync_enabled && p.sync_interval_mins > 0)
                    .map(|p| Duration::from_secs(u64::from(p.sync_interval_mins) * 60))
            },
            |interval| {
                tick_count = tick_count.wrapping_add(1);
                compute_reconcile_jitter(
                    &aid_for_reconcile,
                    interval,
                    jitter_seed.wrapping_add(tick_count),
                )
            },
            rx_reconcile,
            |interval| {
                let st = app_for_reconcile.state::<AppState>();
                if !st.is_account_deleting(&aid_for_reconcile)
                    && st.should_run_full_reconcile(&aid_for_reconcile, interval)
                {
                    trigger_background_account_sync(
                        app_for_reconcile.clone(),
                        dir_for_reconcile.clone(),
                        aid_for_reconcile.clone(),
                        SyncMode::Full,
                    );
                }
            },
        )
        .await;
    });

    let app_for_cb = app_handle.clone();
    let app_for_status = app_handle.clone();
    let dir_for_cb = data_dir.clone();
    tauri::async_runtime::spawn(async move {
        run_account_idle_loop_with_status(
            account,
            password,
            rx,
            move |aid| {
                trigger_background_account_sync(
                    app_for_cb.clone(),
                    dir_for_cb.clone(),
                    aid,
                    SyncMode::IncrementalInbox,
                );
            },
            move |aid, idle_state| {
                let st = app_for_status.state::<AppState>();
                match idle_state {
                    IdleConnectionState::Connected => {
                        st.set_account_idle_state(&app_for_status, &aid, "connected", None);
                    }
                    IdleConnectionState::Polling => {
                        st.set_account_idle_state(&app_for_status, &aid, "polling", None);
                    }
                    IdleConnectionState::AuthError(err) => {
                        st.set_account_idle_state(&app_for_status, &aid, "auth_error", Some(err));
                    }
                    IdleConnectionState::Error(err) => {
                        st.set_account_idle_state(&app_for_status, &aid, "error", Some(err));
                    }
                    IdleConnectionState::Offline => {
                        st.set_account_idle_state(&app_for_status, &aid, "offline", None);
                    }
                }
            },
        )
        .await;
    });
}

#[tauri::command]
pub(crate) fn take_pending_mailto(state: State<'_, AppState>) -> Option<MailtoPayload> {
    state.pending_mailto.lock().ok().and_then(|mut guard| guard.take())
}
