use std::sync::{Arc, Mutex};

use rustyfox_storage::{
    ClientImportProgress, ClientImportResult, ClientImportSelection, DiscoveredProfileSummary,
    DiscoveryEnvironment, DiskSpaceCheck, EmlStore, check_disk_space_for_selection,
    collect_existing_imap_emails, discover_clients, execute_client_import,
    inspect_manual_profile_dir,
};
use tauri::{Emitter, State};

use crate::state::{AppState, ClientImportStateSnapshot};

struct ImportCancelCleanup<'a> {
    state: &'a AppState,
    finished: bool,
}

impl Drop for ImportCancelCleanup<'_> {
    fn drop(&mut self) {
        self.state.clear_client_import_cancel_token();
        if !self.finished {
            self.state.mark_client_import_idle_if_running();
        }
    }
}

fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn localize_client_import_error(raw: &str, is_zh: bool) -> String {
    if let Some(client) = raw.strip_prefix("invalid input: source_client_running:") {
        return if is_zh {
            format!("检测到 {client} 正在运行，请先关闭后再导入，以免数据不一致。")
        } else {
            format!("{client} is currently running. Please close it first before importing.")
        };
    }
    if let Some(rest) = raw.strip_prefix("invalid input: insufficient_disk_space:") {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() == 3
            && let (Ok(avail), Ok(req), Ok(short)) = (
                parts[0].parse::<u64>(),
                parts[1].parse::<u64>(),
                parts[2].parse::<u64>(),
            )
        {
            return if is_zh {
                format!(
                    "磁盘可用空间不足：当前可用 {}，预计需要 {}（还差 {}）。请清理空间或减少勾选项目后再试。",
                    format_bytes_human(avail),
                    format_bytes_human(req),
                    format_bytes_human(short)
                )
            } else {
                format!(
                    "Insufficient disk space: {} available, {} required (short by {}). Free up space or uncheck some items first.",
                    format_bytes_human(avail),
                    format_bytes_human(req),
                    format_bytes_human(short)
                )
            };
        }
    }
    if raw.contains("unknown import") {
        return if is_zh {
            "导入项目编号无效或已过期，请重新扫描后再试。".to_string()
        } else {
            "Invalid or expired import selection. Please rescan and try again.".to_string()
        };
    }
    raw.to_string()
}

pub(crate) async fn scan_email_clients_with_env(
    state: &AppState,
    env: DiscoveryEnvironment,
) -> Result<Vec<DiscoveredProfileSummary>, String> {
    let pool = state.db_pool.clone();
    let discovered = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let existing_emails = collect_existing_imap_emails(&store).map_err(|e| e.to_string())?;
        Ok(discover_clients(&env, &existing_emails))
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(state.store_client_import_profiles(discovered, true))
}

pub(crate) async fn inspect_manual_client_profile_with_env(
    state: &AppState,
    source_dir: String,
    env: DiscoveryEnvironment,
) -> Result<Vec<DiscoveredProfileSummary>, String> {
    let approved = state.take_approved_read_path(&source_dir)?;
    let pool = state.db_pool.clone();
    let is_zh = state.is_zh();
    let discovered = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let existing_emails = collect_existing_imap_emails(&store).map_err(|e| e.to_string())?;
        let found = inspect_manual_profile_dir(&approved, &env, &existing_emails);
        if found.is_empty() {
            return Err(if is_zh {
                "所选文件夹中未找到可识别的邮件客户端数据，请选择包含邮件记录或设置的文件夹。"
            } else {
                "No supported email client data was found in the selected folder."
            }
            .to_string());
        }
        Ok(found)
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(state.store_client_import_profiles(discovered, false))
}

pub(crate) async fn authorize_external_account_storage_inner(
    state: &AppState,
    profile_id: String,
    account_id: String,
    source_dir: String,
) -> Result<DiscoveredProfileSummary, String> {
    let approved = state.take_approved_read_path(&source_dir)?;
    state.authorize_client_import_external_dir(&profile_id, &account_id, &approved)
}

