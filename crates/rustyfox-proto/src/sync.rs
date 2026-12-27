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
    mime::{decode_bytes_with_charset, decode_mutf7_folder, infer_folder_role},
    model::{
        Account, AccountKind, AccountSyncPolicy, AttachmentMeta, Folder, FolderRole,
        MessageDetail, MessageSyncState, RetentionPolicy, SyncDownloadScope, SyncTimeWindow,
    },
};
use rustyfox_storage::{EmlStore, FolderSyncSnapshot, StorageStore, eml_store::hex_sha256};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use uuid::Uuid;

use crate::{
    bodystructure::{
        MimePartSpec, decode_transfer_encoding, find_encoding_for_section, parse_bodystructure,
        section_str_to_mime_path, section_str_to_path,
    },
    imap::{
        IMAP_BODY_IDLE_TIMEOUT, IMAP_STREAM_IDLE_TIMEOUT, IMAP_STREAM_MAX_TOTAL, ImapError,
        collect_stream_with_idle_timeout, connect_imap_tls, flush_pending_imap_ops_on_session,
        format_uid_set, login_and_prepare_session, logout_with_timeout, map_imap_err,
        name_attributes_to_rfc_strings, with_imap_timeout,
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
) -> Result<u32, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if let Some(next) = uid_next
        && next > 1
    {
        return Ok(next - 1);
    }
    if exists == 0 {
        return Ok(0);
    }
    let items: Vec<_> = {
        let stream = with_imap_timeout("IMAP UID MAX", async {
            session
                .uid_fetch("1:*", "(UID)")
                .await
                .map_err(|e| map_imap_err("UID MAX fetch failed", e))
        })
        .await?;
        collect_stream_with_idle_timeout(
            "IMAP UID MAX",
            stream,
            IMAP_STREAM_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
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
) -> Result<HashSet<u32>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if mailbox_exists == 0 {
        return Ok(HashSet::new());
    }
    // Subtract 1 day timezone slack because IMAP SINCE compares calendar dates ignoring time-of-day.
    let since_str = format_imap_date_utc(cutoff_ts.saturating_sub(86_400));
    let query = format!("SINCE {since_str}");
    match with_imap_timeout("IMAP UID SEARCH SINCE", async {
        session
            .uid_search(&query)
            .await
            .map_err(|e| map_imap_err(&format!("UID SEARCH {query} failed for '{imap_name}'"), e))
    })
    .await
    {
        Ok(uids) => return Ok(uids),
        // Never reuse a timed-out or broken TCP stream: the IMAP protocol framing is desynchronized.
        Err(e) if e.is_transient_network() => return Err(e),
        Err(_) => {}
    }

    // Fallback for IMAP servers without working SEARCH SINCE: inspect INTERNALDATE locally.
    let items: Vec<_> = {
        let stream = with_imap_timeout("IMAP UID INTERNALDATE", async {
            session
                .uid_fetch("1:*", "(UID INTERNALDATE)")
                .await
                .map_err(|e| map_imap_err("UID INTERNALDATE fetch failed", e))
        })
        .await?;
        collect_stream_with_idle_timeout(
            "IMAP UID INTERNALDATE",
            stream,
            IMAP_STREAM_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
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
    sync_account_imap_with_policy_and_progress(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        mode,
        policy,
        None,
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
) -> Result<SyncSummary, ImapError> {
    if account.kind != AccountKind::Imap {
        return Ok(SyncSummary {
            account_id: account.id.clone(),
            folders_synced: 0,
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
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
    let client = connect_imap_tls(account).await?;
    let (mut session, mut caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let mut reconnector = TlsAccountReconnector { account, password };
    let summary = sync_session_imap_with_target(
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
    )
    .await?;
    logout_with_timeout(&mut session).await;
    Ok(summary)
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
    sync_folders_imap_with_progress(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        folder_ids,
        None,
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
    if account.kind != AccountKind::Imap || folder_ids.is_empty() {
        return Ok(SyncSummary {
            account_id: account.id.clone(),
            folders_synced: 0,
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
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
            folders_synced: 0,
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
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
    let client = connect_imap_tls(account).await?;
    let (mut session, mut caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let mut reconnector = TlsAccountReconnector { account, password };
    let summary = sync_session_imap_with_target(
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
    )
    .await?;
    logout_with_timeout(&mut session).await;
    Ok(summary)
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
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    // Flush any offline local writebacks before fetching remote state so local edits win cleanly.
    if let Err(err) = flush_pending_imap_ops_on_session(store, session, caps, &account.id).await {
        if err.is_transient_network() {
            return Err(err);
        }
        eprintln!(
            "[imap] flush_pending_imap_ops warning for account {}: {}",
            account.id, err
        );
    }
    if let Err(err) = crate::outbox::flush_pending_outbox_sent_copies_on_session(
        store,
        eml_store,
        session,
        account,
    )
    .await
    {
        if err.is_transient_network() {
            return Err(err);
        }
        eprintln!(
            "[outbox] flush_pending_outbox_sent_copies warning for account {}: {}",
            account.id, err
        );
    }

    let pending_uids_by_folder: HashMap<String, HashSet<u32>> = store
        .list_pending_imap_ops(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .into_iter()
        .fold(HashMap::new(), |mut acc, op| {
            acc.entry(op.src_folder_imap).or_default().insert(op.uid);
            acc
        });

    let explicit_targets = target_folder_ids.is_some();
    let mut folders_to_sync: Vec<Folder> = if let Some(ids) = target_folder_ids {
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
        match mode {
            SyncMode::IncrementalInbox => {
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
            }
            SyncMode::Full | SyncMode::ManualFull => {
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
                    let stream = with_imap_timeout("IMAP LIST", async {
                        session
                            .list(Some(""), Some("*"))
                            .await
                            .map_err(|e| map_imap_err("LIST failed", e))
                    })
                    .await?;
                    collect_stream_with_idle_timeout(
                        "IMAP LIST",
                        stream,
                        IMAP_STREAM_IDLE_TIMEOUT,
                        IMAP_STREAM_MAX_TOTAL,
                    )
                    .await?
                };

                let mut resolved = Vec::with_capacity(raw_folders.len());
                let mut detected_delimiter: Option<String> = None;
                for mbox in raw_folders {
                    if detected_delimiter.is_none()
                        && let Some(d) = mbox.delimiter()
                        && !d.trim().is_empty()
                    {
                        detected_delimiter = Some(d.to_string());
                    }
                    let imap_name = mbox.name().to_string();
                    let display_name = decode_mutf7_folder(&imap_name);
                    let attr_strs = name_attributes_to_rfc_strings(mbox.attributes());
                    if attr_strs
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case("\\noselect"))
                    {
                        continue;
                    }
                    let attr_refs: Vec<&str> = attr_strs.iter().map(String::as_str).collect();
                    let role = infer_folder_role(&display_name, &attr_refs);

                    let folder = store
                        .get_or_create_folder_with_display(&account.id, &imap_name, &display_name, role)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    resolved.push(folder);
                }
                if let Some(ref delim) = detected_delimiter {
                    let _ = store.set_account_imap_delimiter(&account.id, delim);
                }
                resolved
            }
        }
    };
    folders_to_sync.sort_by_key(|f| f.role != FolderRole::Inbox);

    let now_ts = Utc::now().timestamp();
    let cutoff_ts = compute_window_cutoff(policy.time_window, policy.since_date.as_deref(), now_ts);
    let policy_fp = compute_sync_policy_fingerprint(policy, max_per_folder);

    let mut summary = SyncSummary {
        account_id: account.id.clone(),
        folders_synced: 0,
        messages_fetched: 0,
        filters_matched: 0,
        newly_fetched_inbox_ids: Vec::new(),
    };
    let mut synced_folder_ids: Vec<String> = Vec::new();
    let mut first_err: Option<ImapError> = None;
    let mut reconnect_budget: usize = MAX_FOLDER_RECONNECTS;
    let active_folders: Vec<Folder> = folders_to_sync
        .into_iter()
        .filter(|folder| explicit_targets || !is_folder_excluded(policy, folder))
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
            if status_disabled || folder.role == FolderRole::Inbox {
                continue;
            }
            let status_res = with_imap_timeout("IMAP STATUS", async {
                session
                    .status(&folder.imap_name, status_items)
                    .await
                    .map_err(|e| map_imap_err(&format!("STATUS '{}' failed", folder.imap_name), e))
            })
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
                        if !has_pending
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
                Err(err) if err.is_transient_network() => {
                    if reconnect_budget > 0 && let Some(recon) = reconnector.as_mut() {
                        reconnect_budget -= 1;
                        match recon.reconnect().await {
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
            )
            .await
            {
                Ok(true) => {
                    synced_folder_ids.push(folder.id.clone());
                    summary.folders_synced += 1;
                    break;
                }
                Ok(false) => break,
                Err(FolderStepError::BodystructureParse(err))
                    if !retried_bs && reconnector.is_some() =>
                {
                    eprintln!(
                        "[imap] BODYSTRUCTURE parse failed in '{}' for account {}, reconnecting with header-only fallback: {err}",
                        imap_name, account.id
                    );
                    let recon = reconnector.as_mut().expect("checked is_some");
                    match recon.reconnect().await {
                        Ok((new_sess, new_caps)) => {
                            *session = new_sess;
                            *caps = new_caps;
                            retried_bs = true;
                            disable_bs = true;
                            continue;
                        }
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
                            match recon.reconnect().await {
                                Ok((new_sess, new_caps)) => {
                                    *session = new_sess;
                                    *caps = new_caps;
                                    break;
                                }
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
) -> Result<bool, FolderStepError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut folder = initial_folder.clone();
    let imap_name = folder.imap_name.clone();
    let display_name = folder.display_name.clone();
    let condstore_supported = server_supports_condstore(caps);

    let mailbox = match with_imap_timeout("IMAP SELECT", async {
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
    })
    .await
    {
        Ok(m) => m,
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

    let sync_initialized = store
        .is_folder_sync_initialized(&folder.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;

    let mut pre_reset_ids: Option<Vec<String>> = None;
    if let Some(remote_uv) = mailbox.uid_validity {
        if folder.uid_validity.is_some_and(|local_uv| local_uv != remote_uv) {
            pre_reset_ids = Some(
                store
                    .list_folder_message_ids(&folder.id)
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
        let watermark = resolve_remote_max_uid(session, mailbox.uid_next, mailbox.exists).await?;
        folder.last_uid = watermark;
        store
            .upsert_folder(&folder)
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
                let stream = with_imap_timeout("IMAP UID FLAGS INCREMENTAL", async {
                    session
                        .uid_fetch(&uid_range, "(UID FLAGS)")
                        .await
                        .map_err(|e| {
                            map_imap_err(
                                &format!("UID FLAGS incremental fetch failed for '{imap_name}'"),
                                e,
                            )
                        })
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP UID FLAGS INCREMENTAL",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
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
                let stream = with_imap_timeout("IMAP UID FLAGS CHANGEDSINCE", async {
                    session
                        .uid_fetch("1:*", &query)
                        .await
                        .map_err(|e| {
                            map_imap_err(
                                &format!("UID FLAGS CHANGEDSINCE failed for '{imap_name}'"),
                                e,
                            )
                        })
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP UID FLAGS CHANGEDSINCE",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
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
            let stream = with_imap_timeout("IMAP UID NEW CONDSTORE", async {
                session
                    .uid_fetch(&new_range, "(UID FLAGS)")
                    .await
                    .map_err(|e| {
                        map_imap_err(
                            &format!("UID FLAGS new-range fetch failed for '{imap_name}'"),
                            e,
                        )
                    })
            })
            .await?;
            collect_stream_with_idle_timeout(
                "IMAP UID NEW CONDSTORE",
                stream,
                IMAP_STREAM_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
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
        let expunged_ids: Vec<String> = if local_by_uid.is_empty() {
            Vec::new()
        } else {
            let live_uids = with_imap_timeout("IMAP UID SEARCH ALL", async {
                session
                    .uid_search("ALL")
                    .await
                    .map_err(|e| {
                        map_imap_err(&format!("UID SEARCH ALL failed for '{imap_name}'"), e)
                    })
            })
            .await?;
            if live_uids.is_empty() {
                return Err(FolderStepError::Other(ImapError::Protocol(format!(
                    "UID SEARCH ALL returned empty set for non-empty folder '{imap_name}' (exists={})",
                    mailbox.exists
                ))));
            }
            local_by_uid
                .iter()
                .filter(|(uid, _)| !live_uids.contains(uid))
                .map(|(_, (id, _, _))| id.clone())
                .collect()
        };

        if !flag_updates.is_empty() || !expunged_ids.is_empty() {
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
                for id in expunged_ids {
                    if let Some((_, rel)) = store
                        .delete_message_db_only(&id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?
                        && !rel.is_empty()
                    {
                        emls_to_unlink.push(rel);
                    }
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
    } else if mailbox.exists > 0 {
        let window_uids: Option<HashSet<u32>> = match cutoff_ts {
            Some(cutoff) => {
                window_applied = true;
                Some(search_window_uids(session, &imap_name, cutoff, mailbox.exists).await?)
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
                let stream = with_imap_timeout("IMAP UID FLAGS", async {
                    session
                        .uid_fetch(&uid_query, "(UID FLAGS)")
                        .await
                        .map_err(|e| map_imap_err(&format!("UID FLAGS fetch failed for '{imap_name}'"), e))
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP UID FLAGS",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                )
                .await?
            };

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

            let expunged_ids: Vec<String> = local_by_uid
                .iter()
                .filter(|(uid, _)| !remote_uids.contains(uid))
                .map(|(_, (id, _, _))| id.clone())
                .collect();

            if !flag_updates.is_empty() || !expunged_ids.is_empty() {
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
                    for id in expunged_ids {
                        if let Some((_, rel)) = store
                            .delete_message_db_only(&id)
                            .map_err(|e| ImapError::Protocol(e.to_string()))?
                            && !rel.is_empty()
                        {
                            emls_to_unlink.push(rel);
                        }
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
        }
    } else if !local_by_uid.is_empty() {
        let mut emls_to_unlink: Vec<String> = Vec::new();
        store
            .begin_tx()
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let clear_res = (|| -> Result<(), ImapError> {
            for (_, (id, _, _)) in local_by_uid {
                if let Some((_, rel)) = store
                    .delete_message_db_only(&id)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                    && !rel.is_empty()
                {
                    emls_to_unlink.push(rel);
                }
            }
            Ok(())
        })();
        match clear_res {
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
    )
    .await?;

    // Fail-closed: only prune un-rebound pre-reset rows after a complete, untruncated, full-scope sync.
    let can_prune_pre_reset = !truncated_incremental
        && !max_per_folder_truncated
        && !window_applied
        && cutoff_ts.is_none()
        && policy.time_window != SyncTimeWindow::NewOnly
        && policy.download_scope == SyncDownloadScope::Full
        && !disable_bodystructure
        && !had_partial_items;
    if can_prune_pre_reset && let Some(candidate_ids) = pre_reset_ids {
        let mut ghost_emls: Vec<String> = Vec::new();
        store
            .begin_tx()
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let prune_res = (|| -> Result<(), ImapError> {
            for id in candidate_ids {
                if store
                    .is_message_imap_uid_null(&id)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                    && let Some((_, rel)) = store
                        .delete_message_db_only(&id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?
                    && !rel.is_empty()
                {
                    ghost_emls.push(rel);
                }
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

    if !truncated_incremental {
        folder.last_uid = remote_max_uid;
    }
    store
        .upsert_folder(&folder)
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
        let _ = flush_pending_imap_ops_on_session(store, session, caps, &account.id).await;
    }
    Ok(true)
}

fn attachments_from_parsed_bs(
    msg_id: &str,
    parsed: &crate::bodystructure::ParsedBodyStructure,
) -> Vec<AttachmentMeta> {
    parsed
        .attachments
        .iter()
        .enumerate()
        .map(|(idx, spec)| AttachmentMeta {
            id: format!("{msg_id}_att_{idx}"),
            message_id: msg_id.to_string(),
            filename: spec.filename.clone(),
            content_type: spec.content_type.clone(),
            size_bytes: spec.octets,
            content_id: spec.content_id.clone(),
            part_index: idx,
            imap_section: Some(spec.section.clone()),
            is_cached: false,
            is_inline: spec.is_inline,
        })
        .collect()
}

fn infer_safe_inline_mime(content_type: &str, bytes: &[u8]) -> Option<&'static str> {
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("svg") {
        return None;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    match lower.as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        "image/bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn decode_body_spec_text(raw: &[u8], spec: &MimePartSpec) -> String {
    let decoded_bytes = decode_transfer_encoding(raw, &spec.encoding);
    decode_bytes_with_charset(&decoded_bytes, &spec.charset)
}

async fn fetch_body_sections_on_session<T>(
    session: &mut Session<T>,
    uid: u32,
    parsed_bs: &crate::bodystructure::ParsedBodyStructure,
    inline_limit_kb: u32,
) -> Result<Option<(String, Option<String>, String)>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut section_tokens: Vec<String> = Vec::new();
    let mut wanted_inline: Vec<&MimePartSpec> = Vec::new();

    if let Some(ref tp) = parsed_bs.text_plain {
        section_tokens.push(format!("BODY.PEEK[{}]", tp.section));
    }
    if let Some(ref th) = parsed_bs.text_html {
        section_tokens.push(format!("BODY.PEEK[{}]", th.section));
    }

    let inline_cap = u64::from(inline_limit_kb) * 1024;
    let mut inline_total_est = 0u64;
    for cid_part in &parsed_bs.inline_cids {
        if wanted_inline.len() >= 24 || inline_cap == 0 {
            break;
        }
        if cid_part.content_type.to_ascii_lowercase().contains("svg") {
            continue;
        }
        if cid_part.octets <= inline_cap
            && inline_total_est.saturating_add(cid_part.octets) <= 8 * 1024 * 1024
        {
            inline_total_est += cid_part.octets;
            section_tokens.push(format!("BODY.PEEK[{}]", cid_part.section));
            wanted_inline.push(cid_part);
        }
    }

    if section_tokens.is_empty() {
        return Ok(None);
    }

    let query = format!("(UID {})", section_tokens.join(" "));
    let uid_str = uid.to_string();
    let fetches: Vec<_> = {
        let stream = with_imap_timeout("IMAP UID BODY SECTIONS", async {
            session
                .uid_fetch(&uid_str, &query)
                .await
                .map_err(|e| map_imap_err("UID BODY sections fetch failed", e))
        })
        .await?;
        collect_stream_with_idle_timeout(
            "IMAP UID BODY SECTIONS",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
        )
        .await?
    };

    let mut plain_text: Option<String> = None;
    let mut raw_html: Option<String> = None;
    let mut cid_map: HashMap<String, String> = HashMap::new();

    for item in fetches {
        if item.uid != Some(uid) {
            continue;
        }
        if plain_text.is_none()
            && let Some(ref tp) = parsed_bs.text_plain
            && let Some(path) = section_str_to_path(&tp.section)
            && let Some(raw) = item.section(&path)
        {
            plain_text = Some(decode_body_spec_text(raw, tp));
        }
        if raw_html.is_none()
            && let Some(ref th) = parsed_bs.text_html
            && let Some(path) = section_str_to_path(&th.section)
            && let Some(raw) = item.section(&path)
        {
            raw_html = Some(decode_body_spec_text(raw, th));
        }
        for spec in &wanted_inline {
            let Some(ref cid) = spec.content_id else { continue };
            if cid_map.contains_key(cid) {
                continue;
            }
            if let Some(path) = section_str_to_path(&spec.section)
                && let Some(raw) = item.section(&path)
            {
                let decoded = decode_transfer_encoding(raw, &spec.encoding);
                if let Some(mime) = infer_safe_inline_mime(&spec.content_type, &decoded) {
                    cid_map.insert(
                        cid.clone(),
                        format!("data:{mime};base64,{}", STANDARD.encode(&decoded)),
                    );
                }
            }
        }
    }

    if plain_text.is_none() && raw_html.is_none() {
        return Ok(None);
    }

    let html_body = raw_html.map(|h| {
        if cid_map.is_empty() {
            h
        } else {
            resolve_cid_images(&h, &cid_map)
        }
    });
    let text_body = plain_text.unwrap_or_else(|| {
        html_body
            .as_deref()
            .map(strip_html_tags_for_text)
            .unwrap_or_default()
    });
    let compact: String = text_body.split_whitespace().collect::<Vec<_>>().join(" ");
    let snippet: String = compact.chars().take(140).collect();
    Ok(Some((text_body, html_body, snippet)))
}

#[allow(clippy::too_many_arguments)]
async fn fetch_and_store_uids_with_policy_inner<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    folder: &Folder,
    display_name: &str,
    target_uids: &[u32],
    policy: &AccountSyncPolicy,
    disable_bodystructure: bool,
    suppress_notifications: bool,
    mark_manually_fetched: bool,
    folder_index: usize,
    folder_total: usize,
    on_progress: Option<SyncProgressCallback<'_>>,
    summary: &mut SyncSummary,
) -> Result<(bool, bool), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if target_uids.is_empty() {
        return Ok((false, false));
    }

    struct PendingFilterWriteback {
        msg_id: String,
        uid: u32,
        is_read: Option<bool>,
        is_starred: Option<bool>,
        target_imap: Option<String>,
    }

    struct PartialResolvedItem {
        uid: u32,
        detail: MessageDetail,
    }

    let mut filter_writebacks_enqueued = false;
    let mut had_partial_items = false;
    let fast_full_only =
        policy.download_scope == SyncDownloadScope::Full && policy.max_auto_download_mb == 0;
    let total_uids = target_uids.len();

    for (chunk_idx, chunk) in target_uids.chunks(SYNC_BATCH_SIZE).enumerate() {
        emit_progress(
            on_progress,
            SyncProgressEvent {
                account_id: account.id.clone(),
                stage: "fetching".to_string(),
                folder_name: Some(display_name.to_string()),
                folder_index,
                folder_total,
                fetched: (chunk_idx * SYNC_BATCH_SIZE + chunk.len()).min(total_uids),
                total: total_uids,
                ..SyncProgressEvent::default()
            },
        );
        let uid_set = format_uid_set(chunk);

        let mut full_fetch_uids: Vec<u32> = Vec::new();
        let mut partial_items: Vec<PartialResolvedItem> = Vec::new();

        if fast_full_only {
            full_fetch_uids.extend_from_slice(chunk);
        } else {
            let fetch_items = if disable_bodystructure {
                "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER])"
            } else {
                "(UID FLAGS RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])"
            };
            let meta_fetches: Vec<_> = {
                let stream = with_imap_timeout("IMAP UID HEADER BODYSTRUCTURE", async {
                    session
                        .uid_fetch(&uid_set, fetch_items)
                        .await
                        .map_err(|e| map_imap_err("UID HEADER/BODYSTRUCTURE fetch failed", e))
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP UID HEADER BODYSTRUCTURE",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                )
                .await?
            };

            let max_bytes_cap = u64::from(policy.max_auto_download_mb) * 1024 * 1024;
            for item in meta_fetches {
                let Some(uid) = item.uid else { continue };
                let raw_hdr = item.header().unwrap_or_default();
                let (is_read, is_starred) = flags_to_bools(item.flags());
                let size_bytes = u64::from(item.size.unwrap_or(0));
                let has_bs = !disable_bodystructure && item.bodystructure().is_some();
                let parsed_bs = if has_bs {
                    item.bodystructure()
                        .map(parse_bodystructure)
                        .unwrap_or_default()
                } else {
                    crate::bodystructure::ParsedBodyStructure::default()
                };

                let can_fetch_full_eml = if disable_bodystructure {
                    policy.download_scope == SyncDownloadScope::Full
                        && (max_bytes_cap == 0 || size_bytes <= max_bytes_cap)
                } else {
                    match policy.download_scope {
                        SyncDownloadScope::HeadersOnly => false,
                        // Conservative: if server omitted BODYSTRUCTURE, stay headers_only instead of downloading full .eml.
                        SyncDownloadScope::BodyOnly => has_bs && parsed_bs.attachments.is_empty(),
                        SyncDownloadScope::Full => max_bytes_cap == 0 || size_bytes <= max_bytes_cap,
                    }
                };

                if can_fetch_full_eml {
                    full_fetch_uids.push(uid);
                    continue;
                }

                let msg_id = format!("msg_{}", Uuid::new_v4().simple());
                let attachments = attachments_from_parsed_bs(&msg_id, &parsed_bs);
                let mut detail = parse_header_only_bytes_with_imap_host(
                    raw_hdr,
                    ParseEmlParams {
                        id: msg_id,
                        account_id: &account.id,
                        folder_id: &folder.id,
                        imap_uid: Some(uid),
                        eml_rel_path: String::new(),
                        content_sha256: String::new(),
                        is_read,
                        is_starred,
                    },
                    if size_bytes > 0 {
                        size_bytes
                    } else {
                        raw_hdr.len() as u64
                    },
                    attachments,
                    Some(account.imap_host.as_str()),
                );

                if has_bs
                    && policy.download_scope != SyncDownloadScope::HeadersOnly
                    && let Some((text_body, html_body, snippet)) = fetch_body_sections_on_session(
                        session,
                        uid,
                        &parsed_bs,
                        policy.download_inline_images_kb,
                    )
                    .await?
                {
                    detail.text_body = text_body;
                    detail.html_body = html_body;
                    detail.header.snippet = snippet;
                    detail.header.sync_state = MessageSyncState::BodyOnly;
                }

                had_partial_items = true;
                partial_items.push(PartialResolvedItem { uid, detail });
            }
        }

        let full_fetches: Vec<_> = if full_fetch_uids.is_empty() {
            Vec::new()
        } else {
            let full_set = format_uid_set(&full_fetch_uids);
            let stream = with_imap_timeout("IMAP UID BODY.PEEK[]", async {
                session
                    .uid_fetch(&full_set, "(UID FLAGS BODY.PEEK[])")
                    .await
                    .map_err(|e| map_imap_err("UID BODY.PEEK[] failed", e))
            })
            .await?;
            collect_stream_with_idle_timeout(
                "IMAP UID BODY.PEEK[]",
                stream,
                IMAP_BODY_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
            )
            .await?
        };

        let mut pending_filter_ops: Vec<PendingFilterWriteback> = Vec::new();
        let mut deferred_eml_moves: Vec<rustyfox_storage::PendingEmlMove> = Vec::new();
        let mut written_emls: Vec<String> = Vec::new();
        store
            .begin_tx()
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let batch_res = (|| -> Result<(), ImapError> {
            for item in full_fetches {
                let Some(uid) = item.uid else { continue };
                let Some(raw_eml) = item.body() else { continue };
                let (is_read, is_starred) = flags_to_bools(item.flags());
                let msg_id = format!("msg_{}", Uuid::new_v4().simple());
                let mut detail = parse_eml_bytes_with_imap_host(
                    raw_eml,
                    ParseEmlParams {
                        id: msg_id.clone(),
                        account_id: &account.id,
                        folder_id: &folder.id,
                        imap_uid: Some(uid),
                        eml_rel_path: String::new(),
                        content_sha256: String::new(),
                        is_read,
                        is_starred,
                    },
                    Some(account.imap_host.as_str()),
                );

                let raw_sha256 = hex_sha256(raw_eml);
                if store
                    .rebind_imap_uid_if_duplicate(
                        &folder.id,
                        detail.header.rfc_message_id.as_deref(),
                        Some(&raw_sha256),
                        uid,
                        is_read,
                        is_starred,
                    )
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                {
                    continue;
                }

                let (eml_rel_path, content_sha256) = eml_store
                    .write_eml(&account.id, display_name, detail.header.date_ts, &msg_id, raw_eml)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                written_emls.push(eml_rel_path.clone());
                detail.header.eml_rel_path = eml_rel_path;
                detail.header.content_sha256 = content_sha256;
                detail.header.sync_state = MessageSyncState::Full;

                store
                    .insert_message(&detail)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                if mark_manually_fetched {
                    store
                        .mark_message_manually_fetched(&detail.header.id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                }

                let mut notify_candidate = !suppress_notifications
                    && folder.role == FolderRole::Inbox
                    && folder.last_uid > 0
                    && !is_read;
                if folder.role == FolderRole::Inbox
                    && let Ok((plan, target_fld, pending_move)) =
                        store.apply_filters_to_message_deferred(&detail.header.id, false)
                    && plan.has_matches()
                {
                    summary.filters_matched += 1;
                    if let Some(mv) = pending_move {
                        deferred_eml_moves.push(mv);
                    }
                    if plan.mark_read
                        || plan.move_to_trash
                        || plan.move_to_junk
                        || plan.archive
                        || target_fld.is_some()
                    {
                        notify_candidate = false;
                    }
                    let read_opt = if plan.mark_read {
                        Some(true)
                    } else if plan.mark_unread {
                        Some(false)
                    } else {
                        None
                    };
                    let star_opt = plan.star.then_some(true);
                    let move_target = target_fld
                        .filter(|f| f.imap_name != folder.imap_name)
                        .map(|f| f.imap_name);
                    if read_opt.is_some() || star_opt.is_some() || move_target.is_some() {
                        pending_filter_ops.push(PendingFilterWriteback {
                            msg_id: detail.header.id.clone(),
                            uid,
                            is_read: read_opt,
                            is_starred: star_opt,
                            target_imap: move_target,
                        });
                    }
                }
                if notify_candidate {
                    summary.newly_fetched_inbox_ids.push(detail.header.id.clone());
                }
                summary.messages_fetched += 1;
            }

            for PartialResolvedItem { uid, detail } in partial_items {
                if store
                    .rebind_imap_uid_if_duplicate(
                        &folder.id,
                        detail.header.rfc_message_id.as_deref(),
                        None,
                        uid,
                        detail.header.is_read,
                        detail.header.is_starred,
                    )
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                {
                    continue;
                }
                store
                    .insert_message(&detail)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                if mark_manually_fetched {
                    store
                        .mark_message_manually_fetched(&detail.header.id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                }
                let mut notify_candidate = !suppress_notifications
                    && folder.role == FolderRole::Inbox
                    && folder.last_uid > 0
                    && !detail.header.is_read;
                if folder.role == FolderRole::Inbox
                    && let Ok((plan, target_fld, pending_move)) =
                        store.apply_filters_to_message_deferred(&detail.header.id, false)
                    && plan.has_matches()
                {
                    summary.filters_matched += 1;
                    if let Some(mv) = pending_move {
                        deferred_eml_moves.push(mv);
                    }
                    if plan.mark_read
                        || plan.move_to_trash
                        || plan.move_to_junk
                        || plan.archive
                        || target_fld.is_some()
                    {
                        notify_candidate = false;
                    }
                    let read_opt = if plan.mark_read {
                        Some(true)
                    } else if plan.mark_unread {
                        Some(false)
                    } else {
                        None
                    };
                    let star_opt = plan.star.then_some(true);
                    let move_target = target_fld
                        .filter(|f| f.imap_name != folder.imap_name)
                        .map(|f| f.imap_name);
                    if read_opt.is_some() || star_opt.is_some() || move_target.is_some() {
                        pending_filter_ops.push(PendingFilterWriteback {
                            msg_id: detail.header.id.clone(),
                            uid,
                            is_read: read_opt,
                            is_starred: star_opt,
                            target_imap: move_target,
                        });
                    }
                }
                if notify_candidate {
                    summary.newly_fetched_inbox_ids.push(detail.header.id.clone());
                }
                summary.messages_fetched += 1;
            }

            for op in pending_filter_ops {
                if op.is_read.is_some() || op.is_starred.is_some() {
                    let payload = serde_json::json!({
                        "is_read": op.is_read,
                        "is_starred": op.is_starred,
                    })
                    .to_string();
                    store
                        .enqueue_imap_op_for_message(
                            &account.id,
                            "set_flags",
                            &folder.imap_name,
                            None,
                            op.uid,
                            &payload,
                            "",
                            Some(&op.msg_id),
                        )
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    filter_writebacks_enqueued = true;
                }
                if let Some(target_imap) = op.target_imap {
                    store
                        .enqueue_imap_op_for_message(
                            &account.id,
                            "move",
                            &folder.imap_name,
                            Some(&target_imap),
                            op.uid,
                            "{}",
                            "",
                            Some(&op.msg_id),
                        )
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    filter_writebacks_enqueued = true;
                }
            }

            Ok(())
        })();

        match batch_res.and_then(|()| {
            store
                .commit_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))
        }) {
            Ok(()) => {
                store.apply_pending_eml_moves(&deferred_eml_moves);
            }
            Err(e) => {
                let _ = store.rollback_tx();
                for rel in written_emls {
                    let _ = eml_store.delete_eml(&rel);
                }
                return Err(e);
            }
        }
    }

    Ok((filter_writebacks_enqueued, had_partial_items))
}

/// On-demand hydration of a `headers_only` or `body_only` IMAP message into `body_only` or full `.eml` SSOT.
pub async fn hydrate_message_from_imap(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    message_id: &str,
    download_full: bool,
) -> Result<MessageDetail, ImapError> {
    let mut existing = store
        .get_message_detail(message_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .ok_or_else(|| ImapError::Protocol(format!("message not found: {message_id}")))?;
    if existing.header.sync_state == MessageSyncState::Full && !existing.header.eml_rel_path.is_empty() {
        return Ok(existing);
    }
    let mut folder = store
        .get_folder(&existing.header.folder_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .ok_or_else(|| ImapError::Protocol("folder not found for message".into()))?;
    if existing.header.imap_uid.is_none() {
        let Some((_, origin_imap, origin_uid)) = store
            .get_pending_move_origin(&existing.header.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
        else {
            return Err(ImapError::Protocol(
                "cannot hydrate offline message without IMAP UID".into(),
            ));
        };
        existing.header.imap_uid = Some(origin_uid);
        folder.imap_name = origin_imap;
    }
    let policy = store
        .get_account_sync_policy(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;

    let client = connect_imap_tls(account).await?;
    let (mut session, _caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let mut reconnector = TlsAccountReconnector { account, password };
    let res = hydrate_message_with_reconnect(
        store,
        eml_store,
        account,
        &mut session,
        &existing,
        &folder,
        &policy,
        download_full,
        Some(&mut reconnector),
    )
    .await;
    logout_with_timeout(&mut session).await;
    res
}

#[allow(clippy::too_many_arguments)]
async fn hydrate_message_with_reconnect<T, R>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    policy: &AccountSyncPolicy,
    download_full: bool,
    mut reconnector: Option<&mut R>,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    match hydrate_message_on_session(
        store,
        eml_store,
        account,
        session,
        existing,
        folder,
        policy,
        download_full,
    )
    .await
    {
        Ok(detail) => Ok(detail),
        Err(err)
            if !download_full
                && (is_bodystructure_missing_or_empty(&err)
                    || (is_bodystructure_parse_error(&err) && reconnector.is_some())) =>
        {
            let cap = if policy.max_auto_download_mb > 0 {
                u64::from(policy.max_auto_download_mb) * 1024 * 1024
            } else {
                BS_FALLBACK_AUTO_HYDRATE_CAP_BYTES
            };
            if existing.header.size_bytes > cap {
                return Err(ImapError::Protocol(format!(
                    "BODYSTRUCTURE unsupported by server and message size ({} bytes) exceeds auto-hydration cap ({} bytes); please download full message",
                    existing.header.size_bytes, cap
                )));
            }
            if is_bodystructure_parse_error(&err) {
                eprintln!(
                    "[imap] hydrate BODYSTRUCTURE failed for message {}, reconnecting with full fetch fallback: {err}",
                    existing.header.id
                );
                let (new_sess, _caps) = reconnector.as_mut().expect("checked is_some").reconnect().await?;
                *session = new_sess;
            } else {
                eprintln!(
                    "[imap] hydrate BODYSTRUCTURE missing/empty for message {}, falling back to full fetch on current session: {err}",
                    existing.header.id
                );
            }
            hydrate_message_on_session(
                store,
                eml_store,
                account,
                session,
                existing,
                folder,
                policy,
                true,
            )
            .await
        }
        Err(err) => Err(err),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn hydrate_message_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    policy: &AccountSyncPolicy,
    download_full: bool,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let Some(uid) = existing.header.imap_uid else {
        return Err(ImapError::Protocol(
            "cannot hydrate offline message without IMAP UID".into(),
        ));
    };
    let mailbox = with_imap_timeout("IMAP SELECT HYDRATE", async {
        session
            .select(&folder.imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{}' failed", folder.imap_name), e))
    })
    .await?;
    if let (Some(expected_uv), Some(actual_uv)) = (folder.uid_validity, mailbox.uid_validity)
        && expected_uv != actual_uv
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{}' (local={}, server={}); sync folder before hydrating",
            folder.imap_name, expected_uv, actual_uv
        )));
    }

    let uid_str = uid.to_string();
    let message_id = existing.header.id.as_str();
    if download_full {
        let fetches: Vec<_> = {
            let stream = with_imap_timeout("IMAP UID HYDRATE FULL", async {
                session
                    .uid_fetch(&uid_str, "(UID FLAGS BODY.PEEK[])")
                    .await
                    .map_err(|e| map_imap_err("UID BODY.PEEK[] hydrate failed", e))
            })
            .await?;
            collect_stream_with_idle_timeout(
                "IMAP UID HYDRATE FULL",
                stream,
                IMAP_BODY_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
            )
            .await?
        };
        let item = fetches
            .into_iter()
            .find(|f| f.uid == Some(uid) && f.body().is_some())
            .ok_or_else(|| ImapError::Protocol(format!("UID {uid} missing on IMAP server")))?;
        let raw_eml = item
            .body()
            .ok_or_else(|| ImapError::Protocol("empty BODY[] during hydration".into()))?;
        let folder_seg = if !folder.display_name.trim().is_empty() {
            folder.display_name.as_str()
        } else {
            folder.imap_name.as_str()
        };
        let mut parsed = parse_eml_bytes_with_imap_host(
            raw_eml,
            ParseEmlParams {
                id: existing.header.id.clone(),
                account_id: &account.id,
                folder_id: &folder.id,
                imap_uid: Some(uid),
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: existing.header.is_read,
                is_starred: existing.header.is_starred,
            },
            Some(account.imap_host.as_str()),
        );
        let (eml_rel_path, content_sha256) = eml_store
            .write_eml(&account.id, folder_seg, parsed.header.date_ts, message_id, raw_eml)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        parsed.header.eml_rel_path = eml_rel_path;
        parsed.header.content_sha256 = content_sha256;
        parsed.header.sync_state = MessageSyncState::Full;
        if let Err(e) = store.upgrade_message_to_full(message_id, &parsed) {
            let _ = eml_store.delete_eml(&parsed.header.eml_rel_path);
            return Err(ImapError::Protocol(e.to_string()));
        }
        store
            .get_message_detail(message_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
            .ok_or_else(|| ImapError::Protocol("message disappeared after hydration".into()))
    } else {
        let fetches: Vec<_> = {
            let stream = with_imap_timeout("IMAP UID BODYSTRUCTURE HYDRATE", async {
                session
                    .uid_fetch(&uid_str, "(UID BODYSTRUCTURE)")
                    .await
                    .map_err(|e| map_imap_err("UID BODYSTRUCTURE hydrate failed", e))
            })
            .await?;
            collect_stream_with_idle_timeout(
                "IMAP UID BODYSTRUCTURE HYDRATE",
                stream,
                IMAP_STREAM_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
            )
            .await?
        };
        let bs_item = fetches
            .into_iter()
            .find(|f| f.uid == Some(uid) && f.bodystructure().is_some())
            .ok_or_else(|| ImapError::Protocol("missing BODYSTRUCTURE on server".into()))?;
        let parsed_bs = parse_bodystructure(bs_item.bodystructure().expect("checked"));
        let Some((text_body, html_body, snippet)) = fetch_body_sections_on_session(
            session,
            uid,
            &parsed_bs,
            policy.download_inline_images_kb,
        )
        .await?
        else {
            return Err(ImapError::Protocol(
                "IMAP server returned no body sections; keeping message as headers_only".into(),
            ));
        };
        let refreshed_atts = attachments_from_parsed_bs(message_id, &parsed_bs);
        store
            .upgrade_message_to_body_only(
                message_id,
                &text_body,
                html_body.as_deref(),
                &snippet,
                Some(&refreshed_atts),
            )
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        store
            .get_message_detail(message_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
            .ok_or_else(|| ImapError::Protocol("message disappeared after body hydration".into()))
    }
}

/// On-demand download of a single uncached attachment part via `BODY.PEEK[<section>]`.
pub async fn fetch_imap_attachment_section(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
) -> Result<Vec<u8>, ImapError> {
    let client = connect_imap_tls(account).await?;
    let (mut session, _caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let mut reconnector = TlsAccountReconnector { account, password };
    let res = fetch_imap_attachment_section_with_reconnect(
        &mut session,
        folder_imap_name,
        expected_uid_validity,
        uid,
        imap_section,
        Some(&mut reconnector),
    )
    .await;
    logout_with_timeout(&mut session).await;
    res
}

async fn fetch_imap_attachment_section_with_reconnect<T, R>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
    mut reconnector: Option<&mut R>,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    match fetch_imap_attachment_section_on_session(
        session,
        folder_imap_name,
        expected_uid_validity,
        uid,
        imap_section,
    )
    .await
    {
        Ok(bytes) => Ok(bytes),
        Err(err) if is_bodystructure_parse_error(&err) && reconnector.is_some() => {
            eprintln!(
                "[imap] attachment BODYSTRUCTURE failed for UID {uid} section {imap_section}, reconnecting with .MIME header fallback: {err}"
            );
            let (new_sess, _caps) = reconnector.as_mut().expect("checked is_some").reconnect().await?;
            *session = new_sess;
            fetch_imap_attachment_section_no_bs_on_session(
                session,
                folder_imap_name,
                expected_uid_validity,
                uid,
                imap_section,
            )
            .await
        }
        Err(err) => Err(err),
    }
}

async fn fetch_imap_attachment_section_no_bs_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let sec_path = section_str_to_path(imap_section)
        .ok_or_else(|| ImapError::Protocol(format!("invalid IMAP section '{imap_section}'")))?;
    let mime_path = section_str_to_mime_path(imap_section)
        .ok_or_else(|| ImapError::Protocol(format!("invalid IMAP section '{imap_section}'")))?;
    let mailbox = with_imap_timeout("IMAP SELECT ATT FALLBACK", async {
        session
            .select(folder_imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))
    })
    .await?;
    if let (Some(expected_uv), Some(actual_uv)) = (expected_uid_validity, mailbox.uid_validity)
        && expected_uv != actual_uv
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{folder_imap_name}' (local={expected_uv}, server={actual_uv}); sync folder before downloading attachment"
        )));
    }

    let uid_str = uid.to_string();
    let query = format!("(UID BODY.PEEK[{imap_section}.MIME] BODY.PEEK[{imap_section}])");
    let fetches: Vec<_> = {
        let stream = with_imap_timeout("IMAP UID FETCH ATT FALLBACK", async {
            session
                .uid_fetch(&uid_str, &query)
                .await
                .map_err(|e| map_imap_err("UID attachment fallback fetch failed", e))
        })
        .await?;
        collect_stream_with_idle_timeout(
            "IMAP UID FETCH ATT FALLBACK",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
        )
        .await?
    };
    let item = fetches
        .into_iter()
        .find(|f| f.uid == Some(uid) && f.section(&sec_path).is_some())
        .ok_or_else(|| ImapError::Protocol(format!("attachment section {imap_section} not returned")))?;
    let encoding = item
        .section(&mime_path)
        .and_then(parse_mime_transfer_encoding)
        .unwrap_or_else(|| "8bit".to_string());
    let raw = item.section(&sec_path).expect("checked");
    Ok(decode_transfer_encoding(raw, &encoding))
}

pub(crate) async fn fetch_imap_attachment_section_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let sec_path = section_str_to_path(imap_section)
        .ok_or_else(|| ImapError::Protocol(format!("invalid IMAP section '{imap_section}'")))?;
    let mailbox = with_imap_timeout("IMAP SELECT ATT", async {
        session
            .select(folder_imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))
    })
    .await?;
    if let (Some(expected_uv), Some(actual_uv)) = (expected_uid_validity, mailbox.uid_validity)
        && expected_uv != actual_uv
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{folder_imap_name}' (local={expected_uv}, server={actual_uv}); sync folder before downloading attachment"
        )));
    }

    let uid_str = uid.to_string();
    let query = format!("(UID BODYSTRUCTURE BODY.PEEK[{imap_section}])");
    let fetches: Vec<_> = {
        let stream = with_imap_timeout("IMAP UID FETCH ATT SECTION", async {
            session
                .uid_fetch(&uid_str, &query)
                .await
                .map_err(|e| map_imap_err("UID attachment section fetch failed", e))
        })
        .await?;
        collect_stream_with_idle_timeout(
            "IMAP UID FETCH ATT SECTION",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
        )
        .await?
    };

    let item = fetches
        .into_iter()
        .find(|f| f.uid == Some(uid) && f.section(&sec_path).is_some())
        .ok_or_else(|| ImapError::Protocol(format!("attachment section {imap_section} not returned")))?;
    let encoding = item
        .bodystructure()
        .and_then(|bs| find_encoding_for_section(bs, imap_section))
        .unwrap_or_else(|| "8bit".to_string());
    let raw = item.section(&sec_path).expect("checked");
    Ok(decode_transfer_encoding(raw, &encoding))
}

/// Temporarily fetch older messages in a folder beyond the configured time window without changing policy.
pub async fn sync_folder_older_messages(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    folder_id: &str,
    limit: usize,
) -> Result<SyncSummary, ImapError> {
    if account.kind != AccountKind::Imap {
        return Ok(SyncSummary::default());
    }
    let folder = store
        .get_folder(folder_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .ok_or_else(|| ImapError::Protocol(format!("folder not found: {folder_id}")))?;
    if folder.account_id != account.id {
        return Err(ImapError::Protocol(format!(
            "folder '{folder_id}' does not belong to account '{}'",
            account.id
        )));
    }
    let policy = store
        .get_account_sync_policy(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let (oldest_date, min_uid_opt) = store
        .get_oldest_folder_date_and_uid(folder_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let local_rows = store
        .list_folder_uid_states(folder_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let local_uids: HashSet<u32> = local_rows.into_iter().map(|(_, u, _, _)| u).collect();

    let client = connect_imap_tls(account).await?;
    let (mut session, caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let res = sync_folder_older_on_session(
        store,
        eml_store,
        account,
        &mut session,
        &caps,
        &folder,
        &policy,
        oldest_date,
        min_uid_opt,
        &local_uids,
        limit,
    )
    .await;
    logout_with_timeout(&mut session).await;
    store
        .refresh_folder_unread_count(folder_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    res
}

#[allow(clippy::too_many_arguments)]
async fn sync_folder_older_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    folder: &Folder,
    policy: &AccountSyncPolicy,
    oldest_date: Option<i64>,
    min_uid_opt: Option<u32>,
    local_uids: &HashSet<u32>,
    limit: usize,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mailbox = with_imap_timeout("IMAP SELECT OLDER", async {
        session
            .select(&folder.imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{}' failed", folder.imap_name), e))
    })
    .await?;

    if let Some(remote_uv) = mailbox.uid_validity
        && folder.uid_validity.is_some_and(|local_uv| local_uv != remote_uv)
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{}' ({:?} -> {remote_uv}); run a full sync before loading older messages",
            folder.imap_name, folder.uid_validity
        )));
    }

    let mut older_uids: Vec<u32> = Vec::new();
    if mailbox.exists > 0 {
        if let Some(oldest_ts) = oldest_date {
            let before_str = format_imap_date_utc(oldest_ts.saturating_add(86_400));
            if let Ok(found) = with_imap_timeout("IMAP UID SEARCH BEFORE", async {
                session
                    .uid_search(&format!("BEFORE {before_str}"))
                    .await
                    .map_err(|e| map_imap_err("UID SEARCH BEFORE failed", e))
            })
            .await
            {
                older_uids.extend(found.into_iter().filter(|u| !local_uids.contains(u)));
            }
        }
        if older_uids.is_empty() {
            let fallback_range = match min_uid_opt {
                Some(min_u) if min_u > 1 => Some(format!("1:{}", min_u - 1)),
                Some(_) => None,
                None => Some("1:*".to_string()),
            };
            if let Some(range) = fallback_range {
                let metas: Vec<_> = {
                    let stream = with_imap_timeout("IMAP UID OLDER FALLBACK", async {
                        session
                            .uid_fetch(&range, "(UID)")
                            .await
                            .map_err(|e| map_imap_err("UID OLDER fetch failed", e))
                    })
                    .await?;
                    collect_stream_with_idle_timeout(
                        "IMAP UID OLDER FALLBACK",
                        stream,
                        IMAP_STREAM_IDLE_TIMEOUT,
                        IMAP_STREAM_MAX_TOTAL,
                    )
                    .await?
                };
                older_uids.extend(
                    metas
                        .into_iter()
                        .filter_map(|m| m.uid)
                        .filter(|u| !local_uids.contains(u)),
                );
            }
        }
    }

    older_uids.sort_unstable_by(|a, b| b.cmp(a));
    if limit > 0 && older_uids.len() > limit {
        older_uids.truncate(limit);
    }

    let mut summary = SyncSummary {
        account_id: account.id.clone(),
        folders_synced: 1,
        messages_fetched: 0,
        filters_matched: 0,
        newly_fetched_inbox_ids: Vec::new(),
    };
    let display_name = if !folder.display_name.trim().is_empty() {
        folder.display_name.clone()
    } else {
        folder.imap_name.clone()
    };
    let (writebacks_enqueued, _) = fetch_and_store_uids_with_policy_inner(
        store,
        eml_store,
        account,
        session,
        folder,
        &display_name,
        &older_uids,
        policy,
        false,
        true,
        true,
        1,
        1,
        None,
        &mut summary,
    )
    .await?;

    if writebacks_enqueued {
        let _ = flush_pending_imap_ops_on_session(store, session, caps, &account.id).await;
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_imap::Client;
    use rustyfox_core::model::TlsMode;
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
    };

    #[derive(Clone)]
    struct MockMsg {
        uid: u32,
        seen: bool,
        flagged: bool,
        raw: Vec<u8>,
    }

    #[derive(Default)]
    struct MockInboxState {
        uid_validity: u32,
        msgs: Vec<MockMsg>,
        fail_uid_fetch_no: bool,
        drop_on_uid_fetch: bool,
        fail_select_folders: HashSet<String>,
        fail_uid_store_uids: HashSet<u32>,
        recorded_store_cmds: Vec<String>,
        recorded_cmds: Vec<String>,
        echo_highest_on_empty_range: bool,
        since_uids: Option<HashSet<u32>>,
        bodystructure_by_uid: HashMap<u32, String>,
        sections_by_uid: HashMap<(u32, String), Vec<u8>>,
    }

    async fn spawn_stateful_sync_server(state: Arc<Mutex<MockInboxState>>) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let state = state.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE ID] Mock Sync\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else { break };
                        if n == 0 { break; }
                        let trimmed = line.trim();
                        state.lock().unwrap().recorded_cmds.push(trimmed.to_string());
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");

                        match cmd.as_str() {
                            "LOGIN" => {
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 IDLE ID\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                            }
                            "ID" => {
                                let _ = wr.write_all(format!("* ID NIL\r\n{tag} OK ID\r\n").as_bytes()).await;
                            }
                            "LIST" => {
                                let _ = wr.write_all(format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await;
                            }
                            "SELECT" => {
                                let folder_arg = rest.trim().trim_matches('"');
                                let (fail_sel, uv, exists) = {
                                    let st = state.lock().unwrap();
                                    (
                                        st.fail_select_folders.contains(folder_arg),
                                        st.uid_validity,
                                        st.msgs.len(),
                                    )
                                };
                                if fail_sel {
                                    let _ = wr.write_all(format!("{tag} NO Mailbox does not exist\r\n").as_bytes()).await;
                                    continue;
                                }
                                let resp = format!(
                                    "* {exists} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY {uv}] ok\r\n{tag} OK [READ-WRITE] SELECT\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "UID" => {
                                // rest looks like: FETCH <set> (<items>) | STORE <set> ...
                                let mut rparts = rest.splitn(3, ' ');
                                let sub = rparts.next().unwrap_or("").to_ascii_uppercase();
                                let uid_set = rparts.next().unwrap_or("");
                                let items = rparts.next().unwrap_or("");
                                if sub == "SEARCH" {
                                    let since_uids = state.lock().unwrap().since_uids.clone();
                                    let all_msgs = state.lock().unwrap().msgs.clone();
                                    let matched: Vec<String> = match since_uids {
                                        Some(ref s) => all_msgs
                                            .iter()
                                            .filter(|m| s.contains(&m.uid))
                                            .map(|m| m.uid.to_string())
                                            .collect(),
                                        None => all_msgs.iter().map(|m| m.uid.to_string()).collect(),
                                    };
                                    let search_line = if matched.is_empty() {
                                        "* SEARCH\r\n".to_string()
                                    } else {
                                        format!("* SEARCH {}\r\n", matched.join(" "))
                                    };
                                    let _ = wr.write_all(search_line.as_bytes()).await;
                                    let _ = wr.write_all(format!("{tag} OK UID SEARCH completed\r\n").as_bytes()).await;
                                } else if sub == "FETCH" {
                                    let (fail_no, drop_conn, echo_highest, snapshot, bs_map, sec_map) = {
                                        let st = state.lock().unwrap();
                                        (
                                            st.fail_uid_fetch_no,
                                            st.drop_on_uid_fetch,
                                            st.echo_highest_on_empty_range,
                                            st.msgs.clone(),
                                            st.bodystructure_by_uid.clone(),
                                            st.sections_by_uid.clone(),
                                        )
                                    };
                                    let items_upper = items.to_ascii_uppercase();
                                    if drop_conn && !items_upper.contains("BODY") {
                                        break;
                                    }
                                    if fail_no && !items_upper.contains("BODY") {
                                        let _ = wr
                                            .write_all(format!("{tag} NO UID FETCH temporary failure\r\n").as_bytes())
                                            .await;
                                        continue;
                                    }
                                    let want_full_body = items_upper.contains("BODY.PEEK[]") || items_upper.contains("BODY[]");
                                    let want_header = items_upper.contains("BODY.PEEK[HEADER]") || items_upper.contains("BODY[HEADER]");
                                    let want_bs = items_upper.contains("BODYSTRUCTURE");
                                    let want_size = items_upper.contains("RFC822.SIZE");
                                    let mut requested_sections: Vec<String> = Vec::new();
                                    let mut scan = items;
                                    while let Some(idx) = scan.to_ascii_uppercase().find("BODY.PEEK[") {
                                        let after = &scan[idx + "BODY.PEEK[".len()..];
                                        if let Some(end) = after.find(']') {
                                            let sec = &after[..end];
                                            if !sec.is_empty() && !sec.eq_ignore_ascii_case("HEADER") {
                                                requested_sections.push(sec.to_string());
                                            }
                                            scan = &after[end + 1..];
                                        } else {
                                            break;
                                        }
                                    }

                                    let mut allowed_uids = parse_uid_set_for_mock(uid_set, &snapshot);
                                    if echo_highest && allowed_uids.is_empty() && let Some(last) = snapshot.last() {
                                        // Simulate RFC 3501 server behavior returning the highest UID for `N:*` when N > max_uid.
                                        allowed_uids.insert(last.uid);
                                    }
                                    for (seq_idx, m) in snapshot.iter().enumerate() {
                                        if !allowed_uids.contains(&m.uid) {
                                            continue;
                                        }
                                        let mut flags = Vec::new();
                                        if m.seen { flags.push("\\Seen"); }
                                        if m.flagged { flags.push("\\Flagged"); }
                                        let flag_str = flags.join(" ");
                                        if want_full_body {
                                            let header = format!(
                                                "* {} FETCH (UID {} FLAGS ({}) BODY[] {{{}}}\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                flag_str,
                                                m.raw.len()
                                            );
                                            let _ = wr.write_all(header.as_bytes()).await;
                                            let _ = wr.write_all(&m.raw).await;
                                            let _ = wr.write_all(b")\r\n").await;
                                        } else {
                                            let mut line_head = format!(
                                                "* {} FETCH (UID {} FLAGS ({})",
                                                seq_idx + 1,
                                                m.uid,
                                                flag_str
                                            );
                                            if want_size {
                                                line_head.push_str(&format!(" RFC822.SIZE {}", m.raw.len()));
                                            }
                                            if want_bs && let Some(bs_str) = bs_map.get(&m.uid) {
                                                line_head.push_str(&format!(" BODYSTRUCTURE {bs_str}"));
                                            }
                                            let _ = wr.write_all(line_head.as_bytes()).await;
                                            if want_header {
                                                let hdr_end = m
                                                    .raw
                                                    .windows(4)
                                                    .position(|w| w == b"\r\n\r\n")
                                                    .map(|p| p + 4)
                                                    .unwrap_or(m.raw.len());
                                                let hdr_bytes = &m.raw[..hdr_end];
                                                let _ = wr
                                                    .write_all(format!(" BODY[HEADER] {{{}}}\r\n", hdr_bytes.len()).as_bytes())
                                                    .await;
                                                let _ = wr.write_all(hdr_bytes).await;
                                            }
                                            for sec in &requested_sections {
                                                if let Some(sec_bytes) = sec_map.get(&(m.uid, sec.clone())) {
                                                    let _ = wr
                                                        .write_all(
                                                            format!(" BODY[{}] {{{}}}\r\n", sec, sec_bytes.len())
                                                                .as_bytes(),
                                                        )
                                                        .await;
                                                    let _ = wr.write_all(sec_bytes).await;
                                                }
                                            }
                                            let _ = wr.write_all(b")\r\n").await;
                                        }
                                    }
                                    let _ = wr.write_all(format!("{tag} OK UID FETCH completed\r\n").as_bytes()).await;
                                } else if sub == "STORE" {
                                    let should_fail = {
                                        let mut st = state.lock().unwrap();
                                        st.recorded_store_cmds.push(trimmed.to_string());
                                        let target_uids = parse_uid_set_for_mock(uid_set, &st.msgs);
                                        target_uids.iter().any(|u| st.fail_uid_store_uids.contains(u))
                                    };
                                    if should_fail {
                                        let _ = wr
                                            .write_all(format!("{tag} NO UID STORE rejected\r\n").as_bytes())
                                            .await;
                                    } else {
                                        let _ = wr
                                            .write_all(format!("{tag} OK UID STORE completed\r\n").as_bytes())
                                            .await;
                                    }
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK UID\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => {
                                let _ = wr.write_all(format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes()).await;
                                break;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });
        addr
    }

    fn parse_uid_set_for_mock(spec: &str, msgs: &[MockMsg]) -> HashSet<u32> {
        let mut set = HashSet::new();
        for part in spec.split(',') {
            if let Some((a, b)) = part.split_once(':') {
                let lo: u32 = a.parse().unwrap_or(1);
                let hi: u32 = if b == "*" { u32::MAX } else { b.parse().unwrap_or(lo) };
                for m in msgs {
                    if m.uid >= lo && m.uid <= hi {
                        set.insert(m.uid);
                    }
                }
            } else if let Ok(v) = part.parse::<u32>() {
                set.insert(v);
            }
        }
        set
    }

    #[tokio::test]
    async fn two_phase_sync_fetches_newest_first_reconciles_flags_expunges_and_handles_uidvalidity() {
        let make_msg = |uid: u32, seen: bool, subj: &str| MockMsg {
            uid,
            seen,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <m{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{}:00:00 +0000\r\n\r\nBody {uid}\r\n",
                uid % 10
            )
            .into_bytes(),
        };

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 100,
            msgs: vec![
                make_msg(1, false, "OlderOne"),
                make_msg(2, false, "MiddleTwo"),
                make_msg(3, true, "NewestThree"),
            ],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync2_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Sync 1 with max_per_folder = 2: fetches newest 2 (UID 3 and UID 2), leaves UID 1 for later!
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum1 = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 2).await.unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum1.messages_fetched, 2);
        assert_eq!(store.search_messages("NewestThree", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("MiddleTwo", 10).unwrap().len(), 1);
        assert!(store.search_messages("OlderOne", 10).unwrap().is_empty());

        // Sync 2: fetches remaining OlderOne (UID 1) even though last_uid was 3!
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let sum2 = sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 2).await.unwrap();
        let _ = s2.logout().await;
        assert_eq!(sum2.messages_fetched, 1);
        assert_eq!(store.search_messages("OlderOne", 10).unwrap().len(), 1);

        // Mutate remote: mark UID 1 seen+flagged, expunge UID 2
        {
            let mut st = state.lock().unwrap();
            st.msgs[0].seen = true;
            st.msgs[0].flagged = true;
            st.msgs.retain(|m| m.uid != 2);
        }
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "a@qq.com", "pw", false).await.unwrap();
        let sum3 = sync_session_imap(&store, &eml_store, &acct, &mut s3, &caps3, 50).await.unwrap();
        let _ = s3.logout().await;
        assert_eq!(sum3.messages_fetched, 0);
        let older = &store.search_messages("OlderOne", 10).unwrap()[0];
        assert!(older.is_read);
        assert!(older.is_starred);
        assert!(store.search_messages("MiddleTwo", 10).unwrap().is_empty());

        // Change UIDVALIDITY to 200 and renumber UIDs -> rebinds without UNIQUE conflict or duplicate rows!
        {
            let mut st = state.lock().unwrap();
            st.uid_validity = 200;
            st.msgs[0].uid = 10;
            st.msgs[1].uid = 11;
        }
        let mut c4 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c4.read_response().await.unwrap();
        let (mut s4, caps4) = login_and_prepare_session(c4, "a@qq.com", "pw", false).await.unwrap();
        let _ = sync_session_imap(&store, &eml_store, &acct, &mut s4, &caps4, 50).await.unwrap();
        let _ = s4.logout().await;

        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(inbox.uid_validity, Some(200));
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uid_fetch_error_or_disconnect_preserves_local_messages_and_eml_files() {
        let make_msg = |uid: u32, subj: &str| MockMsg {
            uid,
            seen: false,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <keep{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{uid}:00:00 +0000\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 10,
            msgs: vec![make_msg(1, "KeepAlpha"), make_msg(2, "KeepBeta")],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_err_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum.messages_fetched, 2);

        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        let before_msgs = store.list_folder_messages(&inbox.id, 10, 0).unwrap();
        assert_eq!(before_msgs.len(), 2);
        for m in &before_msgs {
            assert!(eml_store.resolve_rel_path(&m.eml_rel_path).unwrap().is_file());
        }

        // Case A: UID FETCH 1:* returns NO -> must return Err and keep all rows + .eml files
        state.lock().unwrap().fail_uid_fetch_no = true;
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let err_no = sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 50).await;
        assert!(err_no.is_err());
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 2);
        for m in &before_msgs {
            assert!(eml_store.resolve_rel_path(&m.eml_rel_path).unwrap().is_file());
        }

        // Case B: abrupt TCP disconnect during UID FETCH 1:* -> must return Err and keep all rows + .eml files
        {
            let mut st = state.lock().unwrap();
            st.fail_uid_fetch_no = false;
            st.drop_on_uid_fetch = true;
        }
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "a@qq.com", "pw", false).await.unwrap();
        let err_drop = sync_session_imap(&store, &eml_store, &acct, &mut s3, &caps3, 50).await;
        assert!(err_drop.is_err());
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 2);
        for m in &before_msgs {
            assert!(eml_store.resolve_rel_path(&m.eml_rel_path).unwrap().is_file());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pending_queue_avoids_hol_blocking_enforces_retry_cap_and_protects_local_flags() {
        let make_msg = |uid: u32, seen: bool, subj: &str| MockMsg {
            uid,
            seen,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <pend{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{uid}:00:00 +0000\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 55,
            msgs: vec![
                make_msg(1, false, "PendingOne"),
                make_msg(2, false, "PendingTwo"),
                make_msg(3, false, "DeletedLocally"),
            ],
            fail_select_folders: HashSet::from(["BadFolder".to_string()]),
            fail_uid_store_uids: HashSet::from([2u32]),
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_pend_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Initial sync fetches UID 1 and UID 2 only (max_per_folder = 2 -> UID 3 & 2 fetched; sync again for UID 1)
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let _ = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;

        // Locally delete UID 3, mark UID 2 read locally, and enqueue:
        // 1) An already-exhausted op (attempts=5 via repeated failures) -> must be pruned
        // 2) A failing op on BadFolder -> must NOT block op #3
        // 3) A valid op on UID 1 -> must flush!
        // 4) A failing op on UID 2 (UID STORE rejected) -> stays pending (<5 attempts) and protects UID 2 local is_read=true
        // 5) A failing delete op on UID 3 -> stays pending and prevents Phase 1 from resurrecting UID 3
        let msg2 = &store.search_messages("PendingTwo", 5).unwrap()[0];
        store.set_message_flags(&msg2.id, Some(true), None).unwrap();
        let msg3 = &store.search_messages("DeletedLocally", 5).unwrap()[0];
        store.delete_message_permanently(&msg3.id).unwrap();

        store.enqueue_imap_op("acc1", "set_flags", "DeadFolder", None, 99, "{}", "old").unwrap();
        let dead_id = store.list_pending_imap_ops("acc1").unwrap()[0].id;
        for _ in 0..4 {
            store.mark_pending_imap_op_failed(dead_id, "still failing").unwrap();
        }
        store
            .enqueue_imap_op("acc1", "set_flags", "BadFolder", None, 88, r#"{"is_read":true}"#, "")
            .unwrap();
        store
            .enqueue_imap_op("acc1", "set_flags", "INBOX", None, 1, r#"{"is_starred":true}"#, "")
            .unwrap();
        store
            .enqueue_imap_op("acc1", "set_flags", "INBOX", None, 2, r#"{"is_read":true}"#, "")
            .unwrap();
        store
            .enqueue_imap_op("acc1", "delete_permanent", "INBOX", None, 3, "{}", "")
            .unwrap();
        // Force delete_permanent op to fail during flush by selecting BadFolder? Wait: delete_permanent uses INBOX.
        // Instead let's make UID 3 fail on UID STORE Deleted by adding 3 to fail_uid_store_uids!
        state.lock().unwrap().fail_uid_store_uids.insert(3);

        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let sum2 = sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 50).await.unwrap();
        let _ = s2.logout().await;

        // Dead op (attempts=5) is retained as dead-letter without retrying IMAP so its UID remains protected;
        // UID 1 op flushed despite BadFolder failing ahead of it; BadFolder, UID 2, UID 3 remain with incremented attempts.
        let remaining = store.list_pending_imap_ops("acc1").unwrap();
        let dead_op = remaining.iter().find(|op| op.id == dead_id).expect("dead-letter op retained");
        assert_eq!(dead_op.attempts, 5);
        assert!(remaining.iter().all(|op| op.uid != 1));
        assert_eq!(remaining.len(), 4);

        let recorded = state.lock().unwrap().recorded_store_cmds.join("\n");
        assert!(recorded.contains("UID STORE 1 +FLAGS.SILENT (\\Flagged)"));
        assert!(!state.lock().unwrap().recorded_cmds.iter().any(|c| c.contains("DeadFolder")));

        // UID 2 local is_read=true must NOT be overwritten by remote seen=false while pending
        let msg2_after = &store.search_messages("PendingTwo", 5).unwrap()[0];
        assert!(msg2_after.is_read);

        // UID 3 must NOT be resurrected while its delete_permanent op is still pending
        assert_eq!(sum2.messages_fetched, 0);
        assert!(store.search_messages("DeletedLocally", 5).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn incremental_inbox_sync_fetches_only_new_uids_and_ignores_last_uid_echo() {
        let make_msg = |uid: u32, subj: &str| MockMsg {
            uid,
            seen: false,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <inc{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{uid}:00:00 +0000\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 77,
            msgs: vec![make_msg(1, "InitOne"), make_msg(2, "InitTwo")],
            echo_highest_on_empty_range: true,
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_inc_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Initial full sync establishes INBOX uid_validity=77 and last_uid=2.
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum1 = sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s1, &caps1, 50, SyncMode::Full)
            .await
            .unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum1.messages_fetched, 2);

        // Incremental sync with NO new messages: server echoes UID 2 for `3:*` per RFC 3501;
        // must skip LIST, must issue `UID FETCH 3:*`, and must fetch 0 messages.
        state.lock().unwrap().recorded_cmds.clear();
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let sum2 = sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s2, &caps2, 50, SyncMode::IncrementalInbox)
            .await
            .unwrap();
        let _ = s2.logout().await;
        assert_eq!(sum2.messages_fetched, 0);
        {
            let cmds = state.lock().unwrap().recorded_cmds.join("\n");
            assert!(!cmds.contains(" LIST "));
            assert!(cmds.contains("UID FETCH 3:*"));
            assert!(!cmds.contains("UID FETCH 1:*"));
        }

        // Add UID 3 -> incremental sync fetches only UID 3 and advances last_uid to 3.
        state.lock().unwrap().msgs.push(make_msg(3, "NewThree"));
        state.lock().unwrap().recorded_cmds.clear();
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "a@qq.com", "pw", false).await.unwrap();
        let sum3 = sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s3, &caps3, 50, SyncMode::IncrementalInbox)
            .await
            .unwrap();
        let _ = s3.logout().await;
        assert_eq!(sum3.messages_fetched, 1);
        assert_eq!(store.search_messages("NewThree", 5).unwrap().len(), 1);
        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(inbox.last_uid, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn batch_rollback_deletes_newly_written_eml_files() {
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 88,
            msgs: vec![
                MockMsg {
                    uid: 1,
                    seen: false,
                    flagged: false,
                    raw: b"From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <rb1@qq.com>\r\nSubject: RollbackOne\r\nDate: Fri, 20 Dec 2026 01:00:00 +0000\r\n\r\nBody 1\r\n".to_vec(),
                },
                MockMsg {
                    uid: 2,
                    seen: false,
                    flagged: false,
                    raw: b"From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <rb2@qq.com>\r\nSubject: RollbackTwo\r\nDate: Fri, 20 Nov 2026 02:00:00 +0000\r\n\r\nBody 2\r\n".to_vec(),
                },
            ],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_rb_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Newest-first batch writes UID 2 (2026-11) or UID 1 (2026-12) first: UID 2 has older Date (2026-11)
        // and higher UID so newest-first processes UID 2 first (2026-11 succeeds), then UID 1 (2026-12) hits
        // a pre-placed blocker file where the 2026-12 bucket directory should be created!
        let inbox_dir = eml_store.mail_root().join("acc1").join("INBOX");
        std::fs::create_dir_all(&inbox_dir).unwrap();
        std::fs::write(inbox_dir.join("2026-12"), b"dir-blocker").unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@qq.com", "pw", false).await.unwrap();
        let err = sync_session_imap(&store, &eml_store, &acct, &mut s, &caps, 50)
            .await
            .unwrap_err();
        assert!(!err.to_string().is_empty());

        // Verify transaction rolled back AND the UID 2 .eml already written in 2026-11 was deleted.
        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 0);
        fn count_eml_files(root: &std::path::Path) -> usize {
            let Ok(entries) = std::fs::read_dir(root) else {
                return 0;
            };
            entries
                .flatten()
                .map(|e| {
                    let p = e.path();
                    if p.is_dir() {
                        count_eml_files(&p)
                    } else if p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("eml")) {
                        1
                    } else {
                        0
                    }
                })
                .sum()
        }
        assert_eq!(count_eml_files(&eml_store.mail_root()), 0, "orphan .eml files must be deleted on rollback");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uidvalidity_reset_rebinds_without_message_id_and_prunes_expunged_ghosts() {
        let raw_no_mid_1 = b"From: s@qq.com\r\nTo: a@qq.com\r\nSubject: NoMidKeep\r\nDate: Fri, 20 Dec 2026 01:00:00 +0000\r\n\r\nKeep\r\n".to_vec();
        let raw_no_mid_2 = b"From: s@qq.com\r\nTo: a@qq.com\r\nSubject: NoMidGone\r\nDate: Fri, 20 Dec 2026 02:00:00 +0000\r\n\r\nGone\r\n".to_vec();
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 300,
            msgs: vec![
                MockMsg { uid: 1, seen: false, flagged: false, raw: raw_no_mid_1.clone() },
                MockMsg { uid: 2, seen: false, flagged: false, raw: raw_no_mid_2 },
            ],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_uv_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;

        // Server resets UIDVALIDITY to 301, renumbers Kept message to UID 10, and expunges Gone message.
        {
            let mut st = state.lock().unwrap();
            st.uid_validity = 301;
            st.msgs = vec![MockMsg { uid: 10, seen: true, flagged: false, raw: raw_no_mid_1 }];
        }
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 50).await.unwrap();
        let _ = s2.logout().await;

        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        let rows = store.list_folder_messages(&inbox.id, 20, 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].subject, "NoMidKeep");
        assert_eq!(rows[0].imap_uid, Some(10));
        assert!(rows[0].is_read);
        assert!(store.search_messages("NoMidGone", 5).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn custom_sync_policy_time_window_new_only_headers_body_and_hydration() {
        let mut raw_full_with_att = String::from(
            "From: sender@partner.cn\r\nTo: a@qq.com\r\nMessage-ID: <rich1@partner.cn>\r\nSubject: =?UTF-8?B?6ZmE5Lu2562W55Wl5rWL6K+V?=\r\nDate: Mon, 21 Dec 2026 09:00:00 +0800\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"MIXED_B\"\r\n\r\n--MIXED_B\r\nContent-Type: multipart/related; boundary=\"REL_B\"\r\n\r\n--REL_B\r\nContent-Type: text/plain; charset=\"utf-8\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n正文第一段\r\n--REL_B\r\nContent-Type: text/html; charset=\"utf-8\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n<p>正文HTML <img src=\"cid:pic1@partner.cn\"/></p>\r\n--REL_B\r\nContent-Type: image/png; name=\"dot.png\"\r\nContent-Disposition: inline; filename=\"dot.png\"\r\nContent-ID: <pic1@partner.cn>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=\r\n--REL_B--\r\n--MIXED_B\r\nContent-Type: application/pdf; name=\"contract.pdf\"\r\nContent-Disposition: attachment; filename=\"contract.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQKJUZBS0UtUERG\r\n--MIXED_B--\r\n",
        )
        .into_bytes();
        // Ensure realistic >0 byte size
        let png_b64 = b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=".to_vec();
        let pdf_b64 = b"JVBERi0xLjQKJUZBS0UtUERG".to_vec();
        let html_sec = b"<p>\xE6\xAD\xA3\xE6\x96\x87HTML <img src=\"cid:pic1@partner.cn\"/></p>".to_vec();
        let text_sec = b"\xE6\xAD\xA3\xE6\x96\x87\xE7\xAC\xAC\xE4\xB8\x80\xE6\xAE\xB5".to_vec();

        let bs_uid2 = "((\"TEXT\" \"PLAIN\" (\"CHARSET\" \"utf-8\") NIL NIL \"8BIT\" 16 1)(\"TEXT\" \"HTML\" (\"CHARSET\" \"utf-8\") NIL NIL \"8BIT\" 64 1)(\"IMAGE\" \"PNG\" (\"NAME\" \"dot.png\") \"<pic1@partner.cn>\" NIL \"BASE64\" 120)(\"APPLICATION\" \"PDF\" (\"NAME\" \"contract.pdf\") NIL NIL \"BASE64\" 24000) \"MIXED\")".to_string();

        let old_raw = b"From: old@partner.cn\r\nTo: a@qq.com\r\nMessage-ID: <old0@partner.cn>\r\nSubject: Very Old Mail\r\nDate: Fri, 01 Jan 2026 08:00:00 +0000\r\n\r\nOld body\r\n".to_vec();

        let mut bs_map = HashMap::new();
        bs_map.insert(2u32, bs_uid2);
        let mut sec_map = HashMap::new();
        sec_map.insert((2u32, "1".to_string()), text_sec);
        sec_map.insert((2u32, "2".to_string()), html_sec);
        sec_map.insert((2u32, "3".to_string()), png_b64);
        sec_map.insert((2u32, "4".to_string()), pdf_b64);

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 500,
            msgs: vec![
                MockMsg { uid: 1, seen: false, flagged: false, raw: old_raw },
                MockMsg { uid: 2, seen: false, flagged: false, raw: std::mem::take(&mut raw_full_with_att) },
            ],
            since_uids: Some(HashSet::from([2u32])),
            bodystructure_by_uid: bs_map,
            sections_by_uid: sec_map,
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_pol_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_pol".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // 1) Days30 + HeadersOnly: UID 1 (outside SINCE) is skipped; UID 2 fetched as HeadersOnly without BODY[] or .eml file.
        let mut pol = AccountSyncPolicy::default_for_account("acc_pol");
        pol.time_window = SyncTimeWindow::Days30;
        pol.download_scope = SyncDownloadScope::HeadersOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum1 = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum1.messages_fetched, 1);
        assert!(store.search_messages("Very Old Mail", 5).unwrap().is_empty());

        let inbox = store.find_folder_by_role("acc_pol", FolderRole::Inbox).unwrap().unwrap();
        let hdrs = store.list_folder_messages(&inbox.id, 10, 0).unwrap();
        assert_eq!(hdrs.len(), 1);
        assert_eq!(hdrs[0].imap_uid, Some(2));
        assert_eq!(hdrs[0].sync_state, MessageSyncState::HeadersOnly);
        assert!(hdrs[0].eml_rel_path.is_empty());
        let det_hdr = store.get_message_detail(&hdrs[0].id).unwrap().unwrap();
        assert_eq!(det_hdr.attachments.len(), 2);
        let pdf_att = det_hdr.attachments.iter().find(|a| a.filename == "contract.pdf").unwrap();
        assert_eq!(pdf_att.imap_section.as_deref(), Some("4"));
        assert!(!pdf_att.is_cached);

        // 2) Hydrate HeadersOnly -> BodyOnly: pulls text, html + inlined cid PNG, leaves PDF uncached!
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, _caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let det_body = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s2,
            &det_hdr,
            &inbox,
            &pol,
            false,
        )
        .await
        .unwrap();
        assert_eq!(det_body.header.sync_state, MessageSyncState::BodyOnly);
        assert!(det_body.text_body.contains("正文第一段"));
        assert!(det_body.html_body.as_deref().unwrap().contains("data:image/png;base64,"));
        let pdf_after_body = det_body.attachments.iter().find(|a| a.filename == "contract.pdf").unwrap();
        assert!(!pdf_after_body.is_cached);

        // 3) On-demand single attachment section fetch decodes exact PDF bytes without downloading full .eml!
        let pdf_bytes = fetch_imap_attachment_section_on_session(&mut s2, "INBOX", inbox.uid_validity, 2, "4")
            .await
            .unwrap();
        assert_eq!(pdf_bytes, b"%PDF-1.4\n%FAKE-PDF");

        // 4) Hydrate BodyOnly -> Full writes genuine .eml SSOT to disk and sets is_cached = true!
        let det_full = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s2,
            &det_body,
            &inbox,
            &pol,
            true,
        )
        .await
        .unwrap();
        let _ = s2.logout().await;
        assert_eq!(det_full.header.sync_state, MessageSyncState::Full);
        assert!(!det_full.header.eml_rel_path.is_empty());
        assert!(eml_store.resolve_rel_path(&det_full.header.eml_rel_path).unwrap().is_file());
        assert!(det_full.attachments.iter().all(|a| a.is_cached));

        // 5) NewOnly on a fresh folder records remote watermark (last_uid=2) and fetches 0 historical emails!
        let acct_new = Account {
            id: "acc_new_only".into(),
            email: "new@qq.com".into(),
            ..acct.clone()
        };
        store.upsert_account(&acct_new).unwrap();
        let mut pol_new = AccountSyncPolicy::default_for_account("acc_new_only");
        pol_new.time_window = SyncTimeWindow::NewOnly;
        store.upsert_account_sync_policy(&pol_new).unwrap();
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "new@qq.com", "pw", false).await.unwrap();
        let sum_new = sync_session_imap(&store, &eml_store, &acct_new, &mut s3, &caps3, 50).await.unwrap();
        let _ = s3.logout().await;
        assert_eq!(sum_new.messages_fetched, 0);
        let inbox_new = store.find_folder_by_role("acc_new_only", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(inbox_new.last_uid, 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    struct MockTcpReconnector {
        addr: std::net::SocketAddr,
        reconnect_count: Arc<Mutex<usize>>,
    }

    impl ImapReconnector<TcpStream> for MockTcpReconnector {
        async fn reconnect(&mut self) -> Result<(Session<TcpStream>, Vec<String>), ImapError> {
            *self.reconnect_count.lock().unwrap() += 1;
            let client = Client::new(TcpStream::connect(self.addr).await.map_err(ImapError::Io)?);
            let mut c = client;
            let _ = c.read_response().await.map_err(ImapError::Io)?;
            login_and_prepare_session(c, "a@qq.com", "pw", false).await
        }
    }

    #[derive(Clone, Default)]
    struct MultiFolderMockState {
        folders: Vec<(String, String, u32, Vec<MockMsg>)>, // (imap_name, attrs, uv, msgs)
        bad_bs_uids: HashMap<(String, u32), String>,
        mime_hdrs: HashMap<(String, u32, String), Vec<u8>>,
        sections: HashMap<(String, u32, String), Vec<u8>>,
        fail_fetch_folders: HashSet<String>,
        fail_store_folders: HashSet<String>,
        return_empty_fetch_folders: HashSet<String>,
        selected_order: Vec<String>,
        status_order: Vec<String>,
        changed_since_queries: Vec<(String, u64)>,
        omit_uidnext: bool,
        status_bad: bool,
        status_omit_unseen: bool,
        advertise_condstore: bool,
        folder_modseq: HashMap<String, u64>,
        msg_modseq: HashMap<(String, u32), u64>,
        return_empty_search_folders: HashSet<String>,
    }

    async fn spawn_multi_folder_server(
        state: Arc<Mutex<MultiFolderMockState>>,
    ) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let state = state.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let cap_line = if state.lock().unwrap().advertise_condstore {
                        "IMAP4rev1 IDLE CONDSTORE"
                    } else {
                        "IMAP4rev1 IDLE"
                    };
                    let _ = wr
                        .write_all(format!("* OK [CAPABILITY {cap_line}] Mock Multi\r\n").as_bytes())
                        .await;
                    let mut selected: Option<String> = None;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else { break };
                        if n == 0 { break; }
                        let trimmed = line.trim();
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "LOGIN" => {
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY {cap_line}\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                            }
                            "STATUS" => {
                                let (folder_arg, status_bad, omit_unseen, adv_cs, found) = {
                                    let mut st = state.lock().unwrap();
                                    let folder_part = if let Some(qrest) = rest.strip_prefix('"') {
                                        qrest.split('"').next().unwrap_or("").to_string()
                                    } else {
                                        rest.split_whitespace().next().unwrap_or("").to_string()
                                    };
                                    st.status_order.push(folder_part.clone());
                                    let found = st
                                        .folders
                                        .iter()
                                        .find(|(n, _, _, _)| n == &folder_part)
                                        .map(|(_, _, uv, msgs)| {
                                            let max_uid = msgs.iter().map(|m| m.uid).max().unwrap_or(0);
                                            let unseen = msgs
                                                .iter()
                                                .filter(|m| !m.seen)
                                                .count();
                                            let modseq = st.folder_modseq.get(&folder_part).copied();
                                            (*uv, msgs.len(), max_uid + 1, unseen, modseq)
                                        });
                                    (folder_part, st.status_bad, st.status_omit_unseen, st.advertise_condstore, found)
                                };
                                if status_bad {
                                    let _ = wr.write_all(format!("{tag} BAD STATUS not supported\r\n").as_bytes()).await;
                                } else if let Some((uv, exists, uidnext, unseen, modseq)) = found {
                                    let mut items = vec![
                                        format!("MESSAGES {exists}"),
                                        format!("UIDNEXT {uidnext}"),
                                        format!("UIDVALIDITY {uv}"),
                                    ];
                                    if !omit_unseen {
                                        items.push(format!("UNSEEN {unseen}"));
                                    }
                                    if adv_cs && let Some(ms) = modseq {
                                        items.push(format!("HIGHESTMODSEQ {ms}"));
                                    }
                                    let resp = format!(
                                        "* STATUS \"{folder_arg}\" ({})\r\n{tag} OK STATUS\r\n",
                                        items.join(" ")
                                    );
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} NO missing\r\n").as_bytes()).await;
                                }
                            }
                            "LIST" => {
                                let folders = state.lock().unwrap().folders.clone();
                                for (name, attrs, _, _) in folders {
                                    let _ = wr.write_all(format!("* LIST ({attrs}) \"/\" \"{name}\"\r\n").as_bytes()).await;
                                }
                                let _ = wr.write_all(format!("{tag} OK LIST\r\n").as_bytes()).await;
                            }
                            "SELECT" => {
                                let raw_arg = rest.trim();
                                let folder_arg = if let Some(qrest) = raw_arg.strip_prefix('"') {
                                    qrest.split('"').next().unwrap_or("").to_string()
                                } else {
                                    raw_arg.split_whitespace().next().unwrap_or("").to_string()
                                };
                                let found = {
                                    let mut st = state.lock().unwrap();
                                    st.selected_order.push(folder_arg.clone());
                                    let omit_un = st.omit_uidnext;
                                    let modseq = st.folder_modseq.get(&folder_arg).copied();
                                    st.folders
                                        .iter()
                                        .find(|(n, _, _, _)| n == &folder_arg)
                                        .map(|(_, _, uv, msgs)| (*uv, msgs.len(), omit_un, msgs.iter().map(|m| m.uid).max().unwrap_or(0), modseq))
                                };
                                if let Some((uv, exists, omit_un, max_uid, modseq)) = found {
                                    selected = Some(folder_arg);
                                    let uidnext_line = if omit_un {
                                        String::new()
                                    } else {
                                        format!("* OK [UIDNEXT {}] ok\r\n", max_uid + 1)
                                    };
                                    let modseq_line = match modseq {
                                        Some(ms) => format!("* OK [HIGHESTMODSEQ {ms}] ok\r\n"),
                                        None => String::new(),
                                    };
                                    let resp = format!(
                                        "* {exists} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY {uv}] ok\r\n{uidnext_line}{modseq_line}{tag} OK [READ-WRITE] SELECT\r\n"
                                    );
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} NO missing\r\n").as_bytes()).await;
                                }
                            }
                            "UID" => {
                                let cur_folder = selected.clone().unwrap_or_default();
                                let mut rparts = rest.splitn(3, ' ');
                                let sub = rparts.next().unwrap_or("").to_ascii_uppercase();
                                let uid_set = rparts.next().unwrap_or("");
                                let items = rparts.next().unwrap_or("");
                                let items_upper = items.to_ascii_uppercase();
                                let (msgs, bad_bs, mime_hdrs, sections, fail_fetch, fail_store, empty_fetch, empty_search, msg_modseq) = {
                                    let st = state.lock().unwrap();
                                    let msgs = st
                                        .folders
                                        .iter()
                                        .find(|(n, _, _, _)| n == &cur_folder)
                                        .map(|(_, _, _, m)| m.clone())
                                        .unwrap_or_default();
                                    (
                                        msgs,
                                        st.bad_bs_uids.clone(),
                                        st.mime_hdrs.clone(),
                                        st.sections.clone(),
                                        st.fail_fetch_folders.contains(&cur_folder),
                                        st.fail_store_folders.contains(&cur_folder),
                                        st.return_empty_fetch_folders.contains(&cur_folder),
                                        st.return_empty_search_folders.contains(&cur_folder),
                                        st.msg_modseq.clone(),
                                    )
                                };
                                if sub == "SEARCH" {
                                    if empty_search {
                                        let _ = wr.write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                    } else {
                                        let ids: Vec<String> = msgs.iter().map(|m| m.uid.to_string()).collect();
                                        let _ = wr.write_all(format!("* SEARCH {}\r\n{tag} OK SEARCH\r\n", ids.join(" ")).as_bytes()).await;
                                    }
                                } else if sub == "FETCH" {
                                    if fail_fetch {
                                        let _ = wr.write_all(format!("{tag} NO fetch failed\r\n").as_bytes()).await;
                                        continue;
                                    }
                                    if empty_fetch && !items_upper.contains("BODY") {
                                        let _ = wr.write_all(format!("{tag} OK empty glitch\r\n").as_bytes()).await;
                                        continue;
                                    }
                                    let changed_since: Option<u64> = items_upper
                                        .find("CHANGEDSINCE ")
                                        .and_then(|pos| {
                                            let after = &items_upper[pos + "CHANGEDSINCE ".len()..];
                                            let digits: String = after
                                                .chars()
                                                .take_while(|c| c.is_ascii_digit())
                                                .collect();
                                            digits.parse::<u64>().ok()
                                        });
                                    if let Some(cs) = changed_since {
                                        state
                                            .lock()
                                            .unwrap()
                                            .changed_since_queries
                                            .push((cur_folder.clone(), cs));
                                    }
                                    let allowed = parse_uid_set_for_mock(uid_set, &msgs);
                                    let want_bs = items_upper.contains("BODYSTRUCTURE");
                                    let want_full = items_upper.contains("BODY.PEEK[]") || items_upper.contains("BODY[]");
                                    let want_hdr = items_upper.contains("BODY.PEEK[HEADER]") || items_upper.contains("BODY[HEADER]");
                                    let want_size = items_upper.contains("RFC822.SIZE");
                                    let mut requested_secs: Vec<String> = Vec::new();
                                    let mut scan = items;
                                    while let Some(idx) = scan.to_ascii_uppercase().find("BODY.PEEK[") {
                                        let after = &scan[idx + "BODY.PEEK[".len()..];
                                        if let Some(end) = after.find(']') {
                                            let sec = &after[..end];
                                            if !sec.is_empty() && !sec.eq_ignore_ascii_case("HEADER") {
                                                requested_secs.push(sec.to_string());
                                            }
                                            scan = &after[end + 1..];
                                        } else {
                                            break;
                                        }
                                    }
                                    for (seq_idx, m) in msgs.iter().enumerate() {
                                        if let Some(cs) = changed_since {
                                            let m_ms = msg_modseq.get(&(cur_folder.clone(), m.uid)).copied().unwrap_or(0);
                                            if m_ms <= cs {
                                                continue;
                                            }
                                        }
                                        if !allowed.contains(&m.uid) { continue; }
                                        let flag_str = match (m.seen, m.flagged) {
                                            (true, true) => "\\Seen \\Flagged",
                                            (true, false) => "\\Seen",
                                            (false, true) => "\\Flagged",
                                            (false, false) => "",
                                        };
                                        if want_bs && let Some(bs) = bad_bs.get(&(cur_folder.clone(), m.uid)) {
                                            let line = format!(
                                                "* {} FETCH (UID {} FLAGS ({flag_str}) RFC822.SIZE {} BODYSTRUCTURE {bs})\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                m.raw.len()
                                            );
                                            let _ = wr.write_all(line.as_bytes()).await;
                                            break;
                                        }
                                        if want_full {
                                            let hdr = format!(
                                                "* {} FETCH (UID {} FLAGS ({flag_str}) BODY[] {{{}}}\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                m.raw.len()
                                            );
                                            let _ = wr.write_all(hdr.as_bytes()).await;
                                            let _ = wr.write_all(&m.raw).await;
                                            let _ = wr.write_all(b")\r\n").await;
                                        } else {
                                            let mut head = format!("* {} FETCH (UID {} FLAGS ({flag_str})", seq_idx + 1, m.uid);
                                            if want_size {
                                                head.push_str(&format!(" RFC822.SIZE {}", m.raw.len()));
                                            }
                                            let _ = wr.write_all(head.as_bytes()).await;
                                            if want_hdr {
                                                let end = m.raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4).unwrap_or(m.raw.len());
                                                let h = &m.raw[..end];
                                                let _ = wr.write_all(format!(" BODY[HEADER] {{{}}}\r\n", h.len()).as_bytes()).await;
                                                let _ = wr.write_all(h).await;
                                            }
                                            for sec in &requested_secs {
                                                if let Some(base) = sec.strip_suffix(".MIME")
                                                    && let Some(mh) = mime_hdrs.get(&(cur_folder.clone(), m.uid, base.to_string()))
                                                {
                                                    let _ = wr.write_all(format!(" BODY[{sec}] {{{}}}\r\n", mh.len()).as_bytes()).await;
                                                    let _ = wr.write_all(mh).await;
                                                } else if let Some(sb) = sections.get(&(cur_folder.clone(), m.uid, sec.clone())) {
                                                    let _ = wr.write_all(format!(" BODY[{sec}] {{{}}}\r\n", sb.len()).as_bytes()).await;
                                                    let _ = wr.write_all(sb).await;
                                                }
                                            }
                                            let _ = wr.write_all(b")\r\n").await;
                                        }
                                    }
                                    let _ = wr.write_all(format!("{tag} OK UID FETCH\r\n").as_bytes()).await;
                                } else if sub == "STORE" && fail_store {
                                    let _ = wr.write_all(format!("{tag} NO store rejected\r\n").as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK UID\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => {
                                let _ = wr.write_all(format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes()).await;
                                break;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });
        addr
    }

    #[tokio::test]
    async fn alimail_nil_bodystructure_falls_back_across_all_three_sites_and_isolates_folders() {
        let now_rfc = Utc::now().to_rfc2822();
        let bad_raw = format!(
            "From: sender@corp.test\r\nTo: a@qq.com\r\nMessage-ID: <nilbs@corp.test>\r\nSubject: Alimail NIL BS\r\nDate: {now_rfc}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello Body\r\n--b1\r\nContent-Type: application/octet-stream\r\nContent-Transfer-Encoding: quoted-printable\r\nContent-Disposition: attachment; filename=\"note.txt\"\r\n\r\nHi=20QP\r\n--b1--\r\n"
        );
        let inbox_raw = format!(
            "From: boss@corp.test\r\nTo: a@qq.com\r\nMessage-ID: <inbox1@corp.test>\r\nSubject: Inbox First\r\nDate: {now_rfc}\r\n\r\nInbox unread\r\n"
        );
        let alimail_nil_bs = r#"(("text" "plain" ("charset" "utf-8") NIL NIL "7bit" 10 1 NIL NIL NIL)("application" "octet-stream" NIL NIL NIL NIL 7 NIL ("attachment" NIL) NIL) "mixed" ("boundary" "b1") NIL NIL)"#.to_string();

        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("01 Projects/MGS-III".into(), "\\HasNoChildren".into(), 10, vec![MockMsg { uid: 5352, seen: false, flagged: false, raw: bad_raw.into_bytes() }]),
                ("02 DCC/Wood &- Docstore".into(), "\\HasNoChildren".into(), 11, vec![MockMsg { uid: 9, seen: false, flagged: false, raw: inbox_raw.clone().into_bytes() }]),
                ("INBOX".into(), "\\HasNoChildren".into(), 12, vec![MockMsg { uid: 1, seen: false, flagged: false, raw: inbox_raw.into_bytes() }]),
            ],
            bad_bs_uids: HashMap::from([(("01 Projects/MGS-III".into(), 5352), alimail_nil_bs)]),
            mime_hdrs: HashMap::from([(("01 Projects/MGS-III".into(), 5352, "2".into()), b"Content-Type: application/octet-stream\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n".to_vec())]),
            sections: HashMap::from([(("01 Projects/MGS-III".into(), 5352, "2".into()), b"Hi=20QP".to_vec())]),
            fail_fetch_folders: HashSet::from(["02 DCC/Wood &- Docstore".into()]),
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_nil_bs_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_ali".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account("acc_ali");
        pol.time_window = SyncTimeWindow::Days7;
        pol.download_scope = SyncDownloadScope::HeadersOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let recon_count = Arc::new(Mutex::new(0usize));
        let mut recon = MockTcpReconnector { addr, reconnect_count: recon_count.clone() };
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, mut caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();

        // Site 1: batch sync falls back to header-only on NIL BODYSTRUCTURE and still syncs INBOX first + refreshes unread.
        let sum = sync_session_imap_with_target(
            &store, &eml_store, &acct, &mut s1, &mut caps1, 50, SyncMode::Full, &pol, None, Some(&mut recon), None,
        )
        .await
        .unwrap();
        assert_eq!(sum.folders_synced, 2); // INBOX + MGS-III (Wood & Docstore failed)
        assert_eq!(sum.messages_fetched, 2);
        assert_eq!(state.lock().unwrap().selected_order[0], "INBOX");
        let folders = store.list_folders("acc_ali").unwrap();
        let wood = folders.iter().find(|f| f.imap_name == "02 DCC/Wood &- Docstore").unwrap();
        assert_eq!(wood.display_name, "02 DCC/Wood & Docstore");
        let inbox = folders.iter().find(|f| f.imap_name == "INBOX").unwrap();
        assert_eq!(inbox.unread_count, 1);
        let mgs = folders.iter().find(|f| f.imap_name == "01 Projects/MGS-III").unwrap();
        assert_eq!(mgs.unread_count, 1);
        assert!(*recon_count.lock().unwrap() >= 1);

        let mgs_msgs = store.list_folder_messages(&mgs.id, 10, 0).unwrap();
        assert_eq!(mgs_msgs[0].sync_state, MessageSyncState::HeadersOnly);
        let det_hdr = store.get_message_detail(&mgs_msgs[0].id).unwrap().unwrap();

        // Site 3: attachment section fallback parses .MIME Content-Transfer-Encoding (quoted-printable, not base64).
        let att_bytes = fetch_imap_attachment_section_with_reconnect(
            &mut s1, "01 Projects/MGS-III", mgs.uid_validity, 5352, "2", Some(&mut recon),
        )
        .await
        .unwrap();
        assert_eq!(att_bytes, b"Hi QP");

        // Site 2: hydrate_message(download_full=false) falls back to full BODY.PEEK[] within cap.
        let det_full = hydrate_message_with_reconnect(
            &store, &eml_store, &acct, &mut s1, &det_hdr, mgs, &pol, false, Some(&mut recon),
        )
        .await
        .unwrap();
        let _ = s1.logout().await;
        assert_eq!(det_full.header.sync_state, MessageSyncState::Full);
        assert!(det_full.text_body.contains("Hello Body"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uidvalidity_reset_and_empty_fetch_under_time_window_preserve_local_messages() {
        let now_rfc = Utc::now().to_rfc2822();
        let make_msg = |uid: u32| MockMsg {
            uid,
            seen: false,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nSubject: NoMsgId {uid}\r\nDate: {now_rfc}\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![("INBOX".into(), "\\HasNoChildren".into(), 100, vec![make_msg(1), make_msg(2), make_msg(3)])],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_p0_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_p0".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        // Initial full sync fetches 3 messages.
        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@qq.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s, &caps, 50).await.unwrap();
        let inbox = store.find_folder_by_role("acc_p0", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 3);

        // P0-2: Under days7 window, empty UID FETCH on non-empty folder must error and preserve all 3 rows + .eml files.
        let mut pol_d7 = AccountSyncPolicy::default_for_account("acc_p0");
        pol_d7.time_window = SyncTimeWindow::Days7;
        store.upsert_account_sync_policy(&pol_d7).unwrap();
        state.lock().unwrap().return_empty_fetch_folders.insert("INBOX".into());
        let res_empty = sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 50, SyncMode::Full, &pol_d7).await;
        assert!(res_empty.is_err());
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 3);

        // P0-1: UIDVALIDITY reset under days7 + max_per_folder=1 must NOT delete pre-reset local messages.
        {
            let mut st = state.lock().unwrap();
            st.return_empty_fetch_folders.clear();
            st.folders[0].2 = 200; // bump UIDVALIDITY
            st.folders[0].3 = vec![make_msg(10)]; // only 1 message returned
        }
        sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 1, SyncMode::Full, &pol_d7).await.unwrap();
        assert!(store.count_folder_messages(&inbox.id).unwrap() >= 3);

        // P0-1 + B2A-03: NewOnly on empty folder missing UIDNEXT sets sync_initialized=1 so UID 1 arriving later IS fetched.
        let acct_new = Account { id: "acc_no_uidnext".into(), email: "n@qq.com".into(), ..acct.clone() };
        store.upsert_account(&acct_new).unwrap();
        let mut pol_new = AccountSyncPolicy::default_for_account("acc_no_uidnext");
        pol_new.time_window = SyncTimeWindow::NewOnly;
        store.upsert_account_sync_policy(&pol_new).unwrap();
        {
            let mut st = state.lock().unwrap();
            st.omit_uidnext = true;
            st.folders[0].3.clear();
        }
        sync_session_imap_with_policy(&store, &eml_store, &acct_new, &mut s, &caps, 50, SyncMode::Full, &pol_new).await.unwrap();
        let inbox_new = store.find_folder_by_role("acc_no_uidnext", FolderRole::Inbox).unwrap().unwrap();
        assert!(store.is_folder_sync_initialized(&inbox_new.id).unwrap());
        assert_eq!(inbox_new.last_uid, 0);

        state.lock().unwrap().folders[0].3 = vec![make_msg(1)];
        let sum_after = sync_session_imap_with_policy(&store, &eml_store, &acct_new, &mut s, &caps, 50, SyncMode::Full, &pol_new).await.unwrap();
        let _ = s.logout().await;
        assert_eq!(sum_after.messages_fetched, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn retention_policy_skips_failed_folders() {
        let old_rfc = "Mon, 01 Jan 2024 00:00:00 +0000";
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), 1, vec![MockMsg {
                    uid: 1, seen: true, flagged: false,
                    raw: format!("From: s@x.com\r\nTo: a@x.com\r\nMessage-ID: <old_in@x.com>\r\nSubject: OldIn\r\nDate: {old_rfc}\r\n\r\nold\r\n").into_bytes(),
                }]),
                ("Broken".into(), "\\HasNoChildren".into(), 2, vec![MockMsg {
                    uid: 1, seen: true, flagged: false,
                    raw: format!("From: s@x.com\r\nTo: a@x.com\r\nMessage-ID: <old_br@x.com>\r\nSubject: OldBr\r\nDate: {old_rfc}\r\n\r\nold\r\n").into_bytes(),
                }]),
            ],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_ret_skip_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_ret".into(),
            kind: AccountKind::Imap,
            email: "a@x.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@x.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@x.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s, &caps, 50).await.unwrap();

        state.lock().unwrap().fail_fetch_folders.insert("Broken".into());
        let mut pol = AccountSyncPolicy::default_for_account("acc_ret");
        pol.time_window = SyncTimeWindow::Days7;
        pol.retention_policy = RetentionPolicy::PruneLocal;
        sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 50, SyncMode::Full, &pol).await.unwrap();
        let _ = s.logout().await;

        let inbox = store.find_folder_by_role("acc_ret", FolderRole::Inbox).unwrap().unwrap();
        let broken = store.list_folders("acc_ret").unwrap().into_iter().find(|f| f.imap_name == "Broken").unwrap();
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 0);
        assert_eq!(store.count_folder_messages(&broken.id).unwrap(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn batch_2a_partial_filters_uid_matching_unknown_encoding_and_older_sync_guards() {
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), 10, vec![
                    MockMsg {
                        uid: 1, seen: false, flagged: false,
                        raw: b"From: bot@alerts.example\r\nTo: a@x.com\r\nMessage-ID: <p1@x.com>\r\nSubject: Alert1\r\nDate: Fri, 20 Dec 2026 01:00:00 +0000\r\n\r\nhello\r\n".to_vec(),
                    },
                    MockMsg {
                        uid: 2, seen: false, flagged: false,
                        raw: b"From: s@x.com\r\nTo: a@x.com\r\nMessage-ID: <p2@x.com>\r\nSubject: AttMsg\r\nDate: Fri, 20 Dec 2026 02:00:00 +0000\r\n\r\nbody\r\n".to_vec(),
                    },
                ]),
            ],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_2a_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_2a".into(),
            kind: AccountKind::Imap,
            email: "a@x.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@x.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let other_acct = Account { id: "acc_other".into(), email: "o@x.com".into(), ..acct.clone() };
        store.upsert_account(&other_acct).unwrap();
        let other_fld = store.get_or_create_folder("acc_other", "INBOX", FolderRole::Inbox).unwrap();

        // Filter archiving mail from bot@alerts.example should apply to partial_items and clear notify_candidate.
        store.upsert_filter(&rustyfox_core::filters::FilterRule {
            id: "flt_arch".into(),
            name: "Archive alerts".into(),
            enabled: true,
            priority: 1,
            match_mode: rustyfox_core::filters::FilterMatchMode::All,
            account_id: Some("acc_2a".into()),
            conditions: vec![rustyfox_core::filters::FilterCondition {
                field: rustyfox_core::filters::FilterField::From,
                op: rustyfox_core::filters::FilterOp::Contains,
                value: "bot@alerts.example".into(),
            }],
            actions: vec![rustyfox_core::filters::FilterAction::Archive],
            stop_processing: false,
            created_at: 1,
            updated_at: 1,
        }).unwrap();

        let mut pol = AccountSyncPolicy::default_for_account("acc_2a");
        pol.download_scope = SyncDownloadScope::BodyOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@x.com", "pw", false).await.unwrap();
        // Because mock omits BODYSTRUCTURE, BodyOnly must stay conservative (headers_only) and STILL run filters!
        let sum = sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 50, SyncMode::Full, &pol).await.unwrap();
        assert_eq!(sum.filters_matched, 1);
        assert!(sum.newly_fetched_inbox_ids.is_empty());
        let archive = store.find_folder_by_role("acc_2a", FolderRole::Archive).unwrap().unwrap();
        assert_eq!(store.count_folder_messages(&archive.id).unwrap(), 1);
        let archived_id = store.list_folder_message_ids(&archive.id).unwrap().pop().unwrap();
        let archived = store.get_message_detail(&archived_id).unwrap().unwrap();
        assert_eq!(archived.header.sync_state, MessageSyncState::HeadersOnly);

        // sync_folder_older_messages rejects cross-account folder_id.
        let cross_err = sync_folder_older_messages(&store, &eml_store, &acct, "pw", &other_fld.id, 10).await;
        assert!(cross_err.is_err());

        // sync_folder_older_on_session rejects UIDVALIDITY mismatch before fetching stale UIDs.
        let mut inbox_2a = store.find_folder_by_role("acc_2a", FolderRole::Inbox).unwrap().unwrap();
        inbox_2a.uid_validity = Some(999);
        let uv_err = sync_folder_older_on_session(
            &store, &eml_store, &acct, &mut s, &caps, &inbox_2a, &pol, None, None, &HashSet::new(), 10,
        ).await;
        assert!(uv_err.is_err());

        // fetch_imap_attachment_section_on_session does NOT decode unknown encoding as base64.
        state.lock().unwrap().sections.insert(("INBOX".into(), 2, "2".into()), b"PlainRaw!".to_vec());
        let got_bytes = fetch_imap_attachment_section_on_session(&mut s, "INBOX", None, 2, "2").await.unwrap();
        assert_eq!(got_bytes, b"PlainRaw!");

        let _ = s.logout().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn sync_selected_folders_bypasses_exclusion_and_ignores_cross_account_ids() {
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".into(),
                "\\HasNoChildren".into(),
                1,
                vec![MockMsg {
                    uid: 1,
                    seen: false,
                    flagged: false,
                    raw: b"From: a@example.com\r\nSubject: Root\r\nMessage-ID: <root@example.com>\r\n\r\nHi\r\n".to_vec(),
                }],
            )],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_sel_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_sel".into(),
            kind: AccountKind::Imap,
            email: "s@x.com".into(),
            display_name: "S".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "s@x.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let other = Account { id: "acc_sel_other".into(), email: "o@x.com".into(), ..acct.clone() };
        store.upsert_account(&other).unwrap();
        let inbox = store.get_or_create_folder("acc_sel", "INBOX", FolderRole::Inbox).unwrap();
        let other_inbox = store.get_or_create_folder("acc_sel_other", "INBOX", FolderRole::Inbox).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account("acc_sel");
        pol.excluded_folders = vec!["INBOX".into()];
        store.upsert_account_sync_policy(&pol).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, mut caps) = login_and_prepare_session(c, "s@x.com", "pw", false).await.unwrap();
        let target_ids = vec![inbox.id.clone(), other_inbox.id.clone()];
        let events = Arc::new(Mutex::new(Vec::<SyncProgressEvent>::new()));
        let events_cb = events.clone();
        let progress_fn = move |ev: SyncProgressEvent| {
            events_cb.lock().unwrap().push(ev);
        };
        let sum = sync_session_imap_with_target::<TcpStream, NoReconnect>(
            &store,
            &eml_store,
            &acct,
            &mut s,
            &mut caps,
            50,
            SyncMode::Full,
            &pol,
            Some(&target_ids),
            None,
            Some(&progress_fn),
        )
        .await
        .unwrap();
        assert_eq!(sum.folders_synced, 1);
        assert_eq!(sum.messages_fetched, 1);
        assert_eq!(store.count_folder_messages(&other_inbox.id).unwrap(), 0);
        {
            let recorded = events.lock().unwrap();
            assert!(recorded.iter().any(|e| e.stage == "syncing_folder" && e.folder_index == 1 && e.folder_total == 1));
            assert!(recorded.iter().any(|e| e.stage == "fetching" && e.fetched == 1 && e.total == 1));
        }
        let _ = s.logout().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn hydrate_falls_back_to_full_when_server_omits_bodystructure() {
        let now_rfc = Utc::now().to_rfc2822();
        let raw = format!(
            "From: a@example.com\r\nTo: b@example.com\r\nMessage-ID: <nobs@example.com>\r\nSubject: No BS\r\nDate: {now_rfc}\r\n\r\nFull fallback body\r\n"
        );
        // Mock server returns NO BODYSTRUCTURE by default unless registered in `bad_bs_uids`.
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".into(),
                "\\HasNoChildren".into(),
                10,
                vec![MockMsg {
                    uid: 7,
                    seen: false,
                    flagged: false,
                    raw: raw.into_bytes(),
                }],
            )],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_miss_bs_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_nobs".into(),
            kind: AccountKind::Imap,
            email: "b@example.com".into(),
            display_name: "B".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "b@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let inbox = store.get_or_create_folder("acc_nobs", "INBOX", FolderRole::Inbox).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account("acc_nobs");
        pol.download_scope = SyncDownloadScope::HeadersOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let hdr_detail = rustyfox_core::eml::parse_header_only_bytes(
            b"From: a@example.com\r\nSubject: No BS\r\n",
            ParseEmlParams {
                id: "m_nobs".into(),
                account_id: "acc_nobs",
                folder_id: &inbox.id,
                imap_uid: Some(7),
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: false,
                is_starred: false,
            },
            512,
            vec![],
        );
        store.insert_message(&hdr_detail).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, _caps) = login_and_prepare_session(c, "b@example.com", "pw", false).await.unwrap();

        // Even with reconnector = None, missing BODYSTRUCTURE falls back on the same session to full BODY.PEEK[].
        let hydrated = hydrate_message_with_reconnect::<TcpStream, NoReconnect>(
            &store,
            &eml_store,
            &acct,
            &mut s,
            &hdr_detail,
            &inbox,
            &pol,
            false,
            None,
        )
        .await
        .unwrap();
        let _ = s.logout().await;
        assert_eq!(hydrated.header.sync_state, MessageSyncState::Full);
        assert!(hydrated.text_body.contains("Full fallback body"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn p0_hydrate_rejects_uidvalidity_mismatch_without_overwriting_eml() {
        let now_rfc = chrono::Utc::now().to_rfc2822();
        let raw = format!(
            "From: a@example.com\r\nTo: b@example.com\r\nMessage-ID: <uv@example.com>\r\nSubject: Wrong UID\r\nDate: {now_rfc}\r\n\r\nDifferent message\r\n"
        );
        // Server reports UIDVALIDITY = 999 while local folder recorded UIDVALIDITY = 10.
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".into(),
                "\\HasNoChildren".into(),
                999,
                vec![MockMsg {
                    uid: 7,
                    seen: false,
                    flagged: false,
                    raw: raw.into_bytes(),
                }],
            )],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_uv_mismatch_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_uv".into(),
            kind: AccountKind::Imap,
            email: "b@example.com".into(),
            display_name: "B".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "b@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let mut inbox = store.get_or_create_folder("acc_uv", "INBOX", FolderRole::Inbox).unwrap();
        inbox.uid_validity = Some(10);
        let pol = AccountSyncPolicy::default_for_account("acc_uv");
        let hdr_detail = rustyfox_core::eml::parse_header_only_bytes(
            b"From: old@example.com\r\nSubject: Old Message\r\n",
            ParseEmlParams {
                id: "msg_uv_7".into(),
                account_id: "acc_uv",
                folder_id: &inbox.id,
                imap_uid: Some(7),
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: false,
                is_starred: false,
            },
            256,
            vec![],
        );
        store.insert_message(&hdr_detail).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, _caps) = login_and_prepare_session(c, "b@example.com", "pw", false).await.unwrap();
        let err = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s,
            &hdr_detail,
            &inbox,
            &pol,
            true,
        )
        .await
        .expect_err("UIDVALIDITY mismatch must abort hydration");
        assert!(err.to_string().contains("UIDVALIDITY changed"));
        let unchanged = store.get_message_detail("msg_uv_7").unwrap().unwrap();
        assert_eq!(unchanged.header.sync_state, MessageSyncState::HeadersOnly);
        assert!(unchanged.header.eml_rel_path.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b1_status_skips_20_unchanged_folders_handles_mutations_truncation_missing_and_bad() {
        let mut folders = vec![(
            "INBOX".to_string(),
            String::new(),
            100u32,
            vec![MockMsg {
                uid: 1,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: Inbox 1\r\nMessage-ID: <in1@t.com>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\nHi\r\n".to_vec(),
            }],
        )];
        for i in 1..=20 {
            folders.push((
                format!("Folder_{i:02}"),
                String::new(),
                200 + i,
                vec![MockMsg {
                    uid: 10,
                    seen: true,
                    flagged: false,
                    raw: format!(
                        "From: a@t.com\r\nSubject: F{i}\r\nMessage-ID: <f{i}_10@t.com>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\nBody {i}\r\n"
                    )
                    .into_bytes(),
                }],
            ));
        }

        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders,
            ..MultiFolderMockState::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_b1_status_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_b1".into(),
            kind: AccountKind::Imap,
            email: "u@t.com".into(),
            display_name: "U".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "u@t.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        let connect_session = |addr: std::net::SocketAddr| async move {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            login_and_prepare_session(c, "u@t.com", "pw", false).await.unwrap()
        };

        // Sync 1: initializes snapshots for all 21 folders
        let (mut s1, caps1) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s1, &caps1, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 2 (automatic Full, nothing changed): ONLY INBOX is SELECTed; all 20 non-INBOX folders skipped via STATUS!
        state.lock().unwrap().selected_order.clear();
        state.lock().unwrap().status_order.clear();
        let (mut s2, caps2) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s2, &caps2, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order, vec!["INBOX".to_string()]);
        assert_eq!(state.lock().unwrap().status_order.len(), 20);

        // Sync 3: delete+add cancels MESSAGES count in Folder_05 (UID 10 -> UID 11) -> UIDNEXT changed -> MUST SELECT Folder_05!
        {
            let mut st = state.lock().unwrap();
            st.selected_order.clear();
            let f5 = st.folders.iter_mut().find(|(n, _, _, _)| n == "Folder_05").unwrap();
            f5.3 = vec![MockMsg {
                uid: 11,
                seen: true,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: F5 replaced\r\nMessage-ID: <f5_11@t.com>\r\nDate: Mon, 02 Dec 2026 10:00:00 +0000\r\n\r\nNew\r\n".to_vec(),
            }];
        }
        let (mut s3, caps3) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s3, &caps3, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(
            state.lock().unwrap().selected_order,
            vec!["INBOX".to_string(), "Folder_05".to_string()]
        );

        // Sync 4: ManualFull NEVER skips via STATUS
        state.lock().unwrap().selected_order.clear();
        let (mut s4, caps4) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s4, &caps4, 200, SyncMode::ManualFull)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 5: STATUS missing UNSEEN -> falls back to SELECT for all folders
        {
            let mut st = state.lock().unwrap();
            st.selected_order.clear();
            st.status_omit_unseen = true;
        }
        let (mut s5, caps5) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s5, &caps5, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 6: STATUS BAD -> disables STATUS for session and falls back cleanly without error
        {
            let mut st = state.lock().unwrap();
            st.selected_order.clear();
            st.status_omit_unseen = false;
            st.status_bad = true;
        }
        let (mut s6, caps6) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s6, &caps6, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 7: Truncated folder (`max_per_folder = 1` with 3 messages) MUST NOT mark sync_complete,
        // so the next sync continues backfilling remaining messages.
        {
            let mut st = state.lock().unwrap();
            st.status_bad = false;
            st.selected_order.clear();
            let f1 = st.folders.iter_mut().find(|(n, _, _, _)| n == "Folder_01").unwrap();
            f1.3.push(MockMsg {
                uid: 12,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: F1_12\r\nMessage-ID: <f1_12@t.com>\r\nDate: Tue, 02 Dec 2026 10:00:00 +0000\r\n\r\n12\r\n".to_vec(),
            });
            f1.3.push(MockMsg {
                uid: 13,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: F1_13\r\nMessage-ID: <f1_13@t.com>\r\nDate: Wed, 03 Dec 2026 10:00:00 +0000\r\n\r\n13\r\n".to_vec(),
            });
        }
        let (mut s7a, caps7a) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s7a, &caps7a, 1, SyncMode::Full)
            .await
            .unwrap();
        let f1_id = store
            .list_folders(&acct.id)
            .unwrap()
            .into_iter()
            .find(|f| f.imap_name == "Folder_01")
            .unwrap()
            .id;
        assert!(!store.get_folder_sync_snapshot(&f1_id).unwrap().sync_complete);
        assert_eq!(store.count_folder_messages(&f1_id).unwrap(), 2);

        // Next sync with same STATUS still selects Folder_01 and downloads the remaining message!
        state.lock().unwrap().selected_order.clear();
        let (mut s7b, caps7b) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s7b, &caps7b, 1, SyncMode::Full)
            .await
            .unwrap();
        assert!(state.lock().unwrap().selected_order.contains(&"Folder_01".to_string()));
        assert_eq!(store.count_folder_messages(&f1_id).unwrap(), 3);
        assert!(store.get_folder_sync_snapshot(&f1_id).unwrap().sync_complete);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b2_condstore_syncs_flags_new_msgs_and_deletions_matching_full_sync_and_handles_regression() {
        let mut folder_modseq = HashMap::new();
        folder_modseq.insert("INBOX".to_string(), 100u64);
        let mut msg_modseq = HashMap::new();
        msg_modseq.insert(("INBOX".to_string(), 1), 100u64);
        msg_modseq.insert(("INBOX".to_string(), 2), 100u64);
        msg_modseq.insert(("INBOX".to_string(), 3), 100u64);

        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".to_string(),
                String::new(),
                77,
                vec![
                    MockMsg {
                        uid: 1,
                        seen: false,
                        flagged: false,
                        raw: b"From: a@t.com\r\nSubject: M1\r\nMessage-ID: <cs1@t.com>\r\nDate: Mon, 01 Dec 2026 09:00:00 +0000\r\n\r\n1\r\n".to_vec(),
                    },
                    MockMsg {
                        uid: 2,
                        seen: true,
                        flagged: false,
                        raw: b"From: a@t.com\r\nSubject: M2\r\nMessage-ID: <cs2@t.com>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\n2\r\n".to_vec(),
                    },
                    MockMsg {
                        uid: 3,
                        seen: false,
                        flagged: false,
                        raw: b"From: a@t.com\r\nSubject: M3\r\nMessage-ID: <cs3@t.com>\r\nDate: Mon, 01 Dec 2026 11:00:00 +0000\r\n\r\n3\r\n".to_vec(),
                    },
                ],
            )],
            advertise_condstore: true,
            folder_modseq,
            msg_modseq,
            ..MultiFolderMockState::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let make_env = |tag: &str| {
            let dir = std::env::temp_dir().join(format!("rustyfox_b2_{tag}_{}", Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
            let eml_store = EmlStore::new(&dir).unwrap();
            let acct = Account {
                id: "acc_b2".into(),
                kind: AccountKind::Imap,
                email: "u@t.com".into(),
                display_name: "U".into(),
                imap_host: "127.0.0.1".into(),
                imap_port: addr.port(),
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "127.0.0.1".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "u@t.com".into(),
                send_imap_id: false,
                auto_append_sent: false,
            };
            store.upsert_account(&acct).unwrap();
            (dir, store, eml_store, acct)
        };

        let (dir_cs, store_cs, eml_cs, acct_cs) = make_env("cs");
        let (dir_full, store_full, eml_full, acct_full) = make_env("full");

        let connect = || async {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            login_and_prepare_session(c, "u@t.com", "pw", false).await.unwrap()
        };

        // Initial full sync on both stores
        let (mut s1, caps1) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s1, &caps1, 200, SyncMode::Full).await.unwrap();
        let (mut s2, caps2) = connect().await;
        sync_session_imap_with_mode(&store_full, &eml_full, &acct_full, &mut s2, &caps2, 200, SyncMode::ManualFull).await.unwrap();

        // Apply mutations on server:
        // - UID 1 becomes \Seen \Flagged (modseq 105)
        // - UID 2 is expunged
        // - UID 4 arrives unread (modseq 106)
        {
            let mut st = state.lock().unwrap();
            st.changed_since_queries.clear();
            let inbox = st.folders.iter_mut().find(|(n, _, _, _)| n == "INBOX").unwrap();
            inbox.3.retain(|m| m.uid != 2);
            let m1 = inbox.3.iter_mut().find(|m| m.uid == 1).unwrap();
            m1.seen = true;
            m1.flagged = true;
            inbox.3.push(MockMsg {
                uid: 4,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: M4\r\nMessage-ID: <cs4@t.com>\r\nDate: Mon, 01 Dec 2026 12:00:00 +0000\r\n\r\n4\r\n".to_vec(),
            });
            st.folder_modseq.insert("INBOX".into(), 106);
            st.msg_modseq.insert(("INBOX".into(), 1), 105);
            st.msg_modseq.insert(("INBOX".into(), 4), 106);
        }

        // Sync store_cs via CONDSTORE incremental path; sync store_full via ManualFull path
        let (mut s3, caps3) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s3, &caps3, 200, SyncMode::Full).await.unwrap();
        assert_eq!(
            state.lock().unwrap().changed_since_queries,
            vec![("INBOX".to_string(), 100u64)]
        );

        let (mut s4, caps4) = connect().await;
        sync_session_imap_with_mode(&store_full, &eml_full, &acct_full, &mut s4, &caps4, 200, SyncMode::ManualFull).await.unwrap();

        let state_snapshot = |store: &StorageStore| -> Vec<(Option<u32>, bool, bool)> {
            let mut v: Vec<_> = store
                .search_messages("", 100)
                .unwrap()
                .into_iter()
                .map(|m| (m.imap_uid, m.is_read, m.is_starred))
                .collect();
            v.sort_by_key(|t| t.0);
            v
        };
        let expected = vec![(Some(1), true, true), (Some(3), false, false), (Some(4), false, false)];
        assert_eq!(state_snapshot(&store_cs), expected);
        assert_eq!(state_snapshot(&store_cs), state_snapshot(&store_full));

        // Modseq regression (server drops from 106 -> 50) must fall back to full path without issuing CHANGEDSINCE
        {
            let mut st = state.lock().unwrap();
            st.changed_since_queries.clear();
            st.folder_modseq.insert("INBOX".into(), 50);
            let inbox = st.folders.iter_mut().find(|(n, _, _, _)| n == "INBOX").unwrap();
            inbox.3.iter_mut().find(|m| m.uid == 3).unwrap().seen = true;
        }
        let (mut s5, caps5) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s5, &caps5, 200, SyncMode::Full).await.unwrap();
        assert!(state.lock().unwrap().changed_since_queries.is_empty());
        assert_eq!(
            state_snapshot(&store_cs),
            vec![(Some(1), true, true), (Some(3), true, false), (Some(4), false, false)]
        );

        // Non-empty folder returning empty UID SEARCH ALL under CONDSTORE must NOT wipe local messages
        {
            let mut st = state.lock().unwrap();
            st.return_empty_search_folders.insert("INBOX".into());
            st.folder_modseq.insert("INBOX".into(), 60);
        }
        let (mut s6, caps6) = connect().await;
        let _ = sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s6, &caps6, 200, SyncMode::Full).await;
        assert_eq!(
            state_snapshot(&store_cs),
            vec![(Some(1), true, true), (Some(3), true, false), (Some(4), false, false)]
        );

        // Pending writeback on UID 3 prevents modseq advance and preserves local unread state
        let inbox_id = store_cs
            .list_folders(&acct_cs.id)
            .unwrap()
            .into_iter()
            .find(|f| f.imap_name == "INBOX")
            .unwrap()
            .id;
        let before_modseq = store_cs.get_folder_sync_snapshot(&inbox_id).unwrap().highest_modseq;
        let pending_op_id = store_cs
            .enqueue_imap_op(&acct_cs.id, "set_flags", "INBOX", None, 3, r#"{"is_read":false}"#, "")
            .unwrap();
        {
            let mut st = state.lock().unwrap();
            st.return_empty_search_folders.remove("INBOX");
            st.fail_store_folders.insert("INBOX".into());
            st.folder_modseq.insert("INBOX".into(), 70);
            st.msg_modseq.insert(("INBOX".into(), 3), 70);
            st.folders[0].3.iter_mut().find(|m| m.uid == 3).unwrap().flagged = true;
        }
        let (mut s7, caps7) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s7, &caps7, 200, SyncMode::Full).await.unwrap();
        assert_eq!(
            store_cs.get_folder_sync_snapshot(&inbox_id).unwrap().highest_modseq,
            before_modseq,
            "modseq must not advance when a UID flag update was skipped due to pending writeback"
        );
        let m3_after = store_cs
            .search_messages("M3", 10)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert!(!m3_after.is_starred, "skipped UID 3 must not overwrite local flags");

        // Clear pending op and run 5 randomized server-mutation rounds comparing CONDSTORE vs Full sync
        state.lock().unwrap().fail_store_folders.remove("INBOX");
        store_cs.delete_pending_imap_op(pending_op_id).unwrap();
        let mut rng: u64 = 0x5EED_C0AD_5702_E123;
        let mut next_uid: u32 = 5;
        let mut cur_modseq: u64 = 70;
        for round in 0..5u64 {
            {
                let mut st_guard = state.lock().unwrap();
                let st = &mut *st_guard;
                let msgs = &mut st.folders[0].3;
                let msg_modseq = &mut st.msg_modseq;
                for _step in 0..3 {
                    rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    match (rng >> 32) % 3 {
                        0 => {
                            // Add new message
                            cur_modseq += 1;
                            let u = next_uid;
                            next_uid += 1;
                            msgs.push(MockMsg {
                                uid: u,
                                seen: (rng & 1) == 1,
                                flagged: (rng & 2) == 2,
                                raw: format!(
                                    "From: r@t.com\r\nSubject: R{round}_{u}\r\nMessage-ID: <r{round}_{u}@t.com>\r\nDate: Tue, 02 Dec 2026 12:00:00 +0000\r\n\r\nbody {u}\r\n"
                                )
                                .into_bytes(),
                            });
                            msg_modseq.insert(("INBOX".into(), u), cur_modseq);
                        }
                        1 if !msgs.is_empty() => {
                            // Toggle flags on an existing message
                            cur_modseq += 1;
                            let idx = ((rng >> 16) as usize) % msgs.len();
                            msgs[idx].seen = !msgs[idx].seen;
                            if (rng & 4) != 0 {
                                msgs[idx].flagged = !msgs[idx].flagged;
                            }
                            let u = msgs[idx].uid;
                            msg_modseq.insert(("INBOX".into(), u), cur_modseq);
                        }
                        2 if msgs.len() > 1 => {
                            // Expunge one message
                            cur_modseq += 1;
                            let idx = ((rng >> 16) as usize) % msgs.len();
                            let removed = msgs.remove(idx);
                            msg_modseq.remove(&("INBOX".into(), removed.uid));
                        }
                        _ => {}
                    }
                }
                st.folder_modseq.insert("INBOX".into(), cur_modseq);
            }
            let (mut sc, capsc) = connect().await;
            sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut sc, &capsc, 200, SyncMode::Full).await.unwrap();
            let (mut sf, capsf) = connect().await;
            sync_session_imap_with_mode(&store_full, &eml_full, &acct_full, &mut sf, &capsf, 200, SyncMode::ManualFull).await.unwrap();
            assert_eq!(
                state_snapshot(&store_cs),
                state_snapshot(&store_full),
                "CONDSTORE state diverged from Full sync at round {round}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir_cs);
        let _ = std::fs::remove_dir_all(&dir_full);
    }
}
