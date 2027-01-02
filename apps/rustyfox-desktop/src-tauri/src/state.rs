use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32},
    },
    time::{Duration, Instant},
};

use rustyfox_core::{
    filters::{FilterAction, FilterCondition, FilterMatchMode},
    model::{Account, AccountSyncPolicy, AttachmentMeta, Label, MessageHeader, ThreadSummary, TlsMode},
    otp::DetectedAuthInfo,
    search::{SearchLocalCoverage, SearchMatchContext, SearchWarning},
};
use rustyfox_mcp_core::{McpApprovalBroker, McpEventBus, McpPolicy, http::validate_bearer_token};
use rustyfox_proto::{
    imap::ImapProbeReport,
    sync::{AccountDeleteGuard, SyncCancelReceiver, SyncCancelRegistry, SyncMode},
};
use rustyfox_storage::{PooledStorage, StoragePool, WindowsCredentialStore, eml_store::hex_sha256};
use serde::{Deserialize, Serialize};
use tauri::Emitter;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub(crate) struct AccountStatusEntry {
    pub(crate) base_state: String,
    pub(crate) active_syncs: usize,
    pub(crate) last_sync_ts: Option<i64>,
    pub(crate) idle_error: Option<String>,
    pub(crate) sync_error_state: Option<String>,
    pub(crate) sync_error: Option<String>,
}

impl AccountStatusEntry {
    pub(crate) fn new_connected(last_sync_ts: Option<i64>) -> Self {
        Self {
            base_state: "connected".to_string(),
            active_syncs: 0,
            last_sync_ts,
            idle_error: None,
            sync_error_state: None,
            sync_error: None,
        }
    }