pub(crate) async fn check_client_import_disk_space_with_env(
    state: &AppState,
    profile_id: String,
    import_mail_account_ids: Vec<String>,
    env: DiscoveryEnvironment,
) -> Result<DiskSpaceCheck, String> {
    let is_zh = state.is_zh();
    let Some(profile) = state.get_client_import_profile(&profile_id) else {
        return Err(if is_zh {
            "导入项目编号无效或已过期，请重新扫描后再试。"
        } else {
            "Invalid or expired import profile. Please rescan and try again."
        }
        .to_string());
    };
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        check_disk_space_for_selection(&profile, &import_mail_account_ids, &data_dir, &env)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) async fn start_client_import_with_env<F>(
    state: &AppState,
    selection: ClientImportSelection,
    env: DiscoveryEnvironment,
    on_progress: F,
) -> Result<ClientImportResult, String>
where
    F: FnMut(&ClientImportProgress) + Send + 'static,
{
    let is_zh = state.is_zh();
    let Some(mut profile) = state.get_client_import_profile(&selection.profile_id) else {
        return Err(if is_zh {
            "导入项目编号无效或已过期，请重新扫描后再试。"
        } else {
            "Invalid or expired import profile. Please rescan and try again."
        }
        .to_string());
    };

    // Re-check whether the source client started running after discovery so we never read an
    // active profile.
    if !profile.summary.client_running {
        let running_procs = env.query_running_processes();
        let lock_active = rustyfox_storage::client_import::mozilla::is_profile_lock_active(&profile.profile_dir);
        let proc_active = !profile.summary.is_manual
            && match profile.summary.client_kind {
                rustyfox_storage::ClientKind::Thunderbird
                | rustyfox_storage::ClientKind::Betterbird => running_procs
                    .iter()
                    .any(|p| p == "thunderbird.exe" || p == "betterbird.exe"),
                rustyfox_storage::ClientKind::SeaMonkey => {
                    running_procs.iter().any(|p| p == "seamonkey.exe")
                }
            };
        if lock_active || proc_active {
            profile.summary.client_running = true;
            profile.summary.running_reason = Some(if lock_active {
                "lock_file".to_string()
            } else {
                "process".to_string()
            });
        }
    }

    let cancel_token = state.begin_client_import_cancel_token()?;
    state.mark_client_import_running(&selection.profile_id);
    let mut cleanup = ImportCancelCleanup {
        state,
        finished: false,
    };

    // Read lock on global_storage_lock allows concurrent mailbox reads and IMAP syncs while
    // preventing full rebuild-index from colliding with the import.
    let _global_guard = state.global_storage_lock.read().await;

    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let runtime_arc = Arc::clone(&state.client_import_runtime);
    let profile_id_for_state = selection.profile_id.clone();
    let finished_profile_id = selection.profile_id.clone();
    let emit_cb = Arc::new(Mutex::new(on_progress));
    let emit_cb_bg = Arc::clone(&emit_cb);

    let bg_outcome = tokio::task::spawn_blocking(move || {
        let mut held_done: Option<ClientImportProgress> = None;
        let exec_res = (|| -> Result<ClientImportResult, String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
            execute_client_import(
                &store,
                &eml_store,
                &profile,
                &selection,
                &env,
                is_zh,
                Some(&cancel_token),
                |p| {
                    if p.done {
                        // Hold `done=true` until AppState commits `finished` + result so
                        // listeners querying `get_client_import_state` never observe stale `running`.
                        held_done = Some(p.clone());
                        return;
                    }
                    if let Ok(mut rt) = runtime_arc.lock() {
                        rt.phase = "running".to_string();
                        rt.profile_id = Some(profile_id_for_state.clone());
                        rt.progress = Some(p.clone());
                    }
                    if let Ok(mut cb) = emit_cb_bg.lock() {
                        cb(p);
                    }
                },
            )
            .map_err(|e| localize_client_import_error(&e.to_string(), is_zh))
        })();
        (exec_res, held_done)
    })
    .await;

    match bg_outcome {
        Ok((Ok(res), held_done)) => {
            // Commit terminal state and release cancel slot BEFORE emitting `done=true`.
            state.mark_client_import_finished(&finished_profile_id, res.clone());
            state.clear_client_import_cancel_token();
            cleanup.finished = true;

            let done_prog = held_done.unwrap_or_else(|| ClientImportProgress {
                phase: "done".to_string(),
                current_account: String::new(),
                current_folder: String::new(),
                folders_touched: res.folders_touched,
                imported_messages: res.imported_messages,
                skipped_duplicates: res.skipped_duplicates,
                skipped_expunged: res.skipped_expunged,
                failed_folders: res.failed_folders.len(),
                failed_messages: res.failed_messages_count,
                contacts_added: res.contacts_added,
                contacts_merged: res.contacts_merged,
                done: true,
                cancelled: res.cancelled,
            });
            if let Ok(mut cb) = emit_cb.lock() {
                cb(&done_prog);
            }
            Ok(res)
        }
        Ok((Err(err), _)) => {
            state.clear_client_import_cancel_token();
            state.mark_client_import_idle_if_running();
            cleanup.finished = true;

            let err_done = ClientImportProgress {
                phase: "error".to_string(),
                done: true,
                ..ClientImportProgress::default()
            };
            if let Ok(mut cb) = emit_cb.lock() {
                cb(&err_done);
            }
            Err(err)
        }
        Err(join_err) => {
            state.clear_client_import_cancel_token();
            state.mark_client_import_idle_if_running();
            cleanup.finished = true;

            let err_done = ClientImportProgress {
                phase: "error".to_string(),
                done: true,
                ..ClientImportProgress::default()
            };
            if let Ok(mut cb) = emit_cb.lock() {
                cb(&err_done);
            }
            Err(join_err.to_string())
        }
    }
}

