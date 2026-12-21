use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use tauri::Emitter;
use tauri_plugin_updater::UpdaterExt;

use crate::state::{AppState, UpdateCheckResult, UpdateProgressEvent};

#[tauri::command]
pub(crate) async fn check_for_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("{}: {e}", state.tr("更新器初始化失败", "Failed to initialize updater")))?;
    let found = updater
        .check()
        .await
        .map_err(|e| format!("{}: {e}", state.tr("检查更新失败", "Failed to check for updates")))?;

    let result = match found.as_ref() {
        Some(update) => UpdateCheckResult {
            current_version,
            available: true,
            version: Some(update.version.clone()),
            date: update.date.map(|d| d.to_string()),
            notes: update.body.clone(),
        },
        None => UpdateCheckResult {
            current_version,
            available: false,
            version: None,
            date: None,
            notes: None,
        },
    };

    if let Ok(mut guard) = state.pending_update.lock() {
        *guard = found;
    }

    Ok(result)
}

struct UpdateInFlightGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for UpdateInFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
pub(crate) async fn install_pending_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    if state
        .update_in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(state
            .tr("更新正在进行中，请勿重复操作", "An update installation is already in progress")
            .to_string());
    }
    let _in_flight_guard = UpdateInFlightGuard(&state.update_in_flight);
    let pending = state
        .pending_update
        .lock()
        .ok()
        .and_then(|mut g| g.take());

    let update = match pending {
        Some(u) => u,
        None => {
            let updater = app
                .updater()
                .map_err(|e| format!("{}: {e}", state.tr("更新器初始化失败", "Failed to initialize updater")))?;
            updater
                .check()
                .await
                .map_err(|e| format!("{}: {e}", state.tr("检查更新失败", "Failed to check for updates")))?
                .ok_or_else(|| {
                    state
                        .tr("当前已是最新版本，无待安装更新", "You are already on the latest version")
                        .to_string()
                })?
        }
    };

    let downloaded = Arc::new(AtomicU64::new(0));
    let total_known = Arc::new(AtomicU64::new(0));
    let dl_cb_bytes = Arc::clone(&downloaded);
    let dl_cb_total = Arc::clone(&total_known);
    let dl_app = app.clone();

    let inst_bytes = Arc::clone(&downloaded);
    let inst_total = Arc::clone(&total_known);
    let inst_app = app.clone();

    let install_err_prefix = state
        .tr("下载或安装更新失败", "Failed to download or install update")
        .to_string();
    update
        .download_and_install(
            move |chunk_len, content_len| {
                let acc = dl_cb_bytes.fetch_add(chunk_len as u64, Ordering::Relaxed) + chunk_len as u64;
                if let Some(t) = content_len {
                    dl_cb_total.store(t, Ordering::Relaxed);
                }
                let _ = dl_app.emit(
                    "update-progress",
                    UpdateProgressEvent {
                        stage: "downloading",
                        downloaded: acc,
                        total: content_len,
                    },
                );
            },
            move || {
                let t = inst_total.load(Ordering::Relaxed);
                let _ = inst_app.emit(
                    "update-progress",
                    UpdateProgressEvent {
                        stage: "installing",
                        downloaded: inst_bytes.load(Ordering::Relaxed),
                        total: (t > 0).then_some(t),
                    },
                );
            },
        )
        .await
        .map_err(|e| format!("{install_err_prefix}: {e}"))?;

    app.restart();
}
