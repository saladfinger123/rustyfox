use std::collections::{HashMap, HashSet};

use async_imap::Session;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{NaiveDate, TimeZone, Utc};
use rustyfox_core::{
    eml::{
        ParseEmlParams, parse_eml_bytes_with_imap_host, parse_header_only_bytes_with_imap_host,
        strip_html_tags_for_text,
    },
    html::resolve_cid_images,
    mime::decode_bytes_with_charset,
    model::{
        Account, AccountKind, AccountSyncPolicy, AttachmentMeta, DivergenceKind, Folder,
        FolderRole, MessageDetail, MessageSyncState, ResetRoleOverride, RetentionPolicy,
        SyncDownloadScope, SyncTimeWindow,
    },
};
use rustyfox_storage::{
    EmlStore, FolderSyncSnapshot, ListedServerFolder, RolledBackMoveOp, StorageStore,
    eml_store::hex_sha256, evaluate_mass_disappearance_trigger,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use uuid::Uuid;

use crate::{
    bodystructure::{
        MimePartSpec, decode_transfer_encoding, parse_bodystructure, section_str_to_path,
    },
    imap::{
        IMAP_BODY_IDLE_TIMEOUT, IMAP_STREAM_IDLE_TIMEOUT, IMAP_STREAM_MAX_TOTAL, ImapError,
        collect_stream_with_idle_timeout_cancellable, connect_imap_tls,
        flush_pending_imap_ops_on_session_cancellable, format_uid_set, has_cap,
        login_and_prepare_session, logout_with_timeout, map_imap_err, parse_imap_list_names,
        query_personal_namespace_on_session, with_imap_timeout,
    },
};

const SYNC_BATCH_SIZE: usize = 16;
const FULL_RECONCILE_INTERVAL_SECS: i64 = 6 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    Full,
    ManualFull,
    IncrementalInbox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PreSyncStatus {
    exists: u32,
    uid_next: u32,
    uid_validity: u32,
    unseen: u32,
    highest_modseq: Option<u64>,
}

fn server_supports_condstore(caps: &[String]) -> bool {
    caps.iter()
        .any(|c| c.eq_ignore_ascii_case("CONDSTORE") || c.eq_ignore_ascii_case("QRESYNC"))
}

fn compute_sync_policy_fingerprint(policy: &AccountSyncPolicy, max_per_folder: usize) -> String {
    format!(
        "{:?}|{}|{:?}|{}|{}|{}",
        policy.time_window,
        policy.since_date.as_deref().unwrap_or(""),
        policy.download_scope,
        policy.max_auto_download_mb,
        policy.download_inline_images_kb,
        max_per_folder
    )
}

fn pre_sync_status_matches_snapshot(
    folder: &Folder,
    snap: &FolderSyncSnapshot,
    st: &PreSyncStatus,
    condstore_supported: bool,
) -> bool {
    if folder.uid_validity != Some(st.uid_validity) {
        return false;
    }
    if snap.status_messages != Some(st.exists)
        || snap.status_uidnext != Some(st.uid_next)
        || snap.status_unseen != Some(st.unseen)
    {
        return false;
    }
    if condstore_supported {
        matches!((snap.highest_modseq, st.highest_modseq), (Some(a), Some(b)) if a > 0 && a == b)
    } else {
        true
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct SyncSummary {
    pub account_id: String,
    pub folders_synced: usize,
    pub messages_fetched: usize,
    pub filters_matched: usize,
    #[serde(default)]
    pub newly_fetched_inbox_ids: Vec<String>,
    #[serde(default)]
    pub auto_created_folders: Vec<String>,
    #[serde(default)]
    pub rolled_back_moves: Vec<RolledBackMoveOp>,
    #[serde(default)]
    pub merged_ghost_folders: usize,
    #[serde(default)]
    pub reset_role_overrides: Vec<ResetRoleOverride>,
    #[serde(default)]
    pub diverged_folder_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct SyncProgressEvent {
    pub account_id: String,
    /// "connecting" | "listing" | "syncing_folder" | "fetching" | "done" | "error"
    pub stage: String,
    pub folder_name: Option<String>,
    pub folder_index: usize,
    pub folder_total: usize,
    pub fetched: usize,
    pub total: usize,
    pub host: Option<String>,
    pub detail: Option<String>,
}

pub type SyncProgressCallback<'a> = &'a (dyn Fn(SyncProgressEvent) + Sync);

fn emit_progress(cb: Option<SyncProgressCallback<'_>>, event: SyncProgressEvent) {
    if let Some(f) = cb {
        f(event);
    }
}

fn flags_to_bools<'a>(flags: impl Iterator<Item = async_imap::types::Flag<'a>>) -> (bool, bool) {
    let mut is_read = false;
    let mut is_starred = false;
    for flag in flags {
        match flag {
            async_imap::types::Flag::Seen => is_read = true,
            async_imap::types::Flag::Flagged => is_starred = true,
            _ => {}
        }
    }
    (is_read, is_starred)
}

const IMAP_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn compute_window_cutoff(window: SyncTimeWindow, since_date: Option<&str>, now_ts: i64) -> Option<i64> {
    match window {
        SyncTimeWindow::All | SyncTimeWindow::NewOnly => None,
        SyncTimeWindow::Days7 => Some(now_ts - 7 * 86_400),
        SyncTimeWindow::Days30 => Some(now_ts - 30 * 86_400),
        SyncTimeWindow::Days90 => Some(now_ts - 90 * 86_400),
        SyncTimeWindow::Days180 => Some(now_ts - 180 * 86_400),
        SyncTimeWindow::Days365 => Some(now_ts - 365 * 86_400),
        SyncTimeWindow::SinceDate => since_date
            .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|dt| Utc.from_utc_datetime(&dt).timestamp()),
    }
}

fn format_imap_date_utc(ts: i64) -> String {
    let dt = Utc.timestamp_opt(ts, 0).single().unwrap_or_else(Utc::now);
    let date = dt.date_naive();
    let month_idx = chrono::Datelike::month0(&date) as usize;
    let mon = IMAP_MONTHS.get(month_idx).copied().unwrap_or("Jan");
    format!("{:02}-{}-{:04}", chrono::Datelike::day(&date), mon, chrono::Datelike::year(&date))
}

fn is_folder_excluded(policy: &AccountSyncPolicy, folder: &Folder) -> bool {
    if !policy.sync_junk_and_trash
        && matches!(folder.role, FolderRole::Junk | FolderRole::Trash)
    {
        return true;
    }
    policy.excluded_folders.iter().any(|ex| {
        let trimmed = ex.trim();
        !trimmed.is_empty()
            && (trimmed.eq_ignore_ascii_case(&folder.imap_name)
                || trimmed.eq_ignore_ascii_case(&folder.display_name))
    })
}

async fn resolve_remote_max_uid<T>(
    session: &mut Session<T>,
    uid_next: Option<u32>,
    exists: u32,
    cancel: &mut SyncCancelReceiver,
) -> Result<u32, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    if let Some(next) = uid_next
        && next > 1
    {
        return Ok(next - 1);
    }
    if exists == 0 {
        return Ok(0);
    }
    let items: Vec<_> = {
        let stream = cancel
            .run(with_imap_timeout("IMAP UID MAX", async {
                session
                    .uid_fetch("1:*", "(UID)")
                    .await
                    .map_err(|e| map_imap_err("UID MAX fetch failed", e))
            }))
            .await?;
        collect_stream_with_idle_timeout_cancellable(
            "IMAP UID MAX",
            stream,
            IMAP_STREAM_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
            cancel,
        )
        .await?
    };
    Ok(items.into_iter().filter_map(|f| f.uid).max().unwrap_or(0))
}

async fn search_window_uids<T>(
    session: &mut Session<T>,
    imap_name: &str,
    cutoff_ts: i64,
    mailbox_exists: u32,
    cancel: &mut SyncCancelReceiver,
) -> Result<HashSet<u32>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    if mailbox_exists == 0 {
        return Ok(HashSet::new());
    }
    // Subtract 1 day timezone slack because IMAP SINCE compares calendar dates ignoring time-of-day.
    let since_str = format_imap_date_utc(cutoff_ts.saturating_sub(86_400));
    let query = format!("SINCE {since_str}");
    match cancel
        .run(with_imap_timeout("IMAP UID SEARCH SINCE", async {
            session
                .uid_search(&query)
                .await
                .map_err(|e| map_imap_err(&format!("UID SEARCH {query} failed for '{imap_name}'"), e))
        }))
        .await
    {
        Ok(uids) => return Ok(uids),
        Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
        // Never reuse a timed-out or broken TCP stream: the IMAP protocol framing is desynchronized.
        Err(e) if e.is_transient_network() => return Err(e),
        Err(_) => {}
    }

    // Fallback for IMAP servers without working SEARCH SINCE: inspect INTERNALDATE locally.
    let items: Vec<_> = {
        let stream = cancel
            .run(with_imap_timeout("IMAP UID INTERNALDATE", async {
                session
                    .uid_fetch("1:*", "(UID INTERNALDATE)")
                    .await
                    .map_err(|e| map_imap_err("UID INTERNALDATE fetch failed", e))
            }))
            .await?;
        collect_stream_with_idle_timeout_cancellable(
            "IMAP UID INTERNALDATE",
            stream,
            IMAP_STREAM_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
            cancel,
        )
        .await?
    };
    let floor_ts = cutoff_ts.saturating_sub(86_400);
    let mut matched = HashSet::new();
    for item in items {
        let Some(uid) = item.uid else { continue };
        let keep = item
            .internal_date()
            .map(|dt| dt.timestamp() >= floor_ts)
            .unwrap_or(true);
        if keep {
            matched.insert(uid);
        }
    }
    Ok(matched)
}