    pub(crate) fn snapshot(&self, account_id: &str) -> AccountConnectionStatus {
        let (state, last_error) = if self.active_syncs > 0 {
            (
                "syncing".to_string(),
                self.sync_error.clone().or_else(|| self.idle_error.clone()),
            )
        } else if let Some(ref err_state) = self.sync_error_state {
            (err_state.clone(), self.sync_error.clone())
        } else {
            (self.base_state.clone(), self.idle_error.clone())
        };
        AccountConnectionStatus {
            account_id: account_id.to_string(),
            state,
            last_sync_ts: self.last_sync_ts,
            last_error,
        }
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct AccountConnectionStatus {
    pub(crate) account_id: String,
    /// "idle" | "connected" | "syncing" | "polling" | "auth_error" | "error" | "offline"
    pub(crate) state: String,
    pub(crate) last_sync_ts: Option<i64>,
    pub(crate) last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub(crate) struct MailtoPayload {
    pub(crate) to: String,
    pub(crate) cc: String,
    pub(crate) bcc: String,
    pub(crate) subject: String,
    pub(crate) body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecentOtpEntry {
    pub(crate) code: String,
    pub(crate) source_name: String,
    pub(crate) received_ts: i64,
    pub(crate) message_id: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct UnsubscribeInfo {
    pub(crate) url: String,
    pub(crate) domain: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct UnsubscribeResult {
    pub(crate) status: u16,
    pub(crate) domain: String,
}

pub(crate) const IMAP_PROBE_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ProbeCacheKey {
    pub(crate) imap_host: String,
    pub(crate) imap_port: u16,
    pub(crate) imap_tls: TlsMode,
    pub(crate) username: String,
    pub(crate) password_sha256: String,
    pub(crate) send_imap_id: bool,
}

impl ProbeCacheKey {
    pub(crate) fn from_account(account: &Account, password: &str) -> Self {
        Self {
            imap_host: account.imap_host.trim().to_ascii_lowercase(),
            imap_port: account.imap_port,
            imap_tls: account.imap_tls,
            username: account.username.trim().to_ascii_lowercase(),
            password_sha256: hex_sha256(password.as_bytes()),
            send_imap_id: account.send_imap_id,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CachedImapProbe {
    pub(crate) fetched_at: Instant,
    pub(crate) report: ImapProbeReport,
}

pub(crate) struct AppState {
    pub(crate) data_dir: PathBuf,
    pub(crate) data_dir_conflict: Option<DataDirConflictInfo>,
    pub(crate) policy_path: PathBuf,
    pub(crate) db_pool: StoragePool,
    pub(crate) demo_mode: bool,
    pub(crate) mica_applied: bool,
    pub(crate) mica_status: String,
    pub(crate) decorum_status: String,
    pub(crate) mcp_bearer_token: String,
    pub(crate) mcp_token_warning: Option<String>,
    pub(crate) mcp_endpoint: Mutex<String>,
    pub(crate) mcp_running: Mutex<bool>,
    pub(crate) mcp_event_bus: McpEventBus,
    pub(crate) mcp_approval_broker: McpApprovalBroker,
    pub(crate) idle_handles: Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
    pub(crate) desktop_notifications: AtomicBool,
    pub(crate) locale_is_zh: AtomicBool,
    pub(crate) taskbar_badge_mode: Mutex<crate::taskbar_badge::TaskbarBadgeMode>,
    pub(crate) last_unread_total: AtomicU32,
    pub(crate) badge_cache: Mutex<crate::taskbar_badge::TaskbarBadgeCache>,
    pub(crate) badge_frontend_synced: AtomicBool,
    pub(crate) last_notified_message: Mutex<Option<NewMailTarget>>,
    pub(crate) pending_mailto: Mutex<Option<MailtoPayload>>,
    pub(crate) pending_update: Mutex<Option<tauri_plugin_updater::Update>>,
    pub(crate) update_in_flight: AtomicBool,
    pub(crate) approved_read_paths: Mutex<HashSet<String>>,
    pub(crate) approved_write_paths: Mutex<HashSet<String>>,
    pub(crate) sync_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    pub(crate) sync_cancels: SyncCancelRegistry,
    pub(crate) global_storage_lock: Arc<tokio::sync::RwLock<()>>,
    pub(crate) last_full_reconcile: Mutex<HashMap<String, Instant>>,
    pub(crate) sync_dirty: Mutex<HashMap<String, SyncMode>>,
    pub(crate) bg_sync_active: Mutex<HashSet<String>>,
    pub(crate) account_statuses: Mutex<HashMap<String, AccountStatusEntry>>,
    pub(crate) recent_otps: Mutex<VecDeque<RecentOtpEntry>>,
    pub(crate) probe_cache: Mutex<HashMap<ProbeCacheKey, CachedImapProbe>>,
    pub(crate) client_import_profiles:
        Mutex<HashMap<String, rustyfox_storage::DiscoveredProfileInternal>>,
    pub(crate) client_import_cancel: Mutex<Option<Arc<AtomicBool>>>,
    pub(crate) client_import_runtime: Arc<Mutex<ClientImportStateSnapshot>>,
    pub(crate) scheduler_notify: Arc<tokio::sync::Notify>,
    /// One-shot latch flipped to `true` once startup outbox recovery completes.
    /// Send and scheduler paths wait on this latch before claiming any outbox row.
    pub(crate) startup_recovery_tx: Arc<tokio::sync::watch::Sender<bool>>,
}

impl AppState {
    pub(crate) fn mark_startup_recovery_complete(&self) {
        self.startup_recovery_tx.send_replace(true);
    }

    pub(crate) async fn wait_for_startup_recovery(&self) {
        let mut rx = self.startup_recovery_tx.subscribe();
        while !*rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                break;
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, specta::Type)]
pub(crate) struct ClientImportStateSnapshot {
    /// `"idle"` | `"running"` | `"finished"`
    pub(crate) phase: String,
    pub(crate) profile_id: Option<String>,
    pub(crate) progress: Option<rustyfox_storage::ClientImportProgress>,
    pub(crate) result: Option<rustyfox_storage::ClientImportResult>,
}

impl ClientImportStateSnapshot {
    pub(crate) fn idle() -> Self {
        Self {
            phase: "idle".to_string(),
            profile_id: None,
            progress: None,
            result: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct NewMailTarget {
    pub(crate) account_id: String,
    pub(crate) folder_id: String,
    pub(crate) message_id: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct NewMailArrivedEvent {
    pub(crate) count: usize,
    pub(crate) account_id: String,
    pub(crate) folder_id: String,
    pub(crate) message_id: String,
    pub(crate) title: String,
    pub(crate) body: String,
}

impl AppState {
    pub(crate) fn is_zh(&self) -> bool {
        self.locale_is_zh.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn tr<'a>(&self, zh: &'a str, en: &'a str) -> &'a str {
        if self.is_zh() { zh } else { en }
    }

    pub(crate) fn open_store(&self) -> Result<PooledStorage, String> {
        self.db_pool.get().map_err(|e| e.to_string())
    }

    pub(crate) fn cache_imap_probe(&self, key: ProbeCacheKey, report: ImapProbeReport) {
        self.cache_imap_probe_at(key, report, Instant::now());
    }

    pub(crate) fn cache_imap_probe_at(
        &self,
        key: ProbeCacheKey,
        report: ImapProbeReport,
        fetched_at: Instant,
    ) {
        let mut guard = self.probe_cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, v| v.fetched_at.elapsed() <= IMAP_PROBE_CACHE_TTL);
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, CachedImapProbe { fetched_at, report });
    }

    pub(crate) fn take_fresh_imap_probe(&self, key: &ProbeCacheKey) -> Option<ImapProbeReport> {
        let mut guard = self.probe_cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, v| v.fetched_at.elapsed() <= IMAP_PROBE_CACHE_TTL);
        guard.remove(key).map(|entry| entry.report)
    }

    pub(crate) fn store_client_import_profiles(
        &self,
        profiles: Vec<rustyfox_storage::DiscoveredProfileInternal>,
        replace_auto: bool,
    ) -> Vec<rustyfox_storage::DiscoveredProfileSummary> {
        let mut guard = self
            .client_import_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if replace_auto {
            guard.retain(|_, v| v.summary.is_manual);
        }
        if guard.len() + profiles.len() > 64 {
            guard.clear();
        }
        let mut summaries = Vec::with_capacity(profiles.len());
        for prof in profiles {
            summaries.push(prof.summary.clone());
            guard.insert(prof.summary.id.clone(), prof);
        }
        summaries
    }

    pub(crate) fn get_client_import_profile(
        &self,
        profile_id: &str,
    ) -> Option<rustyfox_storage::DiscoveredProfileInternal> {
        let guard = self
            .client_import_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.get(profile_id.trim()).cloned()
    }

    pub(crate) fn authorize_client_import_external_dir(
        &self,
        profile_id: &str,
        account_id: &str,
        approved_dir: &std::path::Path,
    ) -> Result<rustyfox_storage::DiscoveredProfileSummary, String> {
        let mut guard = self
            .client_import_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(profile) = guard.get_mut(profile_id.trim()) else {
            return Err(self
                .tr(
                    "导入项目编号无效或已过期，请重新扫描后再试。",
                    "Invalid or expired import profile. Please rescan and try again.",
                )
                .to_string());
        };
        rustyfox_storage::authorize_external_account_dir(profile, account_id.trim(), approved_dir)
            .map_err(|e| {
                let raw = e.to_string();
                if raw.contains("unsafe_external_dir:") {
                    self.tr(
                        "所选文件夹包含符号链接或无效路径，已出于安全原因拒绝。",
                        "The selected folder contains a symlink or unsafe path and was rejected.",
                    )
                    .to_string()
                } else if raw.contains("unknown account id") {
                    self.tr(
                        "导入账户编号无效或已过期，请重新扫描后再试。",
                        "Invalid or expired import account ID. Please rescan and try again.",
                    )
                    .to_string()
                } else {
                    raw
                }
            })
    }

    pub(crate) fn get_client_import_state(&self) -> ClientImportStateSnapshot {
        let guard = self
            .client_import_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.phase.is_empty() {
            ClientImportStateSnapshot::idle()
        } else {
            guard.clone()
        }
    }

    pub(crate) fn mark_client_import_running(&self, profile_id: &str) {
        let mut guard = self
            .client_import_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = ClientImportStateSnapshot {
            phase: "running".to_string(),
            profile_id: Some(profile_id.to_string()),
            progress: Some(rustyfox_storage::ClientImportProgress {
                phase: "preparing".to_string(),
                ..rustyfox_storage::ClientImportProgress::default()
            }),
            result: None,
        };
    }

    pub(crate) fn mark_client_import_finished(
        &self,
        profile_id: &str,
        result: rustyfox_storage::ClientImportResult,
    ) {
        let mut guard = self
            .client_import_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = ClientImportStateSnapshot {
            phase: "finished".to_string(),
            profile_id: Some(profile_id.to_string()),
            progress: None,
            result: Some(result),
        };
    }

    pub(crate) fn mark_client_import_idle_if_running(&self) {
        let mut guard = self
            .client_import_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.phase == "running" {
            *guard = ClientImportStateSnapshot::idle();
        }
    }

    pub(crate) fn clear_client_import_result(&self) -> bool {
        let mut guard = self
            .client_import_runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.phase == "running" {
            return false;
        }
        *guard = ClientImportStateSnapshot::idle();
        true
    }

    pub(crate) fn begin_client_import_cancel_token(&self) -> Result<Arc<AtomicBool>, String> {
        let mut guard = self
            .client_import_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return Err(self
                .tr(
                    "已有导入任务正在进行，请等待完成或先取消",
                    "Another client import is already running",
                )
                .to_string());
        }
        let token = Arc::new(AtomicBool::new(false));
        *guard = Some(Arc::clone(&token));
        Ok(token)
    }

    pub(crate) fn clear_client_import_cancel_token(&self) {
        let mut guard = self
            .client_import_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    pub(crate) fn cancel_active_client_import(&self) -> bool {
        let guard = self
            .client_import_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref token) = *guard {
            token.store(true, std::sync::atomic::Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    /// Signal any active client import to cancel and wait briefly so the current SQLite batch
    /// commits or rolls back cleanly (deleting uncommitted `.eml` files) before process exit.
    pub(crate) fn wait_for_client_import_shutdown(&self, max_wait: Duration) {
        if !self.cancel_active_client_import() {
            return;
        }
        let started = Instant::now();
        while started.elapsed() < max_wait {
            let active = self
                .client_import_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some();
            if !active {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub(crate) fn account_sync_lock(&self, account_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self.sync_locks.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(account_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    pub(crate) fn subscribe_sync_cancel(&self, account_id: &str) -> SyncCancelReceiver {
        self.sync_cancels.subscribe(account_id)
    }

    pub(crate) fn is_account_deleting(&self, account_id: &str) -> bool {
        self.sync_cancels.is_deleting(account_id)
    }

    pub(crate) fn begin_account_delete(&self, account_id: &str) -> Result<AccountDeleteGuard, String> {
        self.sync_cancels.begin_delete(account_id).map_err(|_| {
            self.tr(
                "该账户正在删除中，请稍候",
                "Account deletion is already in progress",
            )
            .to_string()
        })
    }

    pub(crate) fn clear_full_reconcile(&self, account_id: &str) {
        let mut guard = self
            .last_full_reconcile
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.remove(account_id);
    }

    #[cfg(test)]
    pub(crate) fn mark_sync_dirty(&self, account_id: &str) {
        self.mark_sync_dirty_mode(account_id, SyncMode::IncrementalInbox);
    }

    pub(crate) fn mark_sync_dirty_mode(&self, account_id: &str, mode: SyncMode) {
        let mut guard = self.sync_dirty.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(account_id.to_string())
            .and_modify(|existing| {
                if mode == SyncMode::Full {
                    *existing = SyncMode::Full;
                }
            })
            .or_insert(mode);
    }

    pub(crate) fn take_sync_dirty_mode(&self, account_id: &str) -> Option<SyncMode> {
        let mut guard = self.sync_dirty.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(account_id)
    }

    pub(crate) fn take_sync_dirty(&self, account_id: &str) -> bool {
        self.take_sync_dirty_mode(account_id).is_some()
    }

    /// Claim the single-flight background sync slot for `account_id`.
    /// Returns `true` if the caller owns the slot; `false` if a background sync is already
    /// running or waiting for this account (caller should mark `sync_dirty_mode` instead).
    pub(crate) fn try_claim_bg_sync(&self, account_id: &str) -> bool {
        let mut guard = self.bg_sync_active.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(account_id.to_string())
    }

    pub(crate) fn release_bg_sync(&self, account_id: &str) {
        let mut guard = self.bg_sync_active.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(account_id);
    }

    pub(crate) fn should_run_full_reconcile(&self, account_id: &str, interval: Duration) -> bool {
        let guard = self
            .last_full_reconcile
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match guard.get(account_id) {
            Some(last) => last.elapsed() >= interval,
            None => true,
        }
    }

    pub(crate) fn record_full_reconcile(&self, account_id: &str) {
        let mut guard = self
            .last_full_reconcile
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.insert(account_id.to_string(), Instant::now());
    }

    pub(crate) fn apply_idle_state(
        &self,
        account_id: &str,
        state: &str,
        last_error: Option<String>,
    ) -> AccountConnectionStatus {
        let mut guard = self
            .account_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(account_id.to_string())
            .or_insert_with(|| AccountStatusEntry {
                base_state: "idle".to_string(),
                active_syncs: 0,
                last_sync_ts: None,
                idle_error: None,
                sync_error_state: None,
                sync_error: None,
            });
        entry.base_state = state.to_string();
        entry.idle_error = if matches!(state, "connected" | "polling" | "offline") {
            None
        } else {
            last_error
        };
        entry.snapshot(account_id)
    }

    pub(crate) fn set_account_idle_state(
        &self,
        app: &tauri::AppHandle,
        account_id: &str,
        state: &str,
        last_error: Option<String>,
    ) {
        if self.is_account_deleting(account_id) {
            return;
        }
        if state == "offline"
            && self
                .idle_handles
                .lock()
                .map(|g| !g.contains_key(account_id))
                .unwrap_or(false)
            && self
                .db_pool
                .get()
                .ok()
                .and_then(|s| s.get_account(account_id).ok())
                .flatten()
                .is_none()
        {
            return;
        }
        let snapshot = self.apply_idle_state(account_id, state, last_error);
        let _ = app.emit("account-status-changed", snapshot);
    }

    pub(crate) fn apply_begin_sync(&self, account_id: &str) -> AccountConnectionStatus {
        let mut guard = self
            .account_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(account_id.to_string())
            .or_insert_with(|| AccountStatusEntry {
                base_state: "idle".to_string(),
                active_syncs: 0,
                last_sync_ts: None,
                idle_error: None,
                sync_error_state: None,
                sync_error: None,
            });
        entry.active_syncs = entry.active_syncs.saturating_add(1);
        entry.snapshot(account_id)
    }

    pub(crate) fn begin_account_sync(&self, app: &tauri::AppHandle, account_id: &str) {
        if self.is_account_deleting(account_id) {
            return;
        }
        let snapshot = self.apply_begin_sync(account_id);
        let _ = app.emit("account-status-changed", snapshot);
    }

    pub(crate) fn apply_finish_sync(
        &self,
        account_id: &str,
        last_sync_ts: Option<i64>,
        error: Option<(&str, String)>,
    ) -> AccountConnectionStatus {
        let mut guard = self
            .account_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(account_id.to_string())
            .or_insert_with(|| AccountStatusEntry {
                base_state: "idle".to_string(),
                active_syncs: 0,
                last_sync_ts: None,
                idle_error: None,
                sync_error_state: None,
                sync_error: None,
            });
        entry.active_syncs = entry.active_syncs.saturating_sub(1);
        if let Some((err_state, err_msg)) = error {
            entry.sync_error_state = Some(err_state.to_string());
            entry.sync_error = Some(err_msg);
        } else {
            if let Some(ts) = last_sync_ts {
                entry.last_sync_ts = Some(ts);
            }
            entry.sync_error_state = None;
            entry.sync_error = None;
        }
        entry.snapshot(account_id)
    }

    pub(crate) fn finish_account_sync(
        &self,
        app: &tauri::AppHandle,
        account_id: &str,
        last_sync_ts: Option<i64>,
        error: Option<(&str, String)>,
    ) {
        if self.is_account_deleting(account_id) {
            let mut guard = self
                .account_statuses
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = guard.get_mut(account_id) {
                entry.active_syncs = entry.active_syncs.saturating_sub(1);
            }
            return;
        }
        let snapshot = self.apply_finish_sync(account_id, last_sync_ts, error);
        let _ = app.emit("account-status-changed", snapshot);
    }

    pub(crate) fn remove_account_status(&self, account_id: &str) {
        let mut guard = self
            .account_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.remove(account_id);
    }

    pub(crate) fn list_account_status_snapshots(&self) -> Vec<AccountConnectionStatus> {
        let guard = self
            .account_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .map(|(aid, entry)| entry.snapshot(aid))
            .collect()
    }

    pub(crate) fn account_sync_staleness_for_followup(
        &self,
        account_kind: rustyfox_core::model::AccountKind,
        account_id: &str,
        remind_at: i64,
        now_ts: i64,
    ) -> (bool, String) {
        if account_kind == rustyfox_core::model::AccountKind::LocalArchive {
            return (false, "local".to_string());
        }
        let guard = self
            .account_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.get(account_id) else {
            return (true, "offline".to_string());
        };
        let snap = entry.snapshot(account_id);
        let state = snap.state.clone();
        let failed_or_offline = matches!(state.as_str(), "offline" | "error" | "auth_error");
        let stale_sync = match snap.last_sync_ts {
            None => true,
            Some(ts) => ts < remind_at && now_ts.saturating_sub(ts) > 600,
        };
        (failed_or_offline || stale_sync, state)
    }

    /// Record an in-memory recent OTP code (max 3, deduplicated, never persisted to disk).
    pub(crate) fn record_recent_otp(&self, entry: RecentOtpEntry) -> bool {
        let mut guard = self.recent_otps.lock().unwrap_or_else(|e| e.into_inner());
        let prev = guard.clone();
        guard.retain(|item| !(item.message_id == entry.message_id && item.code == entry.code));
        guard.push_front(entry);
        while guard.len() > 3 {
            guard.pop_back();
        }
        *guard != prev
    }

    pub(crate) fn recent_otp_snapshots(&self) -> Vec<RecentOtpEntry> {
        self.recent_otps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    pub(crate) fn recent_otp_at(&self, index: usize) -> Option<RecentOtpEntry> {
        self.recent_otps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(index)
            .cloned()
    }

    pub(crate) fn approve_read_path(&self, path: &Path) -> Result<PathBuf, String> {
        let norm = normalize_external_path(path)?;
        let key = path_guard_key(&norm);
        if let Ok(mut guard) = self.approved_read_paths.lock() {
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert(key);
        }
        Ok(norm)
    }

    pub(crate) fn approve_write_path(&self, path: &Path) -> Result<PathBuf, String> {
        let norm = normalize_external_path(path)?;
        if is_forbidden_write_target(&norm, &self.data_dir, &self.policy_path) {
            return Err(self
                .tr(
                    "安全策略禁止写入 RustyFox 内部数据或策略目录",
                    "Security policy blocks writing inside RustyFox data or policy directory",
                )
                .to_string());
        }
        let key = path_guard_key(&norm);
        if let Ok(mut guard) = self.approved_write_paths.lock() {
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert(key);
        }
        Ok(norm)
    }

    pub(crate) fn take_approved_read_path(&self, raw: &str) -> Result<PathBuf, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(self
                .tr("读取路径不能为空", "Read path cannot be empty")
                .to_string());
        }
        let norm = normalize_external_path(Path::new(trimmed))?;
        let key = path_guard_key(&norm);
        let allowed = self
            .approved_read_paths
            .lock()
            .map(|mut g| g.remove(&key))
            .unwrap_or(false);
        if !allowed {
            return Err(self
                .tr(
                    "请先通过系统文件选择器选择要读取的路径",
                    "Select a file or folder via the system picker first",
                )
                .to_string());
        }
        Ok(norm)
    }

    pub(crate) fn take_approved_write_path(&self, raw: &str) -> Result<PathBuf, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(self
                .tr("保存路径不能为空", "Destination path cannot be empty")
                .to_string());
        }
        let norm = normalize_external_path(Path::new(trimmed))?;
        if is_forbidden_write_target(&norm, &self.data_dir, &self.policy_path) {
            return Err(self
                .tr(
                    "安全策略禁止写入 RustyFox 内部数据或策略目录",
                    "Security policy blocks writing inside RustyFox data or policy directory",
                )
                .to_string());
        }
        let key = path_guard_key(&norm);
        let allowed = self
            .approved_write_paths
            .lock()
            .map(|mut g| g.remove(&key))
            .unwrap_or(false);
        if !allowed {
            return Err(self
                .tr(
                    "请先通过系统保存对话框选择导出路径",
                    "Select a destination via the system save dialog first",
                )
                .to_string());
        }
        Ok(norm)
    }
}

pub(crate) fn normalize_external_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("路径不能为空".to_string());
    }
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Ok(canon);
    }
    // Canonicalize the deepest existing ancestor so symlinks / `..` segments are resolved even for new files.
    let mut suffix = Vec::new();
    let mut cur = path;
    loop {
        if cur.exists()
            && let Ok(mut base) = std::fs::canonicalize(cur)
        {
            for part in suffix.into_iter().rev() {
                base.push(part);
            }
            return Ok(base);
        }
        match (cur.file_name(), cur.parent()) {
            (Some(name), Some(parent)) if !parent.as_os_str().is_empty() => {
                suffix.push(name.to_os_string());
                cur = parent;
            }
            _ => return Ok(path.to_path_buf()),
        }
    }
}

pub(crate) fn path_guard_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    #[cfg(target_os = "windows")]
    {
        stripped.to_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        stripped.to_string()
    }
}

pub(crate) fn is_forbidden_write_target(target: &Path, data_dir: &Path, policy_path: &Path) -> bool {
    let target_norm = normalize_external_path(target).unwrap_or_else(|_| target.to_path_buf());
    let target_key = path_guard_key(&target_norm);
    let mut forbidden_roots = Vec::new();
    if let Ok(d) = normalize_external_path(data_dir) {
        forbidden_roots.push(path_guard_key(&d));
    }
    if let Ok(p) = normalize_external_path(policy_path) {
        forbidden_roots.push(path_guard_key(&p));
        if let Some(parent) = p.parent() {
            forbidden_roots.push(path_guard_key(parent));
        }
    }
    forbidden_roots.into_iter().any(|root| {
        !root.is_empty()
            && (target_key == root
                || target_key
                    .strip_prefix(&root)
                    .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/')))
    })
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct DataDirConflictInfo {
    pub(crate) active_path: String,
    pub(crate) alternate_path: String,
    pub(crate) persisted: bool,
    pub(crate) active_messages: u64,
    pub(crate) active_accounts: u64,
    pub(crate) alternate_messages: u64,
    pub(crate) alternate_accounts: u64,
}

impl From<&rustyfox_storage::DataDirConflict> for DataDirConflictInfo {
    fn from(c: &rustyfox_storage::DataDirConflict) -> Self {
        Self {
            active_path: c.chosen.to_string_lossy().to_string(),
            alternate_path: c.alternate.to_string_lossy().to_string(),
            persisted: c.persisted,
            active_messages: c.chosen_probe.messages_count,
            active_accounts: c.chosen_probe.accounts_count,
            alternate_messages: c.alternate_probe.messages_count,
            alternate_accounts: c.alternate_probe.accounts_count,
        }
    }
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct ShellStatus {
    pub(crate) app_name: &'static str,
    pub(crate) app_version: &'static str,
    pub(crate) arch: &'static str,
    pub(crate) demo_mode: bool,
    pub(crate) data_dir: String,
    #[specta(optional)]
    pub(crate) data_dir_conflict: Option<DataDirConflictInfo>,
    pub(crate) mica_applied: bool,
    pub(crate) mica_status: String,
    pub(crate) decorum_status: String,
    pub(crate) mcp_endpoint: String,
    pub(crate) mcp_running: bool,
    pub(crate) mcp_mode: String,
    pub(crate) policy_path: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct UpdateCheckResult {
    pub(crate) current_version: String,
    pub(crate) available: bool,
    pub(crate) version: Option<String>,
    pub(crate) date: Option<String>,
    pub(crate) notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct UpdateProgressEvent {
    pub(crate) stage: &'static str,
    pub(crate) downloaded: u64,
    pub(crate) total: Option<u64>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum CalendarInviteCardState {
    Ready {
        event: Box<rustyfox_core::calendar::CalendarEvent>,
        blocked_auth_failed: bool,
        blocked_junk_folder: bool,
    },
    PendingFetch {
        part_index: usize,
        filename: String,
    },
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct ThreadItem {
    pub(crate) header: MessageHeader,
    pub(crate) text_body: String,
    pub(crate) sanitized_html: Option<String>,
    pub(crate) attachments: Vec<AttachmentMeta>,
    pub(crate) body_loaded: bool,
    pub(crate) reply_to: Option<String>,
    pub(crate) warnings: Vec<rustyfox_core::sender_warnings::MessageWarning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) calendar_invite: Option<CalendarInviteCardState>,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct RenderedMessage {
    pub(crate) header: MessageHeader,
    pub(crate) text_body: String,
    pub(crate) sanitized_html: Option<String>,
    pub(crate) attachments: Vec<AttachmentMeta>,
    pub(crate) labels: Vec<Label>,
    pub(crate) thread: Vec<ThreadItem>,
    pub(crate) reply_to: Option<String>,
    pub(crate) one_click_unsubscribe_url: Option<String>,
    pub(crate) auth_info: Option<DetectedAuthInfo>,
    pub(crate) warnings: Vec<rustyfox_core::sender_warnings::MessageWarning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) calendar_invite: Option<CalendarInviteCardState>,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct MessageListPage {
    pub(crate) items: Vec<MessageHeader>,
    pub(crate) threads: Vec<ThreadSummary>,
    pub(crate) total: usize,
    pub(crate) offset: usize,
    pub(crate) has_more: bool,
    /// Structured warnings from parsing the user's search query (empty when valid or no query).
    pub(crate) warnings: Vec<SearchWarning>,
    /// Per-message hit excerpts & match locations for the current page (single-message mode).
    pub(crate) match_contexts: HashMap<String, SearchMatchContext>,
    /// Per-thread hit excerpts & match locations for the current page (conversation mode).
    pub(crate) thread_match_contexts: HashMap<String, SearchMatchContext>,
    /// Local index completeness metadata for the active search scope (populated when query is non-empty).
    pub(crate) local_coverage: Option<SearchLocalCoverage>,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct AttachmentPreviewPayload {
    pub(crate) filename: String,
    pub(crate) content_type: String,
    pub(crate) size_bytes: u64,
    /// "image" | "pdf" | "text" | "unsupported"
    pub(crate) kind: &'static str,
    pub(crate) data_uri: Option<String>,
    pub(crate) text_content: Option<String>,
    pub(crate) message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub(crate) struct RestoreFolderItem {
    pub(crate) message_id: String,
    pub(crate) folder_id: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct BulkQueryActionResult {
    pub(crate) affected: usize,
    pub(crate) moved_items: Vec<RestoreFolderItem>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct AddImapAccountInput {
    pub(crate) email: String,
    pub(crate) display_name: String,
    pub(crate) password: String,
    #[serde(default)]
    pub(crate) username: Option<String>,
    pub(crate) imap_host: Option<String>,
    pub(crate) imap_port: Option<u16>,
    pub(crate) imap_tls: Option<String>,
    pub(crate) smtp_host: Option<String>,
    pub(crate) smtp_port: Option<u16>,
    pub(crate) smtp_tls: Option<String>,
    pub(crate) send_imap_id: Option<bool>,
    pub(crate) auto_append_sent: Option<bool>,
    #[serde(default)]
    pub(crate) sync_policy: Option<AccountSyncPolicy>,
    #[serde(default)]
    pub(crate) confirm_cross_domain_hosts: bool,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct TestImapConnectionInput {
    pub(crate) account_id: Option<String>,
    pub(crate) email: String,
    #[serde(default)]
    pub(crate) username: Option<String>,
    pub(crate) password: Option<String>,
    pub(crate) imap_host: Option<String>,
    pub(crate) imap_port: Option<u16>,
    pub(crate) imap_tls: Option<String>,
    pub(crate) send_imap_id: Option<bool>,
    pub(crate) smtp_host: Option<String>,
    pub(crate) smtp_port: Option<u16>,
    pub(crate) smtp_tls: Option<String>,
    pub(crate) try_smtp_fallback: Option<bool>,
    #[serde(default)]
    pub(crate) confirm_cross_domain_hosts: bool,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct ImapConnectionTestResult {
    pub(crate) ok: bool,
    pub(crate) idle_supported: bool,
    pub(crate) id_handshake_sent: bool,
    pub(crate) folder_count: usize,
    pub(crate) capabilities: Vec<String>,
    pub(crate) sample_folders: Vec<String>,
    pub(crate) smtp_tested: bool,
    pub(crate) smtp_ok: bool,
    pub(crate) smtp_error: Option<String>,
    pub(crate) resolved_smtp_port: Option<u16>,
    pub(crate) resolved_smtp_tls: Option<rustyfox_core::model::TlsMode>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct UpdateImapAccountInput {
    pub(crate) id: String,
    pub(crate) display_name: String,
    #[serde(default)]
    pub(crate) username: Option<String>,
    pub(crate) password: Option<String>,
    pub(crate) imap_host: Option<String>,
    pub(crate) imap_port: Option<u16>,
    pub(crate) imap_tls: Option<String>,
    pub(crate) smtp_host: Option<String>,
    pub(crate) smtp_port: Option<u16>,
    pub(crate) smtp_tls: Option<String>,
    pub(crate) send_imap_id: Option<bool>,
    pub(crate) auto_append_sent: Option<bool>,
    #[serde(default)]
    pub(crate) sync_policy: Option<AccountSyncPolicy>,
    #[serde(default)]
    pub(crate) confirm_cross_domain_hosts: bool,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct DraftAttachmentInput {
    pub(crate) id: Option<String>,
    pub(crate) filename: String,
    pub(crate) content_type: Option<String>,
    pub(crate) base64: Option<String>,
    pub(crate) source_message_id: Option<String>,
    pub(crate) source_part_index: Option<usize>,
    pub(crate) draft_attachment_id: Option<String>,
    pub(crate) content_id: Option<String>,
    pub(crate) is_inline: Option<bool>,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct DraftAttachmentView {
    pub(crate) id: String,
    pub(crate) draft_id: String,
    pub(crate) filename: String,
    pub(crate) content_type: String,
    pub(crate) size_bytes: u64,
    pub(crate) content_id: Option<String>,
    pub(crate) is_inline: bool,
    pub(crate) data_uri: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct DraftInput {
    pub(crate) id: Option<String>,
    pub(crate) account_id: String,
    pub(crate) to_addrs: String,
    pub(crate) cc_addrs: Option<String>,
    pub(crate) bcc_addrs: Option<String>,
    pub(crate) subject: String,
    pub(crate) html_body: Option<String>,
    pub(crate) text_body: String,
    pub(crate) in_reply_to: Option<String>,
    pub(crate) attachments: Option<Vec<DraftAttachmentInput>>,
    #[serde(default)]
    pub(crate) followup_delay_secs: Option<i64>,
    #[serde(default)]
    pub(crate) followup_remind_at: Option<i64>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct SendAttachmentInput {
    pub(crate) filename: String,
    pub(crate) content_type: Option<String>,
    pub(crate) base64: Option<String>,
    pub(crate) source_message_id: Option<String>,
    pub(crate) source_part_index: Option<usize>,
    pub(crate) draft_attachment_id: Option<String>,
    pub(crate) content_id: Option<String>,
    pub(crate) is_inline: Option<bool>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct SignatureInput {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) account_id: Option<String>,
    pub(crate) html_body: String,
    pub(crate) text_body: String,
    pub(crate) is_default_new: Option<bool>,
    pub(crate) is_default_reply: Option<bool>,
    #[serde(default)]
    pub(crate) include_separator: Option<bool>,
    #[serde(default)]
    pub(crate) sanitize_strict: Option<bool>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct ContactInput {
    pub(crate) id: Option<String>,
    pub(crate) display_name: String,
    pub(crate) email: String,
    pub(crate) group_name: Option<String>,
    pub(crate) notes: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct VcardImportResult {
    pub(crate) imported: usize,
    pub(crate) updated: usize,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct SendEmailInput {
    pub(crate) account_id: String,
    pub(crate) to: Vec<String>,
    pub(crate) cc: Option<Vec<String>>,
    pub(crate) bcc: Option<Vec<String>>,
    pub(crate) subject: String,
    pub(crate) text_body: String,
    pub(crate) html_body: Option<String>,
    pub(crate) in_reply_to: Option<String>,
    pub(crate) references: Option<Vec<String>>,
    pub(crate) attachments: Option<Vec<SendAttachmentInput>>,
    pub(crate) draft_id: Option<String>,
    #[serde(default)]
    pub(crate) followup_delay_secs: Option<i64>,
    #[serde(default)]
    pub(crate) followup_remind_at: Option<i64>,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct SendEmailOutput {
    pub(crate) message_id: String,
    pub(crate) eml_rel_path: String,
    pub(crate) mode: &'static str,
    pub(crate) warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct ScheduledSendOutput {
    pub(crate) outbox_id: String,
    pub(crate) not_before: i64,
    pub(crate) mode: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct OutboxSendEvent {
    pub(crate) outbox_id: String,
    pub(crate) schedule_kind: String,
    pub(crate) status: String,
    pub(crate) message_id: Option<String>,
    pub(crate) eml_rel_path: Option<String>,
    pub(crate) mode: String,
    pub(crate) warning: Option<String>,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub(crate) struct FollowupReminderView {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) rfc_message_id: String,
    pub(crate) message_id: Option<String>,
    pub(crate) subject: String,
    pub(crate) to_addrs: String,
    pub(crate) sent_at: i64,
    pub(crate) remind_at: i64,
    pub(crate) status: rustyfox_storage::FollowupStatus,
    pub(crate) notified_at: Option<i64>,
    pub(crate) replied_msg_id: Option<String>,
    pub(crate) replied_at: Option<i64>,
    pub(crate) sync_stale: bool,
    pub(crate) sync_state: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FollowupDueEvent {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) subject: String,
    pub(crate) to_addrs: String,
    pub(crate) remind_at: i64,
    pub(crate) sync_stale: bool,
}

#[derive(Debug, Serialize, specta::Type)]
pub(crate) struct McpSettingsSnapshot {
    pub(crate) policy: McpPolicy,
    pub(crate) bearer_token: String,
    pub(crate) token_warning: Option<String>,
    pub(crate) endpoint: String,
    pub(crate) running: bool,
    pub(crate) mode_badge: String,
    pub(crate) policy_path: String,
    pub(crate) stdio_config_json: String,
    pub(crate) mcp_client_configs: Vec<rustyfox_mcp_core::McpClientConfigSnippet>,
    #[specta(optional)]
    pub(crate) data_dir_conflict: Option<DataDirConflictInfo>,
}

#[derive(Debug, Deserialize, specta::Type)]
pub(crate) struct FilterRuleInput {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) priority: Option<i32>,
    pub(crate) match_mode: FilterMatchMode,
    pub(crate) account_id: Option<String>,
    pub(crate) conditions: Vec<FilterCondition>,
    pub(crate) actions: Vec<FilterAction>,
    pub(crate) stop_processing: bool,
}

pub(crate) const DEMO_MARKER_FILE: &str = ".rustyfox-demo";

pub(crate) fn resolve_data_dir_with_conflict(
    demo_mode: bool,
    custom_data_dir: Option<&str>,
    local_appdata: Option<&str>,
) -> (PathBuf, Option<DataDirConflictInfo>) {
    // Demo mode MUST ignore RUSTYFOX_DATA_DIR so a stray env var never points seed_demo_data at real mail.
    if demo_mode {
        return (std::env::temp_dir().join("rustyfox-demo-data"), None);
    }
    let res = rustyfox_storage::resolve_and_persist_data_dir_with(custom_data_dir, local_appdata);
    if let Some(ref warn) = res.warning {
        eprintln!("[rustyfox-desktop] {warn}");
    }
    let conflict = res.conflict.as_ref().map(DataDirConflictInfo::from);
    (res.path, conflict)
}

#[cfg(test)]
pub(crate) fn resolve_data_dir(
    demo_mode: bool,
    custom_data_dir: Option<&str>,
    local_appdata: Option<&str>,
) -> PathBuf {
    resolve_data_dir_with_conflict(demo_mode, custom_data_dir, local_appdata).0
}

pub(crate) fn default_data_dir_with_conflict(
    demo_mode: bool,
) -> (PathBuf, Option<DataDirConflictInfo>) {
    let custom = std::env::var("RUSTYFOX_DATA_DIR").ok();
    let local = std::env::var("LOCALAPPDATA").ok();
    resolve_data_dir_with_conflict(demo_mode, custom.as_deref(), local.as_deref())
}

pub(crate) fn prepare_demo_dir(data_dir: &Path) -> Result<(), String> {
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

pub(crate) fn resolve_bearer_token_with<FGet, FSet>(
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

pub(crate) fn load_or_create_bearer_token() -> (String, Option<String>) {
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
