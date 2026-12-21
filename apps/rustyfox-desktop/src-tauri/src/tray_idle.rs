use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, atomic::Ordering},
};

use rustyfox_core::model::{Account, AccountKind, FolderRole, MessageHeader};
use rustyfox_mcp_core::{MailboxChangeEvent, policy::load_or_default_policy};
use rustyfox_proto::{idle::run_account_idle_loop, sync::sync_account_imap};
use rustyfox_storage::{EmlStore, SecretStore, StoragePool, WindowsCredentialStore};
use tauri::{Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

use crate::state::{AppState, MailtoPayload, NewMailArrivedEvent, NewMailTarget, ShellStatus};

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

pub(crate) fn format_tray_tooltip(unread_total: u32) -> String {
    if unread_total > 0 {
        format!("RustyFox · {unread_total} 封未读")
    } else {
        "RustyFox · 全部已读".to_string()
    }
}

pub(crate) fn update_tray_tooltip(app: &tauri::AppHandle, unread_total: u32) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(format_tray_tooltip(unread_total)));
    }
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
}

pub(crate) fn format_new_mail_notification(items: &[MessageHeader]) -> Option<(String, String)> {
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
    update_tray_tooltip(&app, unread_total);
    Ok(())
}

#[tauri::command]
pub(crate) fn send_test_notification(app: tauri::AppHandle) -> Result<(), String> {
    app.notification()
        .builder()
        .title("RustyFox 桌面通知已就绪")
        .body("当 IMAP IDLE 后台收到新邮件时，将在此处第一时间提醒您。")
        .show()
        .map_err(|e| format!("发送系统通知失败: {e}"))
}

#[tauri::command]
pub(crate) fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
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

    let app_for_cb = app_handle.clone();
    let dir_for_cb = data_dir.clone();
    tauri::async_runtime::spawn(async move {
        run_account_idle_loop(account, password, rx, move |aid| {
            let app2 = app_for_cb.clone();
            let dir2 = dir_for_cb.clone();
            tauri::async_runtime::spawn(async move {
                let lock = app2.state::<AppState>().account_sync_lock(&aid);
                let Ok(_sync_guard) = lock.try_lock_owned() else {
                    return;
                };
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
                    if summary.messages_fetched > 0 || !summary.newly_fetched_inbox_ids.is_empty() {
                        app2.state::<AppState>().mcp_event_bus.publish(MailboxChangeEvent {
                            account_id: summary.account_id.clone(),
                            newly_fetched_inbox_ids: summary.newly_fetched_inbox_ids.clone(),
                            messages_fetched: summary.messages_fetched,
                        });
                    }
                }
            });
        })
        .await;
    });
}

#[tauri::command]
pub(crate) fn take_pending_mailto(state: State<'_, AppState>) -> Option<MailtoPayload> {
    state.pending_mailto.lock().ok().and_then(|mut guard| guard.take())
}