#[tauri::command]
pub(crate) async fn scan_email_clients(
    state: State<'_, AppState>,
) -> Result<Vec<DiscoveredProfileSummary>, String> {
    if state.demo_mode {
        return Ok(Vec::new());
    }
    scan_email_clients_with_env(&state, DiscoveryEnvironment::from_system()).await
}

#[tauri::command]
pub(crate) async fn inspect_manual_client_profile(
    state: State<'_, AppState>,
    source_dir: String,
) -> Result<Vec<DiscoveredProfileSummary>, String> {
    inspect_manual_client_profile_with_env(&state, source_dir, DiscoveryEnvironment::from_system())
        .await
}

#[tauri::command]
pub(crate) async fn authorize_external_account_storage(
    state: State<'_, AppState>,
    profile_id: String,
    account_id: String,
    source_dir: String,
) -> Result<DiscoveredProfileSummary, String> {
    authorize_external_account_storage_inner(&state, profile_id, account_id, source_dir).await
}

#[tauri::command]
pub(crate) fn get_client_import_state(state: State<'_, AppState>) -> ClientImportStateSnapshot {
    state.get_client_import_state()
}

#[tauri::command]
pub(crate) fn clear_client_import_result(state: State<'_, AppState>) -> bool {
    state.clear_client_import_result()
}

#[tauri::command]
pub(crate) async fn check_client_import_disk_space(
    state: State<'_, AppState>,
    profile_id: String,
    import_mail_account_ids: Vec<String>,
) -> Result<DiskSpaceCheck, String> {
    check_client_import_disk_space_with_env(
        &state,
        profile_id,
        import_mail_account_ids,
        DiscoveryEnvironment::from_system(),
    )
    .await
}

#[tauri::command]
pub(crate) async fn start_client_import(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    selection: ClientImportSelection,
) -> Result<ClientImportResult, String> {
    let app_for_emit = app.clone();
    let result = start_client_import_with_env(
        &state,
        selection,
        DiscoveryEnvironment::from_system(),
        move |progress| {
            let _ = app_for_emit.emit("client-import-progress", progress);
        },
    )
    .await?;

    if result.imported_messages > 0 || result.contacts_added > 0 || result.contacts_merged > 0 {
        let _ = app.emit("mailbox-updated", ());
    }
    Ok(result)
}

#[tauri::command]
pub(crate) fn cancel_client_import(state: State<'_, AppState>) -> bool {
    state.cancel_active_client_import()
}