/// Perform full two-phase IMAP UID sync across all folders for an online IMAP account
/// respecting the account's persisted `AccountSyncPolicy`.
pub async fn sync_account_imap(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
) -> Result<SyncSummary, ImapError> {
    sync_account_imap_with_mode(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        SyncMode::Full,
    )
    .await
}

pub async fn sync_account_imap_with_mode(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
) -> Result<SyncSummary, ImapError> {
    let policy = store
        .get_account_sync_policy(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    sync_account_imap_with_policy(store, eml_store, account, password, max_per_folder, mode, &policy)
        .await
}

fn is_bodystructure_parse_error(err: &ImapError) -> bool {
    match err {
        ImapError::Io(io) => {
            let msg = io.to_string();
            msg.contains("BODYSTRUCTURE") && msg.contains("during parsing of")
        }
        ImapError::Protocol(msg) => {
            msg.contains("BODYSTRUCTURE") && msg.contains("during parsing of")
        }
        _ => false,
    }
}

fn is_bodystructure_missing_or_empty(err: &ImapError) -> bool {
    match err {
        ImapError::Protocol(msg) => {
            msg.contains("missing BODYSTRUCTURE on server")
                || msg.contains("returned no body sections")
        }
        _ => false,
    }
}

fn parse_mime_transfer_encoding(raw_mime_hdr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw_mime_hdr);
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-transfer-encoding")
        {
            let enc = v.trim();
            if !enc.is_empty() {
                return Some(enc.to_string());
            }
        }
    }
    None
}

enum FolderStepError {
    BodystructureParse(ImapError),
    Other(ImapError),
}

impl From<ImapError> for FolderStepError {
    fn from(err: ImapError) -> Self {
        if is_bodystructure_parse_error(&err) {
            Self::BodystructureParse(err)
        } else {
            Self::Other(err)
        }
    }
}

trait ImapReconnector<T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug> {
    async fn reconnect(&mut self) -> Result<(Session<T>, Vec<String>), ImapError>;
}

struct TlsAccountReconnector<'a> {
    account: &'a Account,
    password: &'a str,
}

impl ImapReconnector<crate::imap::TlsImapStream> for TlsAccountReconnector<'_> {
    async fn reconnect(&mut self) -> Result<(Session<crate::imap::TlsImapStream>, Vec<String>), ImapError> {
        let client = connect_imap_tls(self.account).await?;
        login_and_prepare_session(
            client,
            &self.account.username,
            self.password,
            self.account.send_imap_id,
        )
        .await
    }
}

struct NoReconnect;

impl<T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug> ImapReconnector<T> for NoReconnect {
    async fn reconnect(&mut self) -> Result<(Session<T>, Vec<String>), ImapError> {
        Err(ImapError::Protocol("IMAP reconnect unavailable".into()))
    }
}

const BS_FALLBACK_AUTO_HYDRATE_CAP_BYTES: u64 = 25 * 1024 * 1024;
const MAX_FOLDER_RECONNECTS: usize = 3;

pub async fn sync_account_imap_with_policy(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
    policy: &AccountSyncPolicy,
) -> Result<SyncSummary, ImapError> {
    let mut never = SyncCancelReceiver::never();
    sync_account_imap_with_policy_and_progress(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        mode,
        policy,
        None,
        &mut never,
    )
    .await
}

pub async fn sync_account_imap_with_cancel(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
    mut cancel: SyncCancelReceiver,
) -> Result<SyncSummary, ImapError> {
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let policy = store
        .get_account_sync_policy(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    sync_account_imap_with_policy_and_progress(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        mode,
        &policy,
        None,
        &mut cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sync_account_imap_with_progress(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
    on_progress: Option<SyncProgressCallback<'_>>,
) -> Result<SyncSummary, ImapError> {
    sync_account_imap_with_progress_and_cancel(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        mode,
        on_progress,
        SyncCancelReceiver::never(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sync_account_imap_with_progress_and_cancel(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
    on_progress: Option<SyncProgressCallback<'_>>,
    mut cancel: SyncCancelReceiver,
) -> Result<SyncSummary, ImapError> {
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let policy = store
        .get_account_sync_policy(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    sync_account_imap_with_policy_and_progress(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        mode,
        &policy,
        on_progress,
        &mut cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn sync_account_imap_with_policy_and_progress(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
    policy: &AccountSyncPolicy,
    on_progress: Option<SyncProgressCallback<'_>>,
    cancel: &mut SyncCancelReceiver,
) -> Result<SyncSummary, ImapError> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        if account.kind != AccountKind::Imap {
            return Ok(SyncSummary {
                account_id: account.id.clone(),
                ..SyncSummary::default()
            });
        }

        emit_progress(
            on_progress,
            SyncProgressEvent {
                account_id: account.id.clone(),
                stage: "connecting".to_string(),
                host: Some(account.imap_host.clone()),
                ..SyncProgressEvent::default()
            },
        );
        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, mut caps) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let mut reconnector = TlsAccountReconnector { account, password };
        let res = sync_session_imap_with_target(
            store,
            eml_store,
            account,
            &mut session,
            &mut caps,
            max_per_folder,
            mode,
            policy,
            None,
            Some(&mut reconnector),
            on_progress,
            cancel,
        )
        .await;
        if !cancel.is_cancelled() && !matches!(res, Err(ImapError::Cancelled)) {
            logout_with_timeout(&mut session).await;
        }
        res
    })
    .await
}

/// Sync one or more explicitly selected folders belonging to `account`, bypassing exclusion lists.
pub async fn sync_folders_imap(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    folder_ids: &[String],
) -> Result<SyncSummary, ImapError> {
    sync_folders_imap_with_progress_and_cancel(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        folder_ids,
        None,
        SyncCancelReceiver::never(),
    )
    .await
}

/// Sync explicitly selected folders belonging to `account`, emitting progress updates if provided.
pub async fn sync_folders_imap_with_progress(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    folder_ids: &[String],
    on_progress: Option<SyncProgressCallback<'_>>,
) -> Result<SyncSummary, ImapError> {
    sync_folders_imap_with_progress_and_cancel(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        folder_ids,
        on_progress,
        SyncCancelReceiver::never(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sync_folders_imap_with_progress_and_cancel(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    folder_ids: &[String],
    on_progress: Option<SyncProgressCallback<'_>>,
    mut cancel: SyncCancelReceiver,
) -> Result<SyncSummary, ImapError> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        if account.kind != AccountKind::Imap || folder_ids.is_empty() {
            return Ok(SyncSummary {
                account_id: account.id.clone(),
                ..SyncSummary::default()
            });
        }
        let valid_ids: Vec<String> = {
            let mut out = Vec::with_capacity(folder_ids.len());
            let mut seen = HashSet::new();
            for fid in folder_ids {
                if !seen.insert(fid.as_str()) {
                    continue;
                }
                if let Some(folder) = store
                    .get_folder(fid)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                    && folder.account_id == account.id
                {
                    out.push(folder.id);
                }
            }
            out
        };
        if valid_ids.is_empty() {
            return Ok(SyncSummary {
                account_id: account.id.clone(),
                ..SyncSummary::default()
            });
        }
        let policy = store
            .get_account_sync_policy(&account.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        emit_progress(
            on_progress,
            SyncProgressEvent {
                account_id: account.id.clone(),
                stage: "connecting".to_string(),
                host: Some(account.imap_host.clone()),
                ..SyncProgressEvent::default()
            },
        );
        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, mut caps) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let mut reconnector = TlsAccountReconnector { account, password };
        let res = sync_session_imap_with_target(
            store,
            eml_store,
            account,
            &mut session,
            &mut caps,
            max_per_folder,
            SyncMode::Full,
            &policy,
            Some(&valid_ids),
            Some(&mut reconnector),
            on_progress,
            &mut cancel,
        )
        .await;
        if !cancel.is_cancelled() && !matches!(res, Err(ImapError::Cancelled)) {
            logout_with_timeout(&mut session).await;
        }
        res
    })
    .await
}

pub async fn sync_session_imap<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    max_per_folder: usize,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    sync_session_imap_with_mode(
        store,
        eml_store,
        account,
        session,
        caps,
        max_per_folder,
        SyncMode::Full,
    )
    .await
}

pub async fn sync_session_imap_with_mode<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    max_per_folder: usize,
    mode: SyncMode,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let policy = store
        .get_account_sync_policy(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    sync_session_imap_with_policy(
        store,
        eml_store,
        account,
        session,
        caps,
        max_per_folder,
        mode,
        &policy,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sync_session_imap_with_policy<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    max_per_folder: usize,
    mode: SyncMode,
    policy: &AccountSyncPolicy,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    sync_session_imap_with_cancel(
        store,
        eml_store,
        account,
        session,
        caps,
        max_per_folder,
        mode,
        policy,
        SyncCancelReceiver::never(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sync_session_imap_with_cancel<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    max_per_folder: usize,
    mode: SyncMode,
    policy: &AccountSyncPolicy,
    mut cancel: SyncCancelReceiver,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut caps_owned = caps.to_vec();
    sync_session_imap_with_target::<T, NoReconnect>(
        store,
        eml_store,
        account,
        session,
        &mut caps_owned,
        max_per_folder,
        mode,
        policy,
        None,
        None,
        None,
        &mut cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn sync_session_imap_with_target<T, R>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &mut Vec<String>,
    max_per_folder: usize,
    mode: SyncMode,
    policy: &AccountSyncPolicy,
    target_folder_ids: Option<&[String]>,
    mut reconnector: Option<&mut R>,
    on_progress: Option<SyncProgressCallback<'_>>,
    cancel: &mut SyncCancelReceiver,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }

    let explicit_targets = target_folder_ids.is_some();
    let is_full_list_sync =
        !explicit_targets && matches!(mode, SyncMode::Full | SyncMode::ManualFull);

    let mut merged_ghost_folders = 0usize;
    let mut reset_role_overrides: Vec<ResetRoleOverride> = Vec::new();
    let mut folders_to_sync: Vec<Folder> = if is_full_list_sync {
        let queried_ns = if has_cap(caps, "NAMESPACE") {
            match cancel.run(query_personal_namespace_on_session(session)).await {
                Ok(ns) => ns,
                Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                Err(e) if e.is_transient_network() => return Err(e),
                Err(e) => {
                    eprintln!(
                        "[sync] NAMESPACE query failed for {}, falling back to LIST inference: {e}",
                        account.id
                    );
                    None
                }
            }
        } else {
            None
        };

        emit_progress(
            on_progress,
            SyncProgressEvent {
                account_id: account.id.clone(),
                stage: "listing".to_string(),
                host: Some(account.imap_host.clone()),
                ..SyncProgressEvent::default()
            },
        );
        let raw_folders: Vec<_> = {
            let stream = cancel
                .run(with_imap_timeout("IMAP LIST", async {
                    session
                        .list(Some(""), Some("*"))
                        .await
                        .map_err(|e| map_imap_err("LIST failed", e))
                }))
                .await?;
            collect_stream_with_idle_timeout_cancellable(
                "IMAP LIST",
                stream,
                IMAP_STREAM_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
                cancel,
            )
            .await?
        };
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }

        let (discovered_folders, list_delimiter, inferred_ns_prefix) =
            parse_imap_list_names(raw_folders);
        let (detected_delimiter, detected_ns_prefix) = match queried_ns {
            Some(ns) => (ns.delimiter.or(list_delimiter), Some(ns.prefix)),
            None => (list_delimiter, inferred_ns_prefix),
        };
        let mut resolved = Vec::with_capacity(discovered_folders.len());
        let mut listed_for_reconcile = Vec::with_capacity(discovered_folders.len());
        let mut listed_imap_names = Vec::with_capacity(discovered_folders.len());
        for item in &discovered_folders {
            let folder = store
                .get_or_create_folder_with_display(
                    &account.id,
                    &item.imap_name,
                    &item.display_name,
                    item.role,
                )
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            let _ = store.set_folder_special_use(&folder.id, item.from_special_use);
            resolved.push(folder);
            listed_imap_names.push(item.imap_name.clone());
            listed_for_reconcile.push(ListedServerFolder {
                imap_name: item.imap_name.clone(),
                display_name: item.display_name.clone(),
                role: item.role,
                from_special_use: item.from_special_use,
                is_all_mail: item.is_all_mail,
            });
        }
        if let Some(ref delim) = detected_delimiter {
            let _ = store.set_account_imap_delimiter(&account.id, delim);
        }
        if let Some(ref ns_prefix) = detected_ns_prefix {
            let _ = store.set_account_imap_namespace_prefix(&account.id, ns_prefix);
        }

        // A3: Reconcile legacy hardcoded ghost folders only after a full LIST succeeds,
        // before flushing pending ops so retargeted ops write directly to real server folders.
        match store.reconcile_legacy_ghost_folders(&account.id, &listed_for_reconcile) {
            Ok(rep) => {
                merged_ghost_folders = rep.merged.len();
            }
            Err(err) => {
                eprintln!(
                    "[sync] legacy ghost folder reconciliation warning for {}: {err}",
                    account.id
                );
            }
        }
        // R9: Remove previously synced empty local folders that vanished from a complete full LIST
        // when they have zero messages, zero pending ops, zero divergences, and zero references.
        if !discovered_folders.is_empty()
            && let Err(err) =
                store.prune_empty_vanished_synced_folders(&account.id, &listed_imap_names)
        {
            eprintln!(
                "[sync] vanished empty folder prune warning for {}: {err}",
                account.id
            );
        }

        // A4.1: Revert any manual special-folder override whose folder vanished from the server.
        match store.clear_missing_folder_role_overrides(&account.id, &listed_imap_names) {
            Ok(reset) => {
                reset_role_overrides = reset;
            }
            Err(err) => {
                eprintln!(
                    "[sync] role override reconciliation warning for {}: {err}",
                    account.id
                );
            }
        }

        // B1: Folder-vanished protection & auto-recovery (strictly after a complete non-empty full LIST).
        if !discovered_folders.is_empty() {
            let listed_set: HashSet<&str> = listed_imap_names.iter().map(String::as_str).collect();
            if let Ok(all_local_folders) = store.list_folders(&account.id) {
                for local_f in &all_local_folders {
                    if listed_set.contains(local_f.imap_name.as_str()) {
                        // Auto-clear prior `folder_vanished` divergence if folder returned on server.
                        if let Ok(Some(div)) = store.get_folder_sync_divergence(&local_f.id)
                            && div.kind == DivergenceKind::FolderVanished
                        {
                            let _ = store.clear_folder_sync_divergence(&local_f.id);
                        }
                        continue;
                    }
                    // Effective Inbox, Junk, and Trash never trigger folder_vanished protection.
                    if matches!(
                        local_f.role,
                        FolderRole::Inbox | FolderRole::Junk | FolderRole::Trash
                    ) {
                        continue;
                    }
                    // Do not trigger on offline A2 create-on-use folders awaiting remote CREATE.
                    if store
                        .folder_has_pending_incoming_imap_op(&account.id, &local_f.imap_name)
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    let msg_ids = store
                        .list_folder_message_ids(&local_f.id)
                        .unwrap_or_default();
                    if msg_ids.is_empty() {
                        continue;
                    }
                    if let Ok(classified) = store.classify_expunged_messages_for_divergence(
                        &account.id,
                        &local_f.id,
                        &msg_ids,
                        None,
                    ) && !classified.truly_missing_ids.is_empty()
                    {
                        let _ = store.upsert_folder_sync_divergence(
                            &account.id,
                            &local_f.id,
                            DivergenceKind::FolderVanished,
                            msg_ids.len(),
                            0,
                            &classified.truly_missing_ids,
                        );
                    }
                }
            }
        }
        resolved
    } else if let Some(ids) = target_folder_ids {
        let mut selected = Vec::with_capacity(ids.len());
        let mut seen = HashSet::new();
        for fid in ids {
            if !seen.insert(fid.as_str()) {
                continue;
            }
            if let Some(folder) = store
                .get_folder(fid)
                .map_err(|e| ImapError::Protocol(e.to_string()))?
                && folder.account_id == account.id
            {
                selected.push(folder);
            }
        }
        selected
    } else {
        let inbox = match store
            .find_folder_by_role(&account.id, FolderRole::Inbox)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
        {
            Some(f) => f,
            None => store
                .get_or_create_folder_with_display(&account.id, "INBOX", "INBOX", FolderRole::Inbox)
                .map_err(|e| ImapError::Protocol(e.to_string()))?,
        };
        vec![inbox]
    };

    // Flush any offline local writebacks before fetching remote state so local edits win cleanly.
    let mut pre_created_folders: Vec<String> = Vec::new();
    let mut pre_rolled_back: Vec<RolledBackMoveOp> = Vec::new();
    match flush_pending_imap_ops_on_session_cancellable(store, session, caps, &account.id, cancel)
        .await
    {
        Ok(rep) => {
            pre_created_folders.extend(rep.created_folders);
            pre_rolled_back.extend(rep.rolled_back_moves);
        }
        Err(err) => {
            if err.is_cancelled() || err.is_transient_network() {
                return Err(err);
            }
            eprintln!(
                "[imap] flush_pending_imap_ops warning for account {}: {}",
                account.id, err
            );
        }
    }
    if let Err(err) = crate::outbox::flush_pending_outbox_sent_copies_on_session_cancellable(
        store,
        eml_store,
        session,
        account,
        cancel,
    )
    .await
    {
        if err.is_cancelled() || err.is_transient_network() {
            return Err(err);
        }
        eprintln!(
            "[outbox] flush_pending_outbox_sent_copies warning for account {}: {}",
            account.id, err
        );
    }
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }

    let pending_uids_by_folder: HashMap<String, HashSet<u32>> = store
        .list_pending_imap_ops(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .into_iter()
        .fold(HashMap::new(), |mut acc, op| {
            acc.entry(op.src_folder_imap).or_default().insert(op.uid);
            acc
        });

    let effective_policy_owned: Option<AccountSyncPolicy> = if merged_ghost_folders > 0 {
        store.get_account_sync_policy(&account.id).ok()
    } else {
        None
    };
    let effective_policy = effective_policy_owned.as_ref().unwrap_or(policy);

    for folder in &mut folders_to_sync {
        if let Ok(eff_role) = store.effective_folder_role(folder) {
            folder.role = eff_role;
        }
    }
    folders_to_sync.sort_by_key(|f| f.role != FolderRole::Inbox);

    let now_ts = Utc::now().timestamp();
    let cutoff_ts = compute_window_cutoff(
        effective_policy.time_window,
        effective_policy.since_date.as_deref(),
        now_ts,
    );
    let policy_fp = compute_sync_policy_fingerprint(effective_policy, max_per_folder);

    let mut summary = SyncSummary {
        account_id: account.id.clone(),
        folders_synced: 0,
        messages_fetched: 0,
        filters_matched: 0,
        newly_fetched_inbox_ids: Vec::new(),
        auto_created_folders: pre_created_folders,
        rolled_back_moves: pre_rolled_back,
        merged_ghost_folders,
        reset_role_overrides,
        diverged_folder_ids: Vec::new(),
    };
    let mut synced_folder_ids: Vec<String> = Vec::new();
    let mut first_err: Option<ImapError> = None;
    let mut reconnect_budget: usize = MAX_FOLDER_RECONNECTS;
    let active_folders: Vec<Folder> = folders_to_sync
        .into_iter()
        .filter(|folder| explicit_targets || !is_folder_excluded(effective_policy, folder))
        .collect();
    let folder_total = active_folders.len();

    // B1: Before the first SELECT, probe non-INBOX folders with STATUS during automatic Full sync.
    // Unchanged complete folders within the 6-hour full-reconcile window skip SELECT & FETCH
    // while still participating in local retention pruning.
    let mut pre_status_by_folder: HashMap<String, PreSyncStatus> = HashMap::new();
    let mut skip_folder_ids: HashSet<String> = HashSet::new();
    if !explicit_targets && mode == SyncMode::Full {
        let condstore_supported = server_supports_condstore(caps);
        let status_items = if condstore_supported {
            "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN HIGHESTMODSEQ)"
        } else {
            "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN)"
        };
        let mut status_disabled = false;
        for folder in &active_folders {
            if cancel.is_cancelled() {
                return Err(ImapError::Cancelled);
            }
            if status_disabled || folder.role == FolderRole::Inbox {
                continue;
            }
            let status_res = cancel
                .run(with_imap_timeout("IMAP STATUS", async {
                    session
                        .status(&folder.imap_name, status_items)
                        .await
                        .map_err(|e| map_imap_err(&format!("STATUS '{}' failed", folder.imap_name), e))
                }))
                .await;
            match status_res {
                Ok(mbox) => {
                    let has_required = mbox.uid_next.is_some()
                        && mbox.uid_validity.is_some()
                        && mbox.unseen.is_some()
                        && (!condstore_supported || mbox.highest_modseq.is_some_and(|m| m > 0));
                    if has_required {
                        let st = PreSyncStatus {
                            exists: mbox.exists,
                            uid_next: mbox.uid_next.unwrap(),
                            uid_validity: mbox.uid_validity.unwrap(),
                            unseen: mbox.unseen.unwrap(),
                            highest_modseq: mbox.highest_modseq.filter(|&m| m > 0),
                        };
                        pre_status_by_folder.insert(folder.id.clone(), st);
                        let has_pending = pending_uids_by_folder
                            .get(&folder.imap_name)
                            .is_some_and(|s| !s.is_empty());
                        let has_divergence = store
                            .get_folder_sync_divergence(&folder.id)
                            .ok()
                            .flatten()
                            .is_some();
                        if !has_pending
                            && !has_divergence
                            && let Ok(snap) = store.get_folder_sync_snapshot(&folder.id)
                            && snap.sync_complete
                            && snap.sync_policy_fingerprint == policy_fp
                            && now_ts.saturating_sub(snap.last_full_reconcile_at)
                                <= FULL_RECONCILE_INTERVAL_SECS
                            && pre_sync_status_matches_snapshot(
                                folder,
                                &snap,
                                &st,
                                condstore_supported,
                            )
                        {
                            skip_folder_ids.insert(folder.id.clone());
                        }
                    }
                }
                Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                Err(err) if err.is_transient_network() => {
                    if reconnect_budget > 0 && let Some(recon) = reconnector.as_mut() {
                        reconnect_budget -= 1;
                        match cancel.run(recon.reconnect()).await {
                            Ok((new_sess, new_caps)) => {
                                *session = new_sess;
                                *caps = new_caps;
                                status_disabled = true;
                            }
                            Err(re_err) => {
                                return Err(re_err);
                            }
                        }
                    } else {
                        return Err(err);
                    }
                }
                Err(_) => {
                    // Server rejected STATUS (e.g. BAD/NO): disable STATUS optimization for this session.
                    status_disabled = true;
                }
            }
        }
    }

    for (folder_pos, folder) in active_folders.into_iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        if skip_folder_ids.contains(&folder.id) {
            synced_folder_ids.push(folder.id.clone());
            summary.folders_synced += 1;
            continue;
        }
        let folder_index = folder_pos + 1;
        let imap_name = folder.imap_name.clone();
        let pre_status = pre_status_by_folder.get(&folder.id).copied();
        emit_progress(
            on_progress,
            SyncProgressEvent {
                account_id: account.id.clone(),
                stage: "syncing_folder".to_string(),
                folder_name: Some(folder.display_name.clone()),
                folder_index,
                folder_total,
                ..SyncProgressEvent::default()
            },
        );
        let mut disable_bs = false;
        let mut retried_bs = false;
        loop {
            if cancel.is_cancelled() {
                return Err(ImapError::Cancelled);
            }
            match sync_one_folder_with_policy(
                store,
                eml_store,
                account,
                session,
                caps,
                &folder,
                max_per_folder,
                mode,
                policy,
                &policy_fp,
                now_ts,
                cutoff_ts,
                pre_status,
                &pending_uids_by_folder,
                disable_bs,
                folder_index,
                folder_total,
                on_progress,
                &mut summary,
                cancel,
            )
            .await
            {
                Ok(true) => {
                    synced_folder_ids.push(folder.id.clone());
                    summary.folders_synced += 1;
                    break;
                }
                Ok(false) => break,
                Err(FolderStepError::Other(ImapError::Cancelled)) => {
                    return Err(ImapError::Cancelled);
                }
                Err(FolderStepError::BodystructureParse(err))
                    if !retried_bs && reconnector.is_some() =>
                {
                    eprintln!(
                        "[imap] BODYSTRUCTURE parse failed in '{}' for account {}, reconnecting with header-only fallback: {err}",
                        imap_name, account.id
                    );
                    let recon = reconnector.as_mut().expect("checked is_some");
                    match cancel.run(recon.reconnect()).await {
                        Ok((new_sess, new_caps)) => {
                            *session = new_sess;
                            *caps = new_caps;
                            retried_bs = true;
                            disable_bs = true;
                            continue;
                        }
                        Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                        Err(re_err) => {
                            eprintln!(
                                "[imap] reconnect after BODYSTRUCTURE failure failed for account {}: {re_err}",
                                account.id
                            );
                            if first_err.is_none() {
                                first_err = Some(re_err);
                            }
                            reconnect_budget = 0;
                            break;
                        }
                    }
                }
                Err(FolderStepError::BodystructureParse(err)) | Err(FolderStepError::Other(err)) => {
                    eprintln!(
                        "[imap] folder '{}' sync failed for account {}: {err}",
                        imap_name, account.id
                    );
                    let is_transport_err = matches!(err, ImapError::Io(_) | ImapError::Tls(_));
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                    if is_transport_err {
                        if reconnect_budget > 0 && let Some(recon) = reconnector.as_mut() {
                            reconnect_budget -= 1;
                            match cancel.run(recon.reconnect()).await {
                                Ok((new_sess, new_caps)) => {
                                    *session = new_sess;
                                    *caps = new_caps;
                                    break;
                                }
                                Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                                Err(re_err) => {
                                    eprintln!(
                                        "[imap] reconnect failed for account {}: {re_err}",
                                        account.id
                                    );
                                    reconnect_budget = 0;
                                    break;
                                }
                            }
                        } else {
                            reconnect_budget = 0;
                            break;
                        }
                    }
                    break;
                }
            }
        }
        if reconnect_budget == 0 && first_err.as_ref().is_some_and(|e| matches!(e, ImapError::Io(_) | ImapError::Tls(_))) {
            break;
        }
    }

    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }

    if !explicit_targets
        && let Some(cutoff) = cutoff_ts
        && policy.retention_policy != RetentionPolicy::KeepLocal
        && !synced_folder_ids.is_empty()
    {
        // Keep a 2-day slack beyond the IMAP `SINCE (cutoff - 1d)` window so timezone/date-header
        // boundaries do not download and immediately prune the same messages on every sync.
        let prune_cutoff = cutoff.saturating_sub(2 * 86_400);
        let pruned_emls = store
            .prune_expired_local_messages_in_folders(
                &account.id,
                Some(&synced_folder_ids),
                prune_cutoff,
                policy.retention_policy,
            )
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        for rel in pruned_emls {
            let _ = eml_store.quarantine_eml(&rel);
        }
    }

    // B1 end-of-sync cross-folder pass: clear held-back messages that turned out to have moved
    // to another folder of the same account synced later in this session.
    if let Err(err) = store.reconcile_account_divergences_against_other_folders(&account.id) {
        eprintln!(
            "[sync] divergence cross-folder reconciliation warning for {}: {err}",
            account.id
        );
    }
    if let Ok(divs) = store.list_folder_sync_divergences(Some(&account.id)) {
        summary.diverged_folder_ids = divs.into_iter().map(|d| d.folder_id).collect();
    }

    store
        .refresh_folder_unread_counts()
        .map_err(|e| ImapError::Protocol(e.to_string()))?;

    if summary.folders_synced == 0
        && let Some(err) = first_err
    {
        return Err(err);
    }
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
async fn sync_one_folder_with_policy<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    initial_folder: &Folder,
    max_per_folder: usize,
    mode: SyncMode,
    policy: &AccountSyncPolicy,
    policy_fp: &str,
    now_ts: i64,
    cutoff_ts: Option<i64>,
    pre_status: Option<PreSyncStatus>,
    pending_uids_by_folder: &HashMap<String, HashSet<u32>>,
    disable_bodystructure: bool,
    folder_index: usize,
    folder_total: usize,
    on_progress: Option<SyncProgressCallback<'_>>,
    summary: &mut SyncSummary,
    cancel: &mut SyncCancelReceiver,
) -> Result<bool, FolderStepError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled.into());
    }
    let mut folder = initial_folder.clone();
    let imap_name = folder.imap_name.clone();
    let display_name = folder.display_name.clone();
    let condstore_supported = server_supports_condstore(caps);

    let mailbox = match cancel
        .run(with_imap_timeout("IMAP SELECT", async {
            if condstore_supported {
                session
                    .select_condstore(&imap_name)
                    .await
                    .map_err(|e| map_imap_err(&format!("SELECT CONDSTORE '{imap_name}' failed"), e))
            } else {
                session
                    .select(&imap_name)
                    .await
                    .map_err(|e| map_imap_err(&format!("SELECT '{imap_name}' failed"), e))
            }
        }))
        .await
    {
        Ok(m) => m,
        Err(ImapError::Cancelled) => return Err(ImapError::Cancelled.into()),
        Err(mapped) => {
            if matches!(mapped, ImapError::Io(_) | ImapError::Tls(_)) {
                return Err(FolderStepError::Other(mapped));
            }
            eprintln!(
                "[imap] SELECT '{}' skipped for account {}: {mapped}",
                imap_name, account.id
            );
            return Ok(false);
        }
    };
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled.into());
    }

    let sync_initialized = store
        .is_folder_sync_initialized(&folder.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;

    let mut pre_reset_ids: Option<Vec<String>> = None;
    if let Some(remote_uv) = mailbox.uid_validity {
        if folder.uid_validity.is_some_and(|local_uv| local_uv != remote_uv) {
            // R1: Only capture messages that actually had a server UID before reset so prior
            // local-only / detached headers_only rows (imap_uid IS NULL) are never mistaken for
            // vanished server messages.
            pre_reset_ids = Some(
                store
                    .list_folder_synced_message_ids(&folder.id)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?,
            );
            store
                .clear_folder_imap_uids(&folder.id, Some(remote_uv))
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            folder.uid_validity = Some(remote_uv);
            folder.last_uid = 0;
        } else if folder.uid_validity.is_none() {
            folder.uid_validity = Some(remote_uv);
        }
    }

    // `NewOnly` on an uninitialized folder (or after UIDVALIDITY reset) advances the watermark
    // without downloading historical mail or deleting pre-reset local rows.
    if policy.time_window == SyncTimeWindow::NewOnly
        && (!sync_initialized || pre_reset_ids.is_some())
    {
        let watermark =
            resolve_remote_max_uid(session, mailbox.uid_next, mailbox.exists, cancel).await?;
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled.into());
        }
        folder.last_uid = watermark;
        store
            .update_folder_sync_watermarks(&folder.id, folder.uid_validity, folder.last_uid)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        store
            .mark_folder_sync_initialized(&folder.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        return Ok(true);
    }

    // Incremental INBOX fetch uses `<last_uid+1>:*` when we have an established UID watermark;
    // first sync (`last_uid == 0`) or UIDVALIDITY reset runs full phase-1 reconciliation.
    let use_incremental_range = mode == SyncMode::IncrementalInbox && folder.last_uid > 0;

    let local_rows = store
        .list_folder_uid_states(&folder.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let local_by_uid: HashMap<u32, (String, bool, bool)> = local_rows
        .into_iter()
        .map(|(id, uid, read, starred)| (uid, (id, read, starred)))
        .collect();

    let prev_snap = store
        .get_folder_sync_snapshot(&folder.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let remote_modseq = mailbox.highest_modseq.filter(|&m| m > 0);
    let can_use_condstore = !use_incremental_range
        && mode == SyncMode::Full
        && pre_reset_ids.is_none()
        && cutoff_ts.is_none()
        && condstore_supported
        && prev_snap.sync_complete
        && prev_snap.sync_policy_fingerprint == policy_fp
        && folder.last_uid > 0
        && now_ts.saturating_sub(prev_snap.last_full_reconcile_at) <= FULL_RECONCILE_INTERVAL_SECS
        && prev_snap
            .highest_modseq
            .is_some_and(|stored| stored > 0 && remote_modseq.is_some_and(|rem| rem >= stored));

    let mut missing_uids: Vec<u32> = Vec::new();
    let mut remote_max_uid = folder.last_uid;
    let mut window_applied = false;
    let mut skipped_pending_flag_uid = false;
    let mut used_condstore_incremental = false;

    if use_incremental_range {
        if mailbox.exists > 0 {
            let uid_range = format!("{}:*", folder.last_uid.saturating_add(1));
            let meta_fetches: Vec<_> = {
                let stream = cancel
                    .run(with_imap_timeout("IMAP UID FLAGS INCREMENTAL", async {
                        session
                            .uid_fetch(&uid_range, "(UID FLAGS)")
                            .await
                            .map_err(|e| {
                                map_imap_err(
                                    &format!("UID FLAGS incremental fetch failed for '{imap_name}'"),
                                    e,
                                )
                            })
                    }))
                    .await?;
                collect_stream_with_idle_timeout_cancellable(
                    "IMAP UID FLAGS INCREMENTAL",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                    cancel,
                )
                .await?
            };

            let pending_uids = pending_uids_by_folder.get(&imap_name);
            for item in meta_fetches {
                let Some(uid) = item.uid else {
                    continue;
                };
                // RFC 3501 returns the highest existing UID when `<last_uid+1>:*` has no newer UIDs.
                if uid <= folder.last_uid {
                    continue;
                }
                remote_max_uid = remote_max_uid.max(uid);
                let is_pending = pending_uids.is_some_and(|s| s.contains(&uid));
                if !is_pending && !local_by_uid.contains_key(&uid) {
                    missing_uids.push(uid);
                }
            }
        }
    } else if can_use_condstore && mailbox.exists > 0 {
        used_condstore_incremental = true;
        let stored_modseq = prev_snap.highest_modseq.expect("checked in can_use_condstore");
        let rem_modseq = remote_modseq.expect("checked in can_use_condstore");
        let pending_uids = pending_uids_by_folder.get(&imap_name);
        let mut flag_updates: Vec<(String, bool, bool)> = Vec::new();

        // B2 Step 1: Fetch only flags modified since `stored_modseq`.
        if rem_modseq > stored_modseq {
            let query = format!("(UID FLAGS) (CHANGEDSINCE {stored_modseq})");
            let changed_fetches: Vec<_> = {
                let stream = cancel
                    .run(with_imap_timeout("IMAP UID FLAGS CHANGEDSINCE", async {
                        session
                            .uid_fetch("1:*", &query)
                            .await
                            .map_err(|e| {
                                map_imap_err(
                                    &format!("UID FLAGS CHANGEDSINCE failed for '{imap_name}'"),
                                    e,
                                )
                            })
                    }))
                    .await?;
                collect_stream_with_idle_timeout_cancellable(
                    "IMAP UID FLAGS CHANGEDSINCE",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                    cancel,
                )
                .await?
            };

            for item in changed_fetches {
                let Some(uid) = item.uid else {
                    continue;
                };
                remote_max_uid = remote_max_uid.max(uid);
                let is_pending = pending_uids.is_some_and(|s| s.contains(&uid));
                let (remote_read, remote_starred) = flags_to_bools(item.flags());
                if let Some((msg_id, local_read, local_starred)) = local_by_uid.get(&uid) {
                    if is_pending {
                        skipped_pending_flag_uid = true;
                    } else if *local_read != remote_read || *local_starred != remote_starred {
                        flag_updates.push((msg_id.clone(), remote_read, remote_starred));
                    }
                }
            }
        }

        // B2 Step 2: Fetch any newly arrived UIDs (`<last_uid+1>:*`).
        let new_range = format!("{}:*", folder.last_uid.saturating_add(1));
        let new_fetches: Vec<_> = {
            let stream = cancel
                .run(with_imap_timeout("IMAP UID NEW CONDSTORE", async {
                    session
                        .uid_fetch(&new_range, "(UID FLAGS)")
                        .await
                        .map_err(|e| {
                            map_imap_err(
                                &format!("UID FLAGS new-range fetch failed for '{imap_name}'"),
                                e,
                            )
                        })
                }))
                .await?;
            collect_stream_with_idle_timeout_cancellable(
                "IMAP UID NEW CONDSTORE",
                stream,
                IMAP_STREAM_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
                cancel,
            )
            .await?
        };
        for item in new_fetches {
            let Some(uid) = item.uid else {
                continue;
            };
            if uid <= folder.last_uid {
                continue;
            }
            remote_max_uid = remote_max_uid.max(uid);
            let is_pending = pending_uids.is_some_and(|s| s.contains(&uid));
            if !is_pending && !local_by_uid.contains_key(&uid) {
                missing_uids.push(uid);
            }
        }

        // B2 Step 3: CONDSTORE does not report expunges; reconcile deletions via UID SEARCH ALL.
        let live_uids: HashSet<u32> = if local_by_uid.is_empty() {
            HashSet::new()
        } else {
            let found = cancel
                .run(with_imap_timeout("IMAP UID SEARCH ALL", async {
                    session
                        .uid_search("ALL")
                        .await
                        .map_err(|e| {
                            map_imap_err(&format!("UID SEARCH ALL failed for '{imap_name}'"), e)
                        })
                }))
                .await?;
            if found.is_empty() {
                return Err(FolderStepError::Other(ImapError::Protocol(format!(
                    "UID SEARCH ALL returned empty set for non-empty folder '{imap_name}' (exists={})",
                    mailbox.exists
                ))));
            }
            found
        };

        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled.into());
        }

        apply_phase1_expunges_with_protection(
            store,
            eml_store,
            &account.id,
            &folder,
            &local_by_uid,
            &live_uids,
            mailbox.exists as usize,
            pending_uids,
            cutoff_ts,
            flag_updates,
        )?;
    } else if mailbox.exists > 0 {
        let window_uids: Option<HashSet<u32>> = match cutoff_ts {
            Some(cutoff) => {
                window_applied = true;
                Some(search_window_uids(session, &imap_name, cutoff, mailbox.exists, cancel).await?)
            }
            None => None,
        };

        let fetch_spec = match &window_uids {
            None => Some("1:*".to_string()),
            Some(w) => {
                let mut union: Vec<u32> = w
                    .iter()
                    .copied()
                    .chain(local_by_uid.keys().copied())
                    .collect();
                union.sort_unstable();
                union.dedup();
                (!union.is_empty()).then(|| format_uid_set(&union))
            }
        };

        if let Some(uid_query) = fetch_spec {
            let meta_fetches: Vec<_> = {
                let stream = cancel
                    .run(with_imap_timeout("IMAP UID FLAGS", async {
                        session
                            .uid_fetch(&uid_query, "(UID FLAGS)")
                            .await
                            .map_err(|e| {
                                map_imap_err(&format!("UID FLAGS fetch failed for '{imap_name}'"), e)
                            })
                    }))
                    .await?;
                collect_stream_with_idle_timeout_cancellable(
                    "IMAP UID FLAGS",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                    cancel,
                )
                .await?
            };
            if cancel.is_cancelled() {
                return Err(ImapError::Cancelled.into());
            }

            let pending_uids = pending_uids_by_folder.get(&imap_name);
            let mut remote_uids = HashSet::with_capacity(meta_fetches.len());
            let mut flag_updates: Vec<(String, bool, bool)> = Vec::new();

            for item in meta_fetches {
                let Some(uid) = item.uid else {
                    continue;
                };
                remote_uids.insert(uid);
                remote_max_uid = remote_max_uid.max(uid);
                let is_pending = pending_uids.is_some_and(|s| s.contains(&uid));
                let (remote_read, remote_starred) = flags_to_bools(item.flags());
                if let Some((msg_id, local_read, local_starred)) = local_by_uid.get(&uid) {
                    if is_pending {
                        skipped_pending_flag_uid = true;
                    } else if *local_read != remote_read || *local_starred != remote_starred {
                        flag_updates.push((msg_id.clone(), remote_read, remote_starred));
                    }
                } else if !is_pending
                    && window_uids.as_ref().is_none_or(|w| w.contains(&uid))
                {
                    missing_uids.push(uid);
                }
            }

            if remote_uids.is_empty()
                && (!local_by_uid.is_empty()
                    || window_uids.as_ref().is_none_or(|w| !w.is_empty()))
            {
                return Err(FolderStepError::Other(ImapError::Protocol(format!(
                    "UID FLAGS fetch returned no UIDs for non-empty folder '{imap_name}' (exists={})",
                    mailbox.exists
                ))));
            }

            apply_phase1_expunges_with_protection(
                store,
                eml_store,
                &account.id,
                &folder,
                &local_by_uid,
                &remote_uids,
                mailbox.exists as usize,
                pending_uids,
                cutoff_ts,
                flag_updates,
            )?;
        }
    } else if !local_by_uid.is_empty() {
        let pending_uids = pending_uids_by_folder.get(&imap_name);
        let empty_remote: HashSet<u32> = HashSet::new();
        apply_phase1_expunges_with_protection(
            store,
            eml_store,
            &account.id,
            &folder,
            &local_by_uid,
            &empty_remote,
            0,
            pending_uids,
            cutoff_ts,
            Vec::new(),
        )?;
    }

    // Phase 2: Fetch missing UIDs newest-first respecting the account's download scope & limits.
    missing_uids.sort_unstable_by(|a, b| b.cmp(a));
    let max_per_folder_truncated = max_per_folder > 0 && missing_uids.len() > max_per_folder;
    let truncated_incremental = use_incremental_range && max_per_folder_truncated;
    if max_per_folder_truncated {
        missing_uids.truncate(max_per_folder);
    }

    let (filter_writebacks_enqueued, had_partial_items) = fetch_and_store_uids_with_policy_inner(
        store,
        eml_store,
        account,
        session,
        &folder,
        &display_name,
        &missing_uids,
        policy,
        disable_bodystructure,
        false,
        false,
        folder_index,
        folder_total,
        on_progress,
        summary,
        cancel,
    )
    .await?;

    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled.into());
    }

    // R1: Fail-closed post-UIDVALIDITY reconciliation. Only reconcile un-rebound pre-reset rows
    // after a complete, untruncated sync, using the exact same classification & mass-disappearance
    // protection thresholds as Phase 1. Never delete held-back rows here.
    let can_reconcile_pre_reset = !truncated_incremental
        && !max_per_folder_truncated
        && !window_applied
        && cutoff_ts.is_none()
        && policy.time_window != SyncTimeWindow::NewOnly
        && (policy.download_scope == SyncDownloadScope::Full || mailbox.exists == 0)
        && !disable_bodystructure
        && !had_partial_items;
    if can_reconcile_pre_reset && let Some(candidate_ids) = pre_reset_ids {
        let existing_div = store
            .get_folder_sync_divergence(&folder.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let held_back_ids = if existing_div.is_some() {
            store
                .list_divergence_message_ids(&folder.id)
                .map_err(|e| ImapError::Protocol(e.to_string()))?
        } else {
            HashSet::new()
        };

        let mut unrebound_ids: Vec<String> = Vec::new();
        for id in &candidate_ids {
            if store
                .is_message_imap_uid_null_in_folder(id, &folder.id)
                .map_err(|e| ImapError::Protocol(e.to_string()))?
            {
                unrebound_ids.push(id.clone());
            }
        }

        if !unrebound_ids.is_empty() {
            let mut ids_to_delete: Vec<String> = Vec::new();
            let mut divergence_to_upsert: Option<(DivergenceKind, usize, Vec<String>)> = None;

            if matches!(folder.role, FolderRole::Junk | FolderRole::Trash) {
                for id in unrebound_ids {
                    if !held_back_ids.contains(&id) {
                        ids_to_delete.push(id);
                    }
                }
            } else {
                let classified = store
                    .classify_expunged_messages_for_divergence(
                        &account.id,
                        &folder.id,
                        &unrebound_ids,
                        None,
                    )
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;

                for id in &classified.moved_elsewhere_ids {
                    if !held_back_ids.contains(id) {
                        ids_to_delete.push(id.clone());
                    }
                }

                let mut all_missing: Vec<String> = classified.truly_missing_ids.clone();
                let mut seen_missing: HashSet<String> = all_missing.iter().cloned().collect();
                for hid in &held_back_ids {
                    if store
                        .is_message_imap_uid_null_in_folder(hid, &folder.id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?
                        && seen_missing.insert(hid.clone())
                    {
                        all_missing.push(hid.clone());
                    }
                }

                let effective_local_synced = candidate_ids
                    .len()
                    .max(all_missing.len())
                    .saturating_sub(classified.moved_elsewhere_ids.len());

                if let Some(kind) = evaluate_mass_disappearance_trigger(
                    effective_local_synced,
                    all_missing.len(),
                    mailbox.exists as usize,
                ) {
                    divergence_to_upsert = Some((kind, effective_local_synced, all_missing));
                } else if let Some(ref prev_div) = existing_div {
                    let mut still_held: Vec<String> = Vec::new();
                    for id in all_missing {
                        if held_back_ids.contains(&id) {
                            still_held.push(id);
                        } else {
                            ids_to_delete.push(id);
                        }
                    }
                    if !still_held.is_empty() {
                        divergence_to_upsert =
                            Some((prev_div.kind, effective_local_synced, still_held));
                    } else {
                        let _ = store.clear_folder_sync_divergence(&folder.id);
                    }
                } else {
                    for id in classified.truly_missing_ids {
                        if !held_back_ids.contains(&id) {
                            ids_to_delete.push(id);
                        }
                    }
                }
            }

            if !ids_to_delete.is_empty() || divergence_to_upsert.is_some() {
                let mut ghost_emls: Vec<String> = Vec::new();
                store
                    .begin_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                let prune_res = (|| -> Result<(), ImapError> {
                    let deleted_any = !ids_to_delete.is_empty();
                    for id in ids_to_delete {
                        if let Some((_, rel)) = store
                            .delete_message_db_only_in_folder_batch(&id, &folder.id)
                            .map_err(|e| ImapError::Protocol(e.to_string()))?
                            && !rel.is_empty()
                        {
                            ghost_emls.push(rel);
                        }
                    }
                    if let Some((kind, eff_local, missing_ids)) = divergence_to_upsert {
                        store
                            .upsert_folder_sync_divergence(
                                &account.id,
                                &folder.id,
                                kind,
                                eff_local,
                                mailbox.exists as usize,
                                &missing_ids,
                            )
                            .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    } else if deleted_any {
                        store
                            .refresh_folder_sync_divergence_count(&folder.id)
                            .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    }
                    Ok(())
                })();
                match prune_res.and_then(|()| {
                    store
                        .commit_tx()
                        .map_err(|e| ImapError::Protocol(e.to_string()))
                }) {
                    Ok(()) => {
                        for rel in ghost_emls {
                            let _ = eml_store.quarantine_eml(&rel);
                        }
                    }
                    Err(e) => {
                        let _ = store.rollback_tx();
                        return Err(e.into());
                    }
                }
            }
        }
    }

    if !truncated_incremental {
        folder.last_uid = remote_max_uid;
    }
    store
        .update_folder_sync_watermarks(&folder.id, folder.uid_validity, folder.last_uid)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    store
        .mark_folder_sync_initialized(&folder.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;

    if matches!(mode, SyncMode::Full | SyncMode::ManualFull) {
        let is_complete = !truncated_incremental
            && !max_per_folder_truncated
            && !had_partial_items
            && !disable_bodystructure;
        let can_advance_modseq = is_complete && !skipped_pending_flag_uid;
        let next_modseq = if can_advance_modseq {
            pre_status
                .and_then(|s| s.highest_modseq)
                .or(remote_modseq)
        } else {
            prev_snap.highest_modseq
        };
        let next_snap = FolderSyncSnapshot {
            status_messages: pre_status.map(|s| s.exists),
            status_uidnext: pre_status.map(|s| s.uid_next),
            status_unseen: pre_status.map(|s| s.unseen),
            highest_modseq: next_modseq,
            sync_complete: is_complete,
            last_full_reconcile_at: if !used_condstore_incremental && is_complete {
                now_ts
            } else {
                prev_snap.last_full_reconcile_at
            },
            sync_policy_fingerprint: policy_fp.to_string(),
        };
        store
            .save_folder_sync_snapshot(&folder.id, &next_snap)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
    }

    if filter_writebacks_enqueued {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled.into());
        }
        match flush_pending_imap_ops_on_session_cancellable(store, session, caps, &account.id, cancel)
            .await
        {
            Ok(rep) => {
                for f in rep.created_folders {
                    if !summary.auto_created_folders.contains(&f) {
                        summary.auto_created_folders.push(f);
                    }
                }
                summary.rolled_back_moves.extend(rep.rolled_back_moves);
            }
            Err(ImapError::Cancelled) => return Err(ImapError::Cancelled.into()),
            Err(_) => {}
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn apply_phase1_expunges_with_protection(
    store: &StorageStore,
    eml_store: &EmlStore,
    account_id: &str,
    folder: &Folder,
    local_by_uid: &HashMap<u32, (String, bool, bool)>,
    remote_uids: &HashSet<u32>,
    server_exists: usize,
    pending_uids: Option<&HashSet<u32>>,
    cutoff_ts: Option<i64>,
    flag_updates: Vec<(String, bool, bool)>,
) -> Result<(), FolderStepError> {
    let mut existing_div = store
        .get_folder_sync_divergence(&folder.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let mut held_back_ids = if existing_div.is_some() {
        store
            .list_divergence_message_ids(&folder.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
    } else {
        HashSet::new()
    };

    // Auto-recovery: remove any held-back message whose UID has reappeared on the server.
    if !held_back_ids.is_empty() {
        let reappeared: Vec<String> = local_by_uid
            .iter()
            .filter(|(uid, (id, _, _))| remote_uids.contains(uid) && held_back_ids.contains(id))
            .map(|(_, (id, _, _))| id.clone())
            .collect();
        if !reappeared.is_empty() {
            let rem = store
                .remove_divergence_messages(&folder.id, &reappeared)
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            for id in &reappeared {
                held_back_ids.remove(id);
            }
            if rem == 0 {
                existing_div = None;
            }
        }
    }

    let candidate_ids: Vec<String> = local_by_uid
        .iter()
        .filter(|(uid, _)| {
            !remote_uids.contains(uid) && !pending_uids.is_some_and(|p| p.contains(uid))
        })
        .map(|(_, (id, _, _))| id.clone())
        .collect();

    let mut ids_to_delete: Vec<String> = Vec::new();
    let mut divergence_to_upsert: Option<(DivergenceKind, usize, Vec<String>)> = None;

    if !candidate_ids.is_empty() {
        // Exclusion 5: Effective Junk & Trash folders bypass mass-disappearance protection.
        if matches!(folder.role, FolderRole::Junk | FolderRole::Trash) {
            ids_to_delete = candidate_ids;
            if existing_div.is_some() {
                let _ = store.clear_folder_sync_divergence(&folder.id);
            }
        } else {
            let classified = store
                .classify_expunged_messages_for_divergence(
                    account_id,
                    &folder.id,
                    &candidate_ids,
                    cutoff_ts,
                )
                .map_err(|e| ImapError::Protocol(e.to_string()))?;

            // Messages already present in another folder of the account were moved on another device.
            ids_to_delete.extend(classified.moved_elsewhere_ids.iter().cloned());

            // R6: Outside-window messages are included in the local-UID union query, so their
            // absence from `remote_uids` reflects a genuine server-side deletion and is reconciled
            // identically to in-window messages.
            let effective_local_synced = local_by_uid
                .len()
                .saturating_sub(classified.moved_elsewhere_ids.len());

            if let Some(kind) = evaluate_mass_disappearance_trigger(
                effective_local_synced,
                classified.truly_missing_ids.len(),
                server_exists,
            ) {
                // Triggered! Hold back ALL truly_missing_ids without deleting any local message or .eml.
                divergence_to_upsert =
                    Some((kind, effective_local_synced, classified.truly_missing_ids));
            } else if let Some(ref prev_div) = existing_div {
                let mut still_held: Vec<String> = Vec::new();
                let mut newly_missing: Vec<String> = Vec::new();
                for id in classified.truly_missing_ids {
                    if held_back_ids.contains(&id) {
                        still_held.push(id);
                    } else {
                        newly_missing.push(id);
                    }
                }
                // Normal small deletions of non-held-back messages proceed silently while existing
                // held-back messages stay protected until the user decides or the server recovers.
                ids_to_delete.extend(newly_missing);
                if !still_held.is_empty() {
                    divergence_to_upsert =
                        Some((prev_div.kind, effective_local_synced, still_held));
                } else {
                    let _ = store.clear_folder_sync_divergence(&folder.id);
                }
            } else {
                // Normal everyday small diff: reconcile silently against server.
                ids_to_delete.extend(classified.truly_missing_ids);
            }
        }
    }

    if !flag_updates.is_empty() || !ids_to_delete.is_empty() || divergence_to_upsert.is_some() {
        let mut emls_to_unlink: Vec<String> = Vec::new();
        store
            .begin_tx()
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let phase1_res = (|| -> Result<(), ImapError> {
            for (id, r, s) in flag_updates {
                store
                    .set_message_flags_quiet(&id, Some(r), Some(s))
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
            }
            let deleted_any = !ids_to_delete.is_empty();
            for id in ids_to_delete {
                if let Some((_, rel)) = store
                    .delete_message_db_only_in_folder_batch(&id, &folder.id)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                    && !rel.is_empty()
                {
                    emls_to_unlink.push(rel);
                }
            }
            if let Some((kind, eff_local, missing_ids)) = divergence_to_upsert {
                store
                    .upsert_folder_sync_divergence(
                        account_id,
                        &folder.id,
                        kind,
                        eff_local,
                        server_exists,
                        &missing_ids,
                    )
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
            } else if deleted_any {
                store
                    .refresh_folder_sync_divergence_count(&folder.id)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
            }
            Ok(())
        })();
        match phase1_res {
            Ok(()) => {
                store
                    .commit_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                for rel in emls_to_unlink {
                    let _ = eml_store.quarantine_eml(&rel);
                }
            }
            Err(e) => {
                let _ = store.rollback_tx();
                return Err(e.into());
            }
        }
    }

    Ok(())
}


mod attachment;
mod cancel;
mod hydrate;
mod store;
#[cfg(test)]
mod tests;

pub use attachment::{fetch_imap_attachment_section, fetch_imap_attachment_section_cancellable};
#[allow(unused_imports)]
pub(crate) use attachment::fetch_imap_attachment_section_on_session;
pub use cancel::{AccountDeleteGuard, SyncCancelHandle, SyncCancelReceiver, SyncCancelRegistry};
pub use hydrate::{hydrate_message_from_imap, hydrate_message_from_imap_cancellable};
#[allow(unused_imports)]
pub(crate) use hydrate::hydrate_message_on_session;
pub use store::{sync_folder_older_messages, sync_folder_older_messages_cancellable};
use store::fetch_and_store_uids_with_policy_inner;
