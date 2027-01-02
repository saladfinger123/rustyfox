use std::{
    collections::VecDeque,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use chrono::{DateTime, Utc};
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes, parse_x_mozilla_status},
    mime::infer_folder_role,
    model::Account,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    StorageError, StorageStore,
    eml_store::{EmlStore, hex_sha256, sanitize_path_segment},
};

pub const DEFAULT_MAX_MBOX_MESSAGE_BYTES: usize = 128 * 1024 * 1024;
const MAX_EML_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_IMPORT_DIR_DEPTH: usize = 32;
/// Maximum directory depth scanned under `Mail/` during `rebuild_index`.
/// Strictly above `EmlStore` paths produced by `MAX_IMPORT_DIR_DEPTH` imports
/// (`1 account + 33 folder segments + 1 YYYY-MM = 35`) and non-extended Win32 `MAX_PATH` trees,
/// while still bounding pathological directory nesting and counting any skipped subtree in `errors`.
const MAX_REBUILD_EML_DEPTH: usize = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DedupScope {
    /// Deduplicate by `Message-ID` across the entire target account (default for manual import
    /// and merging into an existing IMAP account).
    #[default]
    Account,
    /// Deduplicate only within the target folder so the same message kept in two folders is
    /// preserved in both, while re-importing the same folder still adds zero duplicates.
    Folder,
}

#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Optional target existing IMAP account ID to merge into (deduplicating by Message-ID).
    /// When `None`, creates/uses an isolated `LocalArchive` account.
    pub merge_account_id: Option<String>,
    /// Optional explicit, deterministic `LocalArchive` account ID (ignored when
    /// `merge_account_id` is set). Prevents collisions across different profiles/sources that
    /// share the same display name.
    pub archive_account_id: Option<String>,
    /// Display name for the created `LocalArchive` account (ignored when `merge_account_id` is set).
    pub archive_name: String,
    /// Deduplication scope (`Account` by default; `Folder` for client migration).
    pub dedup_scope: DedupScope,
    /// When `true`, source folder open/read I/O errors are recorded in `failed_folders` and
    /// remaining folders continue; fatal target DB / disk-full / `.eml` write errors still abort.
    pub continue_on_folder_error: bool,
    /// Number of messages committed per SQLite transaction (recommended 500-1000).
    pub batch_size: usize,
    /// Maximum single message byte length before rejecting as malformed/oversized to prevent OOM.
    pub max_message_bytes: usize,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            merge_account_id: None,
            archive_account_id: None,
            archive_name: "本地归档".to_string(),
            dedup_scope: DedupScope::Account,
            continue_on_folder_error: false,
            batch_size: 500,
            max_message_bytes: DEFAULT_MAX_MBOX_MESSAGE_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FailedFolderImport {
    pub folder_name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FailedMessageItem {
    pub folder_name: String,
    pub reason: String,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct FolderImportTarget {
    pub path: PathBuf,
    pub folder_path: String,
    pub is_maildir: bool,
    /// When set during discovery (e.g. a non-empty file with a sibling `.msf` whose header is
    /// not a valid `From ` mbox separator), the folder is reported as a failed folder instead of
    /// being silently skipped.
    pub corrupted_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlledImportOutcome {
    pub stats: ImportStats,
    pub failed_folders: Vec<FailedFolderImport>,
    pub failed_messages: Vec<FailedMessageItem>,
    pub failed_messages_count: usize,
    pub fatal_error: Option<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ImportStats {
    pub account_id: String,
    pub folders_touched: usize,
    pub imported: usize,
    pub skipped_expunged: usize,
    pub skipped_duplicates: usize,
    pub errors: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ImportProgress {
    pub phase: String,
    pub current_folder: String,
    pub folders_touched: usize,
    pub imported: usize,
    pub skipped_expunged: usize,
    pub skipped_duplicates: usize,
    pub errors: usize,
    #[serde(default)]
    pub failed_folders: usize,
    #[serde(default)]
    pub failed_messages: usize,
    pub done: bool,
}

impl ImportProgress {
    fn from_stats(
        phase: &str,
        current_folder: &str,
        stats: &ImportStats,
        failed_folders: usize,
        failed_messages: usize,
        done: bool,
    ) -> Self {
        Self {
            phase: phase.to_string(),
            current_folder: current_folder.to_string(),
            folders_touched: stats.folders_touched,
            imported: stats.imported,
            skipped_expunged: stats.skipped_expunged,
            skipped_duplicates: stats.skipped_duplicates,
            errors: stats.errors,
            failed_folders,
            failed_messages,
            done,
        }
    }
}

fn record_failed_message(
    list: &mut Vec<FailedMessageItem>,
    count_total: &mut usize,
    folder_name: &str,
    reason: &str,
) {
    *count_total += 1;
    if let Some(existing) = list
        .iter_mut()
        .find(|item| item.folder_name == folder_name && item.reason == reason)
    {
        existing.count += 1;
    } else {
        list.push(FailedMessageItem {
            folder_name: folder_name.to_string(),
            reason: reason.to_string(),
            count: 1,
        });
    }
}

pub(crate) fn classify_fatal_storage_error(err: &StorageError) -> String {
    match err {
        StorageError::Io(io_err) => {
            if matches!(io_err.raw_os_error(), Some(112 | 39 | 28))
                || io_err.kind() == std::io::ErrorKind::StorageFull
            {
                "disk_full".to_string()
            } else if io_err.kind() == std::io::ErrorKind::PermissionDenied {
                "permission_denied".to_string()
            } else {
                "storage_write_failed".to_string()
            }
        }
        StorageError::Sqlite(sql_err) => {
            if let rusqlite::Error::SqliteFailure(code, _) = sql_err {
                match code.code {
                    rusqlite::ErrorCode::DiskFull => return "disk_full".to_string(),
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                        return "database_locked".to_string();
                    }
                    rusqlite::ErrorCode::ReadOnly => return "permission_denied".to_string(),
                    _ => {}
                }
            }
            let lower = sql_err.to_string().to_ascii_lowercase();
            if lower.contains("disk is full") || lower.contains("disk full") {
                "disk_full".to_string()
            } else if lower.contains("locked") || lower.contains("busy") {
                "database_locked".to_string()
            } else {
                "storage_write_failed".to_string()
            }
        }
        _ => "storage_write_failed".to_string(),
    }
}

/// Ignored non-mbox sidecar extensions commonly found in Thunderbird Mail profiles.
const SKIP_MBOX_EXTENSIONS: &[&str] = &[
    "msf", "dat", "json", "sqlite", "sqlite-wal", "sqlite-shm", "db", "ini", "txt", "html", "htm",
    "xml", "rdf", "log", "bak", "tmp", "wdseml", "eml", "sbd",
];

fn ensure_target_account(store: &StorageStore, opts: &ImportOptions) -> Result<String, StorageError> {
    if let Some(ref existing_id) = opts.merge_account_id {
        if store.get_account(existing_id)?.is_some() {
            return Ok(existing_id.clone());
        }
        return Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("merge target account not found: {existing_id}"),
        )));
    }
    let acct_id = if let Some(ref explicit) = opts.archive_account_id
        && !explicit.trim().is_empty()
    {
        explicit.trim().to_string()
    } else {
        let slug = sanitize_path_segment(&opts.archive_name);
        format!("archive_{slug}")
    };
    if store.get_account(&acct_id)?.is_none() {
        let acct = Account::new_local_archive(&acct_id, &opts.archive_name);
        store.upsert_account(&acct)?;
    }
    Ok(acct_id)
}

/// Pure Windows reparse-point classifier matching Win32 `IsReparseTagNameSurrogate`
/// (`reparse_tag & 0x2000_0000 != 0`) and Rust stdlib's `FileType::new` in
/// `library/std/src/sys/fs/windows.rs`.
///
/// Only name-surrogate reparse points (symlinks `0xA000_000C`, directory junctions/mount points
/// `0xA000_0003`) redirect traversal to another target. Non-name-surrogate reparse points such as
/// OneDrive cloud placeholders (`0x9000_*01A`), WOF compression (`0x8000_0017`), and NTFS
/// deduplication (`0x8000_0013`) stay inside the current tree and must not be skipped.
#[cfg(test)]
pub(crate) fn is_name_surrogate_reparse_point(file_attributes: u32, reparse_tag: u32) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const IO_REPARSE_TAG_NAME_SURROGATE_BIT: u32 = 0x2000_0000;
    (file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        && (reparse_tag & IO_REPARSE_TAG_NAME_SURROGATE_BIT) != 0
}

/// Returns `true` for symbolic links and (on Windows) name-surrogate reparse points such as
/// NTFS directory junctions, while permitting non-name-surrogate reparse points (OneDrive cloud
/// files/folders, WOF compression, deduplication).
///
/// On Windows, Rust's `std::fs::FileType::is_symlink()` evaluates
/// `FILE_ATTRIBUTE_REPARSE_POINT && (reparse_tag & 0x2000_0000 != 0)`.
pub(crate) fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

fn sanitize_source_io_reason(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound => "file not found".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        std::io::ErrorKind::InvalidData => "invalid or corrupted file data".to_string(),
        _ => format!("read error ({:?})", err.kind()),
    }
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

enum FolderStreamError {
    /// Non-fatal source read/open failure: isolate to this folder when `continue_on_folder_error`.
    SourceIo(std::io::Error),
    /// Fatal target DB, `.eml` write, or disk-full error: abort the entire import immediately.
    Fatal(StorageError),
}

enum FolderStreamOutcome {
    Completed,
    Cancelled,
}

/// Stream-import a single Thunderbird `mbox` file or an entire Thunderbird Mail directory tree
/// (recursively preserving `.sbd` folder hierarchy).
///
/// Uses `BufReader::read_until(b'\n')` line-by-line streaming so 20 GB+ single-file mbox archives
/// never load into memory at once.
pub fn import_mbox_path(
    store: &StorageStore,
    eml_store: &EmlStore,
    source_path: &Path,
    opts: &ImportOptions,
) -> Result<ImportStats, StorageError> {
    import_mbox_path_with_progress(store, eml_store, source_path, opts, |_| {})
}

/// Stream-import Thunderbird `mbox` archive(s) while reporting incremental [`ImportProgress`] snapshots.
pub fn import_mbox_path_with_progress<F: FnMut(&ImportProgress)>(
    store: &StorageStore,
    eml_store: &EmlStore,
    source_path: &Path,
    opts: &ImportOptions,
    mut on_progress: F,
) -> Result<ImportStats, StorageError> {
    let account_id = ensure_target_account(store, opts)?;

    let mut targets: Vec<(PathBuf, String)> = Vec::new();
    let mut skipped_entries = 0usize;
    if source_path.is_file() {
        let fname = source_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("INBOX")
            .to_string();
        targets.push((source_path.to_path_buf(), fname));
    } else if source_path.is_dir() {
        // Explicitly selected root directory (including a user-chosen junction root) is allowed,
        // while all nested symlinks/reparse points and over-depth `.sbd` folders are skipped and
        // surfaced via `stats.errors`.
        collect_thunderbird_mbox_files(source_path, "", 0, &mut targets, &mut skipped_entries)?;
    } else {
        return Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("mbox source not found: {}", source_path.display()),
        )));
    }

    let batch_size = opts.batch_size.clamp(1, 5_000);
    let max_msg_bytes = if opts.max_message_bytes == 0 {
        DEFAULT_MAX_MBOX_MESSAGE_BYTES
    } else {
        opts.max_message_bytes.max(1024)
    };
    let folder_targets: Vec<FolderImportTarget> = targets
        .into_iter()
        .map(|(path, folder_path)| FolderImportTarget {
            path,
            folder_path,
            is_maildir: false,
            corrupted_reason: None,
        })
        .collect();
    let outcome = import_folder_targets_inner(
        store,
        eml_store,
        &account_id,
        &folder_targets,
        opts.dedup_scope,
        opts.continue_on_folder_error,
        batch_size,
        max_msg_bytes,
        skipped_entries,
        None,
        &mut on_progress,
    )?;
    Ok(outcome.stats)
}

/// Stream-import an explicit list of mbox or Maildir folder targets with cancellation,
/// per-folder deduplication, deterministic archive IDs, and per-folder source error isolation.
pub fn import_folder_targets_controlled<F: FnMut(&ImportProgress)>(
    store: &StorageStore,
    eml_store: &EmlStore,
    targets: &[FolderImportTarget],
    opts: &ImportOptions,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<ControlledImportOutcome, StorageError> {
    let account_id = ensure_target_account(store, opts)?;
    let batch_size = opts.batch_size.clamp(1, 5_000);
    let max_msg_bytes = if opts.max_message_bytes == 0 {
        DEFAULT_MAX_MBOX_MESSAGE_BYTES
    } else {
        opts.max_message_bytes.max(1024)
    };
    import_folder_targets_inner(
        store,
        eml_store,
        &account_id,
        targets,
        opts.dedup_scope,
        opts.continue_on_folder_error,
        batch_size,
        max_msg_bytes,
        0,
        cancel,
        &mut on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn import_folder_targets_inner(
    store: &StorageStore,
    eml_store: &EmlStore,
    account_id: &str,
    targets: &[FolderImportTarget],
    dedup_scope: DedupScope,
    continue_on_folder_error: bool,
    batch_size: usize,
    max_msg_bytes: usize,
    initial_errors: usize,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(&ImportProgress),
) -> Result<ControlledImportOutcome, StorageError> {
    let mut stats = ImportStats {
        account_id: account_id.to_string(),
        errors: initial_errors,
        ..ImportStats::default()
    };
    let mut failed_folders = Vec::new();
    let mut failed_messages = Vec::new();
    let mut failed_messages_count = 0usize;
    let mut fatal_error: Option<String> = None;
    let mut cancelled = false;
    let mut last_folder = String::new();

    for target in targets {
        if is_cancelled(cancel) {
            cancelled = true;
            break;
        }
        stats.folders_touched += 1;
        last_folder = target.folder_path.clone();
        let phase = if target.is_maildir { "maildir" } else { "mbox" };
        on_progress(&ImportProgress::from_stats(
            phase,
            &target.folder_path,
            &stats,
            failed_folders.len(),
            failed_messages_count,
            false,
        ));

        if let Some(ref reason) = target.corrupted_reason {
            if continue_on_folder_error {
                stats.errors += 1;
                failed_folders.push(FailedFolderImport {
                    folder_name: target.folder_path.clone(),
                    reason: reason.clone(),
                });
                on_progress(&ImportProgress::from_stats(
                    phase,
                    &target.folder_path,
                    &stats,
                    failed_folders.len(),
                    failed_messages_count,
                    false,
                ));
                continue;
            }
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                reason.clone(),
            )));
        }

        let res = if target.is_maildir {
            import_single_maildir_streaming(
                store,
                eml_store,
                account_id,
                &target.folder_path,
                &target.path,
                dedup_scope,
                batch_size,
                max_msg_bytes,
                cancel,
                &mut stats,
                failed_folders.len(),
                &mut failed_messages,
                &mut failed_messages_count,
                on_progress,
            )
        } else {
            import_single_mbox_streaming(
                store,
                eml_store,
                account_id,
                &target.folder_path,
                &target.path,
                dedup_scope,
                batch_size,
                max_msg_bytes,
                cancel,
                &mut stats,
                failed_folders.len(),
                &mut failed_messages,
                &mut failed_messages_count,
                on_progress,
            )
        };

        match res {
            Ok(FolderStreamOutcome::Completed) => {}
            Ok(FolderStreamOutcome::Cancelled) => {
                cancelled = true;
                break;
            }
            Err(FolderStreamError::SourceIo(io_err)) if continue_on_folder_error => {
                stats.errors += 1;
                failed_folders.push(FailedFolderImport {
                    folder_name: target.folder_path.clone(),
                    reason: sanitize_source_io_reason(&io_err),
                });
                on_progress(&ImportProgress::from_stats(
                    phase,
                    &target.folder_path,
                    &stats,
                    failed_folders.len(),
                    failed_messages_count,
                    false,
                ));
            }
            Err(FolderStreamError::SourceIo(io_err)) => return Err(StorageError::Io(io_err)),
            Err(FolderStreamError::Fatal(err)) if continue_on_folder_error => {
                fatal_error = Some(classify_fatal_storage_error(&err));
                break;
            }
            Err(FolderStreamError::Fatal(err)) => return Err(err),
        }
    }

    if fatal_error.is_some() {
        let _ = store.refresh_folder_unread_counts();
    } else {
        store.refresh_folder_unread_counts()?;
    }
    on_progress(&ImportProgress::from_stats(
        "mbox",
        &last_folder,
        &stats,
        failed_folders.len(),
        failed_messages_count,
        true,
    ));
    Ok(ControlledImportOutcome {
        stats,
        failed_folders,
        failed_messages,
        failed_messages_count,
        fatal_error,
        cancelled,
    })
}

fn collect_thunderbird_mbox_files(
    dir: &Path,
    prefix: &str,
    depth: usize,
    out: &mut Vec<(PathBuf, String)>,
    skipped_entries: &mut usize,
) -> Result<(), StorageError> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            *skipped_entries += 1;
            continue;
        };
        if is_symlink_or_reparse(&meta) {
            *skipped_entries += 1;
            continue;
        }
        if meta.is_dir() {
            if let Some(base) = name.strip_suffix(".sbd") {
                if depth >= MAX_IMPORT_DIR_DEPTH {
                    *skipped_entries += 1;
                    continue;
                }
                let next_prefix = if prefix.is_empty() {
                    base.to_string()
                } else {
                    format!("{prefix}/{base}")
                };
                collect_thunderbird_mbox_files(&path, &next_prefix, depth + 1, out, skipped_entries)?;
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && SKIP_MBOX_EXTENSIONS
                .iter()
                .any(|skip| ext.eq_ignore_ascii_case(skip))
        {
            continue;
        }
        // Quick magic check: empty mbox files are skipped; non-empty mbox starts with "From "
        if meta.len() == 0 {
            continue;
        }
        let mut head = [0u8; 5];
        if let Ok(mut f) = File::open(&path) {
            use std::io::Read;
            if f.read_exact(&mut head).is_ok() && is_mbox_file_start_line(&head) {
                let folder_path = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                out.push((path, folder_path));
            }
        }
    }
    Ok(())
}

/// Unescape mboxrd `>+From ` lines (`>From ` -> `From `, `>>From ` -> `>From `).
fn unescape_mboxrd_from_line(line: &[u8]) -> &[u8] {
    let mut gt_count = 0usize;
    while gt_count < line.len() && line[gt_count] == b'>' {
        gt_count += 1;
    }
    if gt_count > 0 && line[gt_count..].starts_with(b"From ") {
        &line[1..]
    } else {
        line
    }
}

struct BatchTxGuard<'a> {
    store: &'a StorageStore,
    eml_store: Option<&'a EmlStore>,
    in_tx: bool,
    pending: usize,
    pending_imported: usize,
    uncommitted_emls: Vec<String>,
}

impl<'a> BatchTxGuard<'a> {
    fn new(store: &'a StorageStore, eml_store: Option<&'a EmlStore>) -> Self {
        Self {
            store,
            eml_store,
            in_tx: false,
            pending: 0,
            pending_imported: 0,
            uncommitted_emls: Vec::new(),
        }
    }

    fn ensure_tx(&mut self) -> Result<(), StorageError> {
        if !self.in_tx {
            self.store.begin_tx()?;
            self.in_tx = true;
        }
        Ok(())
    }

    fn track_eml(&mut self, rel_path: String) {
        self.uncommitted_emls.push(rel_path);
    }

    fn commit_into(&mut self, stats: &mut ImportStats) -> Result<(), StorageError> {
        if self.in_tx {
            self.store.commit_tx()?;
            self.in_tx = false;
            stats.imported += self.pending_imported;
            self.pending = 0;
            self.pending_imported = 0;
            self.uncommitted_emls.clear();
        }
        Ok(())
    }
}

impl Drop for BatchTxGuard<'_> {
    fn drop(&mut self) {
        if self.in_tx {
            let _ = self.store.rollback_tx();
            self.in_tx = false;
            self.pending = 0;
            self.pending_imported = 0;
        }
        if let Some(es) = self.eml_store {
            for rel in self.uncommitted_emls.drain(..) {
                let _ = es.delete_eml(&rel);
            }
        }
    }
}

/// Bounded lookahead caps when disambiguating un-dated mid-file `From ` lines.
const MAX_LOOKAHEAD_LINES: usize = 32;
const MAX_LOOKAHEAD_BYTES: usize = 16 * 1024;

/// Shared first-line rule between discovery (`mozilla.rs`) and streaming import (`mbox.rs`):
/// at the start of an mbox file, any line beginning with `From ` is accepted.
pub(crate) fn is_mbox_file_start_line(line: &[u8]) -> bool {
    line.starts_with(b"From ")
}

fn strip_line_ending(line: &[u8]) -> &[u8] {
    let s = line.strip_suffix(b"\n").unwrap_or(line);
    s.strip_suffix(b"\r").unwrap_or(s)
}

/// Check whether a line resembles an RFC 5322 header field (`field-name: ...`):
/// field name must be non-empty printable US-ASCII (`33..=126`) with no colons, followed by `:`.
fn is_header_like_line(line: &[u8]) -> bool {
    let trimmed = strip_line_ending(line);
    let Some(colon_pos) = trimmed.iter().position(|&b| b == b':') else {
        return false;
    };
    if colon_pos == 0 {
        return false;
    }
    trimmed[..colon_pos]
        .iter()
        .all(|&b| (33..=126).contains(&b))
}

/// Check whether a line is an RFC 5322 folded header continuation (leading SP/HTAB, non-empty).
fn is_folded_header_continuation(line: &[u8]) -> bool {
    let trimmed = strip_line_ending(line);
    !trimmed.is_empty() && matches!(trimmed[0], b' ' | b'\t')
}

struct QueuedChunk {
    bytes: Vec<u8>,
    /// `true` when this chunk stopped at the lookahead byte cap without seeing `\n`, so normal
    /// reading must continue fetching the remainder of the same physical line from `inner`.
    incomplete: bool,
}

struct MboxLineReader<R: BufRead> {
    inner: R,
    queue: VecDeque<QueuedChunk>,
    eof: bool,
}

impl<R: BufRead> MboxLineReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            queue: VecDeque::new(),
            eof: false,
        }
    }

    fn read_line_bounded(&mut self, out: &mut Vec<u8>, line_cap: u64) -> std::io::Result<usize> {
        out.clear();
        if let Some(front) = self.queue.pop_front() {
            out.extend_from_slice(&front.bytes);
            if !front.incomplete || out.len() as u64 >= line_cap || self.eof {
                return Ok(out.len());
            }
            let remaining = line_cap - out.len() as u64;
            let extra = self.inner.by_ref().take(remaining).read_until(b'\n', out)?;
            if extra == 0 {
                self.eof = true;
            }
            return Ok(out.len());
        }
        if self.eof {
            return Ok(0);
        }
        let n = self.inner.by_ref().take(line_cap).read_until(b'\n', out)?;
        if n == 0 {
            self.eof = true;
        }
        Ok(n)
    }

    /// Bounded lookahead from the current stream position: returns `true` iff at least two
    /// header-like lines immediately follow (allowing RFC 5322 folded continuation lines),
    /// within `MAX_LOOKAHEAD_LINES` and `MAX_LOOKAHEAD_BYTES`. All peeked bytes remain queued
    /// verbatim so zero bytes are lost when returning `false`.
    fn peek_has_two_header_lines(&mut self) -> std::io::Result<bool> {
        let mut headers_found = 0usize;
        let mut in_header = false;
        let mut lines_scanned = 0usize;
        let mut bytes_scanned = 0usize;
        let mut idx = 0usize;

        while headers_found < 2 {
            if lines_scanned >= MAX_LOOKAHEAD_LINES || bytes_scanned >= MAX_LOOKAHEAD_BYTES {
                return Ok(false);
            }

            if idx >= self.queue.len() {
                if self.eof {
                    return Ok(false);
                }
                let remaining = MAX_LOOKAHEAD_BYTES - bytes_scanned;
                if remaining == 0 {
                    return Ok(false);
                }
                let mut buf = Vec::new();
                let n = self
                    .inner
                    .by_ref()
                    .take(remaining as u64)
                    .read_until(b'\n', &mut buf)?;
                if n == 0 {
                    self.eof = true;
                    return Ok(false);
                }
                let hit_nl = buf.ends_with(b"\n");
                let incomplete = !hit_nl && buf.len() == remaining;
                self.queue.push_back(QueuedChunk {
                    bytes: buf,
                    incomplete,
                });
            }

            let chunk = &self.queue[idx];
            idx += 1;
            lines_scanned += 1;
            bytes_scanned = bytes_scanned.saturating_add(chunk.bytes.len());

            if chunk.incomplete {
                return Ok(false);
            }

            let trimmed = strip_line_ending(&chunk.bytes);
            if trimmed.is_empty() {
                return Ok(false);
            }
            if is_header_like_line(trimmed) {
                headers_found += 1;
                in_header = true;
            } else if in_header && is_folded_header_continuation(trimmed) {
                // Folded continuation line of the current header; keep scanning.
            } else {
                return Ok(false);
            }
        }

        Ok(true)
    }
}

pub(crate) fn is_mbox_separator(line: &[u8]) -> bool {
    // Standard mbox envelope line: "From <sender> <dow> <mon> <day> <HH:MM:SS> [tz] <YYYY>"
    // Also accepts empty envelope sender: "From  <dow> <mon> <day> <HH:MM:SS> [tz] <YYYY>"
    let trimmed = line.strip_suffix(b"\n").unwrap_or(line);
    let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
    let Some(rest) = trimmed.strip_prefix(b"From ") else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return false;
    };
    let tokens: Vec<&str> = text.split_ascii_whitespace().collect();
    let date_start = if rest.starts_with(b" ") { 0 } else { 1 };
    if tokens.len() < date_start + 5 {
        return false;
    }
    if date_start == 1 && tokens[0].is_empty() {
        return false;
    }
    let dow_ok = matches!(
        tokens[date_start].to_ascii_lowercase().as_str(),
        "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
    );
    let mon_ok = matches!(
        tokens[date_start + 1].to_ascii_lowercase().as_str(),
        "jan" | "feb" | "mar" | "apr" | "may" | "jun" | "jul" | "aug" | "sep" | "oct" | "nov" | "dec"
    );
    let day_tok = tokens[date_start + 2];
    let day_ok = day_tok.len() <= 2
        && day_tok.bytes().all(|b| b.is_ascii_digit())
        && day_tok.parse::<u8>().is_ok_and(|d| (1..=31).contains(&d));
    let hms_tok = tokens[date_start + 3];
    let hms = hms_tok.as_bytes();
    let hms_ok = hms.len() == 8
        && hms[2] == b':'
        && hms[5] == b':'
        && hms_tok[0..2].parse::<u8>().is_ok_and(|h| h <= 23)
        && hms_tok[3..5].parse::<u8>().is_ok_and(|m| m <= 59)
        && hms_tok[6..8].parse::<u8>().is_ok_and(|s| s <= 60);
    if !(dow_ok && mon_ok && day_ok && hms_ok) {
        return false;
    }
    let is_year = |tok: &str| {
        tok.len() == 4
            && tok.bytes().all(|b| b.is_ascii_digit())
            && tok.parse::<u16>().is_ok_and(|y| (1970..=2100).contains(&y))
    };
    is_year(tokens[date_start + 4]) || tokens.get(date_start + 5).is_some_and(|t| is_year(t))
}

#[allow(clippy::too_many_arguments)]
fn flush_imported_message(
    store: &StorageStore,
    eml_store: &EmlStore,
    account_id: &str,
    folder_id: &str,
    folder_path: &str,
    dedup_scope: DedupScope,
    batch_size: usize,
    raw_eml: &[u8],
    tx_guard: &mut BatchTxGuard<'_>,
    stats: &mut ImportStats,
) -> Result<(), StorageError> {
    if raw_eml.is_empty() {
        return Ok(());
    }
    // Check Thunderbird X-Mozilla-Status before writing .eml or touching DB
    let moz = parse_x_mozilla_status(raw_eml);
    if let Some(st) = moz
        && st.is_expunged
    {
        stats.skipped_expunged += 1;
        return Ok(());
    }
    let is_read = moz.map(|m| m.is_read).unwrap_or(true);
    let is_starred = moz.map(|m| m.is_starred).unwrap_or(false);

    let msg_id = format!("msg_{}", Uuid::new_v4().simple());
    // Parse metadata first to obtain date_ts & dedup keys before committing to disk
    let mut detail = parse_eml_bytes(
        raw_eml,
        ParseEmlParams {
            id: msg_id.clone(),
            account_id,
            folder_id,
            imap_uid: None,
            eml_rel_path: String::new(),
            content_sha256: String::new(),
            is_read,
            is_starred,
        },
    );

    let needs_sha = detail
        .header
        .rfc_message_id
        .as_deref()
        .map(str::trim)
        .is_none_or(str::is_empty);
    let pre_sha = if needs_sha {
        hex_sha256(raw_eml)
    } else {
        String::new()
    };
    let is_dup = match dedup_scope {
        DedupScope::Account => store.is_duplicate_message(
            account_id,
            folder_id,
            detail.header.rfc_message_id.as_deref(),
            &pre_sha,
        )?,
        DedupScope::Folder => store.is_duplicate_message_in_folder(
            folder_id,
            detail.header.rfc_message_id.as_deref(),
            &detail.header.from_addr,
            &detail.header.subject,
            detail.header.date_ts,
            &pre_sha,
        )?,
    };
    if is_dup {
        stats.skipped_duplicates += 1;
        return Ok(());
    }

    let (eml_rel_path, content_sha256) = eml_store.write_eml(
        account_id,
        folder_path,
        detail.header.date_ts,
        &msg_id,
        raw_eml,
    )?;
    tx_guard.track_eml(eml_rel_path.clone());
    detail.header.eml_rel_path = eml_rel_path;
    detail.header.content_sha256 = content_sha256;

    tx_guard.ensure_tx()?;
    let is_auto = rustyfox_core::eml::is_auto_reply_or_bounce_headers(raw_eml);
    store.insert_message_with_auto_reply(&detail, is_auto)?;
    let _ = store.index_calendar_event_from_raw_eml(
        &detail.header.id,
        &detail.header.account_id,
        &detail.header.from_addr,
        raw_eml,
    );
    tx_guard.pending_imported += 1;
    tx_guard.pending += 1;
    if tx_guard.pending >= batch_size {
        tx_guard.commit_into(stats)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_single_mbox_streaming(
    store: &StorageStore,
    eml_store: &EmlStore,
    account_id: &str,
    folder_path: &str,
    mbox_path: &Path,
    dedup_scope: DedupScope,
    batch_size: usize,
    max_message_bytes: usize,
    cancel: Option<&AtomicBool>,
    stats: &mut ImportStats,
    failed_folders_so_far: usize,
    failed_messages: &mut Vec<FailedMessageItem>,
    failed_messages_count: &mut usize,
    on_progress: &mut dyn FnMut(&ImportProgress),
) -> Result<FolderStreamOutcome, FolderStreamError> {
    let meta = std::fs::symlink_metadata(mbox_path).map_err(FolderStreamError::SourceIo)?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err(FolderStreamError::SourceIo(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing symlink or non-regular mbox file",
        )));
    }
    let file = File::open(mbox_path).map_err(FolderStreamError::SourceIo)?;
    let reader = BufReader::with_capacity(64 * 1024, file);
    import_mbox_reader_streaming(
        store,
        eml_store,
        account_id,
        folder_path,
        reader,
        dedup_scope,
        batch_size,
        max_message_bytes,
        cancel,
        stats,
        failed_folders_so_far,
        failed_messages,
        failed_messages_count,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn import_mbox_reader_streaming<R: BufRead>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account_id: &str,
    folder_path: &str,
    reader: R,
    dedup_scope: DedupScope,
    batch_size: usize,
    max_message_bytes: usize,
    cancel: Option<&AtomicBool>,
    stats: &mut ImportStats,
    failed_folders_so_far: usize,
    failed_messages: &mut Vec<FailedMessageItem>,
    failed_messages_count: &mut usize,
    on_progress: &mut dyn FnMut(&ImportProgress),
) -> Result<FolderStreamOutcome, FolderStreamError> {
    let role = infer_folder_role(folder_path, &[]);
    let folder = store
        .get_or_create_folder(account_id, folder_path, role)
        .map_err(FolderStreamError::Fatal)?;

    let mut line_reader = MboxLineReader::new(reader);
    let mut line_buf: Vec<u8> = Vec::with_capacity(4096);
    let mut msg_buf: Vec<u8> = Vec::with_capacity(32 * 1024);
    let mut seen_first_line = false;
    let mut in_message = false;
    let mut skipping_oversized = false;
    let mut discarding_overlong_line = false;
    let mut tx_guard = BatchTxGuard::new(store, Some(eml_store));
    let mut processed = 0usize;

    let line_cap = max_message_bytes.saturating_add(1) as u64;
    loop {
        if is_cancelled(cancel) {
            tx_guard
                .commit_into(stats)
                .map_err(FolderStreamError::Fatal)?;
            return Ok(FolderStreamOutcome::Cancelled);
        }
        line_buf.clear();
        if line_buf.capacity() > 1024 * 1024 {
            line_buf.shrink_to(64 * 1024);
        }
        let n = match line_reader.read_line_bounded(&mut line_buf, line_cap) {
            Ok(n) => n,
            Err(io_err) => {
                // Commit all previously completed messages before surfacing the source I/O error
                // so `stats.imported`, SQLite rows, and `.eml` files stay strictly consistent.
                tx_guard
                    .commit_into(stats)
                    .map_err(FolderStreamError::Fatal)?;
                return Err(FolderStreamError::SourceIo(io_err));
            }
        };
        if n == 0 {
            break;
        }
        let hit_newline = line_buf.ends_with(b"\n");
        if discarding_overlong_line {
            if hit_newline {
                discarding_overlong_line = false;
            }
            continue;
        }
        if !hit_newline && line_buf.len() > max_message_bytes {
            discarding_overlong_line = true;
            seen_first_line = true;
            if in_message && !skipping_oversized {
                skipping_oversized = true;
                msg_buf.clear();
                msg_buf.shrink_to(32 * 1024);
                stats.errors += 1;
                record_failed_message(
                    failed_messages,
                    failed_messages_count,
                    folder_path,
                    "line_too_long",
                );
            }
            continue;
        }

        let is_sep = if !seen_first_line {
            seen_first_line = true;
            is_mbox_file_start_line(&line_buf)
        } else if is_mbox_separator(&line_buf) {
            true
        } else if line_buf.starts_with(b"From ") {
            match line_reader.peek_has_two_header_lines() {
                Ok(is_real_from) => is_real_from,
                Err(io_err) => {
                    tx_guard
                        .commit_into(stats)
                        .map_err(FolderStreamError::Fatal)?;
                    return Err(FolderStreamError::SourceIo(io_err));
                }
            }
        } else {
            false
        };

        if is_sep {
            if skipping_oversized {
                skipping_oversized = false;
                msg_buf.clear();
            } else if in_message {
                // Trim optional trailing blank line that mbox places before next "From " separator
                trim_trailing_mbox_separator_newline(&mut msg_buf);
                flush_imported_message(
                    store,
                    eml_store,
                    account_id,
                    &folder.id,
                    folder_path,
                    dedup_scope,
                    batch_size,
                    &msg_buf,
                    &mut tx_guard,
                    stats,
                )
                .map_err(FolderStreamError::Fatal)?;
                processed += 1;
                if processed.is_multiple_of(50) || tx_guard.pending == 0 {
                    let mut progress_stats = stats.clone();
                    progress_stats.imported += tx_guard.pending_imported;
                    on_progress(&ImportProgress::from_stats(
                        "mbox",
                        folder_path,
                        &progress_stats,
                        failed_folders_so_far,
                        *failed_messages_count,
                        false,
                    ));
                }
                msg_buf.clear();
                if msg_buf.capacity() > 1024 * 1024 {
                    msg_buf.shrink_to(64 * 1024);
                }
            }
            in_message = true;
            continue;
        }
        if in_message && !skipping_oversized {
            let unescaped = unescape_mboxrd_from_line(&line_buf);
            if msg_buf.len().saturating_add(unescaped.len()) > max_message_bytes {
                skipping_oversized = true;
                msg_buf.clear();
                msg_buf.shrink_to(32 * 1024);
                stats.errors += 1;
                record_failed_message(
                    failed_messages,
                    failed_messages_count,
                    folder_path,
                    "message_too_large",
                );
            } else {
                msg_buf.extend_from_slice(unescaped);
            }
        }
    }

    if !is_cancelled(cancel) && in_message && !skipping_oversized && !msg_buf.is_empty() {
        trim_trailing_mbox_separator_newline(&mut msg_buf);
        flush_imported_message(
            store,
            eml_store,
            account_id,
            &folder.id,
            folder_path,
            dedup_scope,
            batch_size,
            &msg_buf,
            &mut tx_guard,
            stats,
        )
        .map_err(FolderStreamError::Fatal)?;
    }

    tx_guard
        .commit_into(stats)
        .map_err(FolderStreamError::Fatal)?;
    if is_cancelled(cancel) {
        Ok(FolderStreamOutcome::Cancelled)
    } else {
        Ok(FolderStreamOutcome::Completed)
    }
}

#[allow(clippy::too_many_arguments)]
fn import_single_maildir_streaming(
    store: &StorageStore,
    eml_store: &EmlStore,
    account_id: &str,
    folder_path: &str,
    maildir_path: &Path,
    dedup_scope: DedupScope,
    batch_size: usize,
    max_message_bytes: usize,
    cancel: Option<&AtomicBool>,
    stats: &mut ImportStats,
    failed_folders_so_far: usize,
    failed_messages: &mut Vec<FailedMessageItem>,
    failed_messages_count: &mut usize,
    on_progress: &mut dyn FnMut(&ImportProgress),
) -> Result<FolderStreamOutcome, FolderStreamError> {
    let dir_meta = std::fs::symlink_metadata(maildir_path).map_err(FolderStreamError::SourceIo)?;
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return Err(FolderStreamError::SourceIo(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing symlink or non-directory maildir folder",
        )));
    }

    let mut msg_files: Vec<PathBuf> = Vec::new();
    for sub in ["cur", "new"] {
        let sub_dir = maildir_path.join(sub);
        let Ok(sub_meta) = std::fs::symlink_metadata(&sub_dir) else {
            continue;
        };
        if is_symlink_or_reparse(&sub_meta) || !sub_meta.is_dir() {
            continue;
        }
        let entries = std::fs::read_dir(&sub_dir).map_err(FolderStreamError::SourceIo)?;
        for entry_res in entries {
            let entry = entry_res.map_err(FolderStreamError::SourceIo)?;
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                stats.errors += 1;
                record_failed_message(
                    failed_messages,
                    failed_messages_count,
                    folder_path,
                    "unreadable_message_file",
                );
                continue;
            };
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                continue;
            }
            msg_files.push(path);
        }
    }
    msg_files.sort();

    let role = infer_folder_role(folder_path, &[]);
    let folder = store
        .get_or_create_folder(account_id, folder_path, role)
        .map_err(FolderStreamError::Fatal)?;

    let mut tx_guard = BatchTxGuard::new(store, Some(eml_store));
    let mut processed = 0usize;
    let max_u64 = max_message_bytes as u64;

    for msg_path in msg_files {
        if is_cancelled(cancel) {
            tx_guard
                .commit_into(stats)
                .map_err(FolderStreamError::Fatal)?;
            return Ok(FolderStreamOutcome::Cancelled);
        }
        let Ok(meta) = std::fs::symlink_metadata(&msg_path) else {
            stats.errors += 1;
            record_failed_message(
                failed_messages,
                failed_messages_count,
                folder_path,
                "unreadable_message_file",
            );
            continue;
        };
        if is_symlink_or_reparse(&meta) || !meta.is_file() || meta.len() == 0 {
            continue;
        }
        if meta.len() > max_u64 {
            stats.errors += 1;
            record_failed_message(
                failed_messages,
                failed_messages_count,
                folder_path,
                "message_too_large",
            );
            continue;
        }
        let raw_eml = match std::fs::read(&msg_path) {
            Ok(bytes) => bytes,
            Err(_) => {
                stats.errors += 1;
                record_failed_message(
                    failed_messages,
                    failed_messages_count,
                    folder_path,
                    "unreadable_message_file",
                );
                continue;
            }
        };
        flush_imported_message(
            store,
            eml_store,
            account_id,
            &folder.id,
            folder_path,
            dedup_scope,
            batch_size,
            &raw_eml,
            &mut tx_guard,
            stats,
        )
        .map_err(FolderStreamError::Fatal)?;
        processed += 1;
        if processed.is_multiple_of(50) || tx_guard.pending == 0 {
            let mut progress_stats = stats.clone();
            progress_stats.imported += tx_guard.pending_imported;
            on_progress(&ImportProgress::from_stats(
                "maildir",
                folder_path,
                &progress_stats,
                failed_folders_so_far,
                *failed_messages_count,
                false,
            ));
        }
    }

    tx_guard
        .commit_into(stats)
        .map_err(FolderStreamError::Fatal)?;
    if is_cancelled(cancel) {
        Ok(FolderStreamOutcome::Cancelled)
    } else {
        Ok(FolderStreamOutcome::Completed)
    }
}

fn trim_trailing_mbox_separator_newline(buf: &mut Vec<u8>) {
    if buf.ends_with(b"\r\n\r\n") {
        buf.truncate(buf.len() - 2);
    } else if buf.ends_with(b"\n\n") {
        buf.truncate(buf.len() - 1);
    }
}

/// Import standard `.eml` files from a folder tree into the SSOT `Mail/` store + SQLite index.
pub fn import_eml_dir(
    store: &StorageStore,
    eml_store: &EmlStore,
    source_dir: &Path,
    opts: &ImportOptions,
) -> Result<ImportStats, StorageError> {
    import_eml_dir_with_progress(store, eml_store, source_dir, opts, |_| {})
}

/// Import standard `.eml` files while reporting incremental [`ImportProgress`] snapshots.
pub fn import_eml_dir_with_progress<F: FnMut(&ImportProgress)>(
    store: &StorageStore,
    eml_store: &EmlStore,
    source_dir: &Path,
    opts: &ImportOptions,
    mut on_progress: F,
) -> Result<ImportStats, StorageError> {
    let account_id = ensure_target_account(store, opts)?;
    let mut stats = ImportStats {
        account_id: account_id.clone(),
        ..ImportStats::default()
    };
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut skipped_entries = 0usize;
    collect_eml_files(source_dir, source_dir, 0, &mut files, &mut skipped_entries)?;
    stats.errors = skipped_entries;

    let batch_size = opts.batch_size.clamp(1, 5_000);
    let mut tx_guard = BatchTxGuard::new(store, Some(eml_store));
    let mut seen_folders = std::collections::HashSet::new();
    let mut last_folder = String::new();

    for (idx, (eml_path, folder_path)) in files.into_iter().enumerate() {
        let meta = std::fs::symlink_metadata(&eml_path)?;
        if meta.file_type().is_symlink() || meta.len() > MAX_EML_FILE_BYTES {
            stats.errors += 1;
            continue;
        }
        let raw_eml = std::fs::read(&eml_path)?;
        let role = infer_folder_role(&folder_path, &[]);
        let folder = store.get_or_create_folder(&account_id, &folder_path, role)?;
        last_folder = folder_path.clone();
        if seen_folders.insert(folder.id.clone()) {
            stats.folders_touched += 1;
            on_progress(&ImportProgress::from_stats("eml", &folder_path, &stats, 0, stats.errors, false));
        }

        let moz = parse_x_mozilla_status(&raw_eml);
        let is_read = moz.map(|m| m.is_read).unwrap_or(true);
        let is_starred = moz.map(|m| m.is_starred).unwrap_or(false);
        let msg_id = format!("msg_{}", Uuid::new_v4().simple());
        let mut detail = parse_eml_bytes(
            &raw_eml,
            ParseEmlParams {
                id: msg_id.clone(),
                account_id: &account_id,
                folder_id: &folder.id,
                imap_uid: None,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read,
                is_starred,
            },
        );
        let needs_sha = detail
            .header
            .rfc_message_id
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty);
        let pre_sha = if needs_sha {
            hex_sha256(&raw_eml)
        } else {
            String::new()
        };
        if store.is_duplicate_message(
            &account_id,
            &folder.id,
            detail.header.rfc_message_id.as_deref(),
            &pre_sha,
        )? {
            stats.skipped_duplicates += 1;
            continue;
        }
        let (rel_path, sha) = eml_store.write_eml(
            &account_id,
            &folder_path,
            detail.header.date_ts,
            &msg_id,
            &raw_eml,
        )?;
        tx_guard.track_eml(rel_path.clone());
        detail.header.eml_rel_path = rel_path;
        detail.header.content_sha256 = sha;

        tx_guard.ensure_tx()?;
        let is_auto = rustyfox_core::eml::is_auto_reply_or_bounce_headers(&raw_eml);
        store.insert_message_with_auto_reply(&detail, is_auto)?;
        let _ = store.index_calendar_event_from_raw_eml(
            &detail.header.id,
            &detail.header.account_id,
            &detail.header.from_addr,
            &raw_eml,
        );
        tx_guard.pending_imported += 1;
        tx_guard.pending += 1;
        if tx_guard.pending >= batch_size {
            tx_guard.commit_into(&mut stats)?;
        }
        if (idx + 1).is_multiple_of(50) || tx_guard.pending == 0 {
            let mut progress_stats = stats.clone();
            progress_stats.imported += tx_guard.pending_imported;
            on_progress(&ImportProgress::from_stats("eml", &folder_path, &progress_stats, 0, stats.errors, false));
        }
    }
    tx_guard.commit_into(&mut stats)?;
    store.refresh_folder_unread_counts()?;
    on_progress(&ImportProgress::from_stats("eml", &last_folder, &stats, 0, stats.errors, true));
    Ok(stats)
}

fn collect_eml_files(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<(PathBuf, String)>,
    skipped_entries: &mut usize,
) -> Result<(), StorageError> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            *skipped_entries += 1;
            continue;
        };
        if is_symlink_or_reparse(&meta) {
            *skipped_entries += 1;
            continue;
        }
        if meta.is_dir() {
            if depth >= MAX_IMPORT_DIR_DEPTH {
                *skipped_entries += 1;
                continue;
            }
            collect_eml_files(root, &path, depth + 1, out, skipped_entries)?;
        } else if meta.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
        {
            let rel_parent = path
                .parent()
                .and_then(|p| p.strip_prefix(root).ok())
                .map(|p| {
                    p.components()
                        .map(|c| c.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            let folder_path = if rel_parent.is_empty() {
                "INBOX".to_string()
            } else {
                rel_parent
            };
            out.push((path, folder_path));
        }
    }
    Ok(())
}

fn rebuild_path_key(path: &str) -> String {
    #[cfg(windows)]
    {
        path.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        path.to_string()
    }
}

/// Rebuild the SQLite metadata + FTS5 trigram index from the SSOT `Mail/` `.eml` tree in place.
/// Preserves existing `accounts`, `folders` (`id`/`uid_validity`/`last_uid`/`sync_initialized`),
/// `headers_only`/`body_only` rows, flags, `imap_uid`, labels, and `mcp_audit_log`; commits in
/// batches of `batch_size` and only prunes missing `full` rows after a clean full scan.
pub fn rebuild_index(
    store: &StorageStore,
    eml_store: &EmlStore,
    batch_size: usize,
) -> Result<ImportStats, StorageError> {
    let mail_root = eml_store.mail_root();
    let mut all_emls: Vec<PathBuf> = Vec::new();
    let mut walk_skipped = 0usize;
    if mail_root.exists() {
        walk_all_emls(&mail_root, 0, &mut all_emls, &mut walk_skipped)?;
    }

    let existing_accounts = store.list_accounts()?;
    let mut acct_dir_to_id: std::collections::HashMap<String, String> =
        std::collections::HashMap::with_capacity(existing_accounts.len());
    let mut acct_imap_hosts: std::collections::HashMap<String, String> =
        std::collections::HashMap::with_capacity(existing_accounts.len());
    for acct in &existing_accounts {
        acct_dir_to_id.insert(
            rebuild_path_key(&crate::eml_store::safe_id_dir_segment(&acct.id)),
            acct.id.clone(),
        );
        if acct.kind == rustyfox_core::model::AccountKind::Imap && !acct.imap_host.trim().is_empty() {
            acct_imap_hosts.insert(acct.id.clone(), acct.imap_host.clone());
        }
    }

    let (prev_folders, prev_msgs, prev_labels) = store.snapshot_rebuild_state()?;
    let mut folder_hints: std::collections::HashMap<(String, String), rustyfox_core::model::Folder> =
        std::collections::HashMap::new();
    for f in prev_folders {
        let disp_seg = f
            .display_name
            .split(['/', '\\'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_path_segment)
            .collect::<Vec<_>>()
            .join("/");
        if !disp_seg.is_empty() {
            folder_hints
                .entry((f.account_id.clone(), rebuild_path_key(&disp_seg)))
                .or_insert_with(|| f.clone());
        }
        let imap_seg = f
            .imap_name
            .split(['/', '\\'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_path_segment)
            .collect::<Vec<_>>()
            .join("/");
        if !imap_seg.is_empty() {
            folder_hints
                .entry((f.account_id.clone(), rebuild_path_key(&imap_seg)))
                .or_insert(f);
        }
    }

    let mut msgs_by_path: std::collections::HashMap<String, crate::db::RebuildMessageRow> =
        std::collections::HashMap::new();
    let mut sha_row_counts: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut stale_full_candidates: Vec<(String, String)> = Vec::new();
    let mut seen_msg_ids = std::collections::HashSet::new();
    let mut reserved_msg_ids = std::collections::HashSet::new();
    for row in prev_msgs {
        reserved_msg_ids.insert(row.id.clone());
        if row.sync_state != "full" || row.eml_rel_path.is_empty() {
            // Keep partial rows untouched and reserve their IDs so disk files never collide.
            seen_msg_ids.insert(row.id.clone());
            continue;
        }
        if !row.content_sha256.is_empty() {
            *sha_row_counts
                .entry((row.account_id.clone(), row.content_sha256.clone()))
                .or_insert(0) += 1;
        }
        let path_key = rebuild_path_key(&row.eml_rel_path);
        stale_full_candidates.push((row.id.clone(), path_key.clone()));
        msgs_by_path.insert(path_key, row);
    }

    let mut labels_by_path: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for (rel_path, _sha, lbl) in &prev_labels {
        if !rel_path.is_empty() {
            labels_by_path
                .entry(rebuild_path_key(rel_path))
                .or_default()
                .push(lbl.clone());
        }
    }
    let mut labels_by_sha_unique: std::collections::HashMap<(String, String), Vec<String>> =
        std::collections::HashMap::new();
    for (rel_path, sha, lbl) in prev_labels {
        if sha.is_empty() {
            continue;
        }
        let Some(owner) = msgs_by_path.get(&rebuild_path_key(&rel_path)) else {
            continue;
        };
        let key = (owner.account_id.clone(), sha);
        if sha_row_counts.get(&key).copied().unwrap_or(0) == 1 {
            labels_by_sha_unique.entry(key).or_default().push(lbl);
        }
    }

    let chunk_size = batch_size.max(1);
    let mut stats = ImportStats {
        errors: walk_skipped,
        ..ImportStats::default()
    };
    let mut seen_folders = std::collections::HashSet::new();
    let mut seen_accounts = std::collections::HashSet::new();
    let mut seen_full_paths = std::collections::HashSet::new();
    let mut known_accounts: std::collections::HashSet<String> = existing_accounts
        .into_iter()
        .map(|a| a.id)
        .collect();

    for chunk in all_emls.chunks(chunk_size) {
        store.begin_tx()?;
        let batch_res = (|| -> Result<(), StorageError> {
            for full_path in chunk {
                let meta = match std::fs::symlink_metadata(full_path) {
                    Ok(m) => m,
                    Err(_) => {
                        stats.errors += 1;
                        continue;
                    }
                };
                if meta.file_type().is_symlink() || meta.len() > MAX_EML_FILE_BYTES {
                    stats.errors += 1;
                    continue;
                }
                let rel_under_mail = match full_path.strip_prefix(&mail_root) {
                    Ok(p) => p,
                    Err(_) => continue,
                };
                let parts: Vec<String> = rel_under_mail
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                // Expected layout: <account>/<folder...>/<YYYY-MM>/<ts>_<id>.eml
                if parts.len() < 3 {
                    continue;
                }
                let account_id = acct_dir_to_id
                    .get(&rebuild_path_key(&parts[0]))
                    .cloned()
                    .unwrap_or_else(|| parts[0].clone());
                if !known_accounts.contains(&account_id) {
                    let acct = Account::new_local_archive(&account_id, &account_id);
                    store.upsert_account(&acct)?;
                    known_accounts.insert(account_id.clone());
                }
                seen_accounts.insert(account_id.clone());

                // Strip trailing filename and optional YYYY-MM bucket segment to recover logical folder path
                let dir_parts = &parts[1..parts.len() - 1];
                let folder_slice =
                    if dir_parts.len() >= 2 && is_yyyy_mm(dir_parts[dir_parts.len() - 1].as_str()) {
                        &dir_parts[..dir_parts.len() - 1]
                    } else {
                        dir_parts
                    };
                let disk_folder_path = if folder_slice.is_empty() {
                    "INBOX".to_string()
                } else {
                    folder_slice.join("/")
                };

                let folder = if let Some(hint) =
                    folder_hints.get(&(account_id.clone(), rebuild_path_key(&disk_folder_path)))
                {
                    store.get_or_create_folder_with_display(
                        &account_id,
                        &hint.imap_name,
                        &hint.display_name,
                        hint.role,
                    )?
                } else {
                    let role = infer_folder_role(&disk_folder_path, &[]);
                    store.get_or_create_folder(&account_id, &disk_folder_path, role)?
                };
                if seen_folders.insert(folder.id.clone()) {
                    stats.folders_touched += 1;
                }

                let raw_eml = match std::fs::read(full_path) {
                    Ok(b) => b,
                    Err(_) => {
                        stats.errors += 1;
                        continue;
                    }
                };
                let content_sha256 = hex_sha256(&raw_eml);
                let eml_rel_path = format!("Mail/{}", parts.join("/"));
                let eml_path_key = rebuild_path_key(&eml_rel_path);
                let prev = msgs_by_path.get(&eml_path_key);
                let mut msg_id = match prev {
                    Some(p) => p.id.clone(),
                    None => {
                        let candidate = extract_id_from_eml_filename(&parts[parts.len() - 1])
                            .unwrap_or_else(|| format!("msg_{}", Uuid::new_v4().simple()));
                        if reserved_msg_ids.contains(&candidate) {
                            format!("msg_{}", Uuid::new_v4().simple())
                        } else {
                            candidate
                        }
                    }
                };
                if !seen_msg_ids.insert(msg_id.clone()) {
                    msg_id = format!("msg_{}", Uuid::new_v4().simple());
                    seen_msg_ids.insert(msg_id.clone());
                }

                let (is_read, is_starred, imap_uid) = match prev {
                    Some(p) => (p.is_read, p.is_starred, p.imap_uid),
                    None => {
                        let moz = parse_x_mozilla_status(&raw_eml);
                        (
                            moz.map(|m| m.is_read).unwrap_or(true),
                            moz.map(|m| m.is_starred).unwrap_or(false),
                            None,
                        )
                    }
                };

                let detail = rustyfox_core::eml::parse_eml_bytes_with_imap_host(
                    &raw_eml,
                    ParseEmlParams {
                        id: msg_id.clone(),
                        account_id: &account_id,
                        folder_id: &folder.id,
                        imap_uid,
                        eml_rel_path: eml_rel_path.clone(),
                        content_sha256: content_sha256.clone(),
                        is_read,
                        is_starred,
                    },
                    acct_imap_hosts.get(&account_id).map(String::as_str),
                );

                let is_auto = rustyfox_core::eml::is_auto_reply_or_bounce_headers(&raw_eml);
                store.insert_message_with_auto_reply(&detail, is_auto)?;
                let _ = store.index_calendar_event_from_raw_eml(
                    &detail.header.id,
                    &detail.header.account_id,
                    &detail.header.from_addr,
                    &raw_eml,
                );
                seen_full_paths.insert(eml_path_key.clone());

                if let Some(lbls) = labels_by_path.get(&eml_path_key) {
                    for lbl in lbls {
                        store.add_label_to_message(&msg_id, lbl)?;
                    }
                } else if prev.is_none()
                    && let Some(lbls) = labels_by_sha_unique.get(&(account_id.clone(), content_sha256))
                {
                    for lbl in lbls {
                        store.add_label_to_message(&msg_id, lbl)?;
                    }
                }
                stats.imported += 1;
            }
            Ok(())
        })();
        match batch_res {
            Ok(()) => store.commit_tx()?,
            Err(e) => {
                let _ = store.rollback_tx();
                return Err(e);
            }
        }
    }

    // Prune DB `full` rows whose `.eml` disappeared from disk only after an error-free full scan.
    if stats.errors == 0 {
        let stale_ids: Vec<String> = stale_full_candidates
            .into_iter()
            .filter(|(_, rel)| !seen_full_paths.contains(rel))
            .map(|(id, _)| id)
            .collect();
        if !stale_ids.is_empty() {
            store.begin_tx()?;
            let prune_res = (|| -> Result<(), StorageError> {
                for id in stale_ids {
                    let _ = store.delete_message_db_only(&id)?;
                }
                Ok(())
            })();
            match prune_res {
                Ok(()) => store.commit_tx()?,
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            }
        }
    }

    for acct_id in &seen_accounts {
        let _ = store.rethread_account(acct_id)?;
    }
    for acct in store.list_accounts()? {
        store.clear_account_folder_sync_snapshots(&acct.id)?;
    }

    store.refresh_folder_unread_counts()?;
    Ok(stats)
}

fn walk_all_emls(
    dir: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
    skipped_entries: &mut usize,
) -> Result<(), StorageError> {
    if depth >= MAX_REBUILD_EML_DEPTH {
        *skipped_entries += 1;
        return Ok(());
    }
    let read = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) if depth > 0 => {
            *skipped_entries += 1;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let mut entries = Vec::new();
    for item in read {
        match item {
            Ok(e) => entries.push(e),
            Err(_) => *skipped_entries += 1,
        }
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            *skipped_entries += 1;
            continue;
        };
        if is_symlink_or_reparse(&meta) {
            *skipped_entries += 1;
            continue;
        }
        if meta.is_dir() {
            walk_all_emls(&p, depth + 1, out, skipped_entries)?;
        } else if meta.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
        {
            out.push(p);
        }
    }
    Ok(())
}

fn is_yyyy_mm(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
}

fn extract_id_from_eml_filename(fname: &str) -> Option<String> {
    let stem = fname
        .len()
        .checked_sub(4)
        .filter(|&n| fname[n..].eq_ignore_ascii_case(".eml"))
        .map(|n| &fname[..n])?;
    let (_, id_part) = stem.split_once('_')?;
    if id_part.is_empty() {
        None
    } else {
        Some(id_part.to_string())
    }
}

/// Export all messages in a folder from SSOT `.eml` files to a standard `mboxrd` file
/// (escaping `From ` lines with `>` and preserving read/starred flags via `X-Mozilla-Status`).
pub fn export_mbox_folder(
    store: &StorageStore,
    eml_store: &EmlStore,
    folder_id: &str,
    dest_path: &Path,
) -> Result<usize, StorageError> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let out_file = File::create(dest_path)?;
    let mut writer = BufWriter::with_capacity(64 * 1024, out_file);
    let mut exported = 0usize;
    let mut offset = 0usize;
    let page_size = 500usize;

    loop {
        let page = store.list_folder_messages(folder_id, page_size, offset)?;
        if page.is_empty() {
            break;
        }
        offset += page.len();
        for msg in page {
            if msg.eml_rel_path.is_empty() {
                continue;
            }
            let raw_eml = eml_store.read_eml(&msg.eml_rel_path)?;
            let sender_clean: String = msg
                .from_addr
                .chars()
                .filter(|c| !c.is_whitespace() && !c.is_control())
                .collect();
            let sender = if sender_clean.is_empty() {
                "MAILER-DAEMON"
            } else {
                sender_clean.as_str()
            };
            let dt = DateTime::<Utc>::from_timestamp(msg.date_ts, 0)
                .unwrap_or_else(Utc::now)
                .format("%a %b %e %H:%M:%S %Y");
            writeln!(writer, "From {sender} {dt}")?;

            // Emit X-Mozilla-Status if original lacked it so read/starred state survives export
            if parse_x_mozilla_status(&raw_eml).is_none() {
                let mut bits = 0u32;
                if msg.is_read {
                    bits |= 0x0001;
                }
                if msg.is_starred {
                    bits |= 0x0004;
                }
                writeln!(writer, "X-Mozilla-Status: {bits:04x}")?;
            }

            // Stream line-by-line applying mboxrd `From ` escaping
            for line in raw_eml.split_inclusive(|b| *b == b'\n') {
                if needs_mboxrd_escape(line) {
                    writer.write_all(b">")?;
                }
                writer.write_all(line)?;
            }
            if !raw_eml.ends_with(b"\n") {
                writer.write_all(b"\n")?;
            }
            writer.write_all(b"\n")?;
            exported += 1;
        }
    }

    writer.flush()?;
    Ok(exported)
}

fn needs_mboxrd_escape(line: &[u8]) -> bool {
    let mut i = 0;
    while i < line.len() && line[i] == b'>' {
        i += 1;
    }
    line[i..].starts_with(b"From ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::model::{AccountKind, TlsMode};

    fn make_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustyfox_test_{name}_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn streams_thunderbird_mbox_sbd_tree_skips_expunged_and_rebuilds_index() {
        let root = make_temp_dir("mbox_rebuild");
        let tb_profile = root.join("thunderbird_mail");
        let sbd_dir = tb_profile.join("Inbox.sbd");
        std::fs::create_dir_all(&sbd_dir).expect("mkdir sbd");

        // Root Inbox mbox with 3 messages:
        // 1) Read + Starred (0005), Chinese UTF-8 + mboxrd escaped ">From " line in body
        // 2) Unread (0000), with PDF attachment
        // 3) Expunged/deleted ghost (0009 = 0x0008 | 0x0001) -> MUST BE SKIPPED!
        let inbox_mbox = concat!(
            "From zhang@qq.com Fri Dec 20 08:00:00 2026\n",
            "X-Mozilla-Status: 0005\n",
            "From: =?UTF-8?B?5byg5LiJ?= <zhang@qq.com>\n",
            "To: alice@163.com\n",
            "Message-ID: <m-tb-1@qq.com>\n",
            "Date: Fri, 20 Dec 2026 08:00:00 +0800\n",
            "Subject: =?UTF-8?B?MjAyNuW5tOWPkeelqOWuoeaguA==?=\n",
            "Content-Type: text/plain; charset=utf-8\n\n",
            "请查收增值税发票。\n",
            ">From 这一行需要 mboxrd 反转义保留原文。\n\n",
            "From bob@163.com Fri Dec 20 09:00:00 2026\n",
            "X-Mozilla-Status: 0000\n",
            "From: Bob <bob@163.com>\n",
            "To: alice@163.com\n",
            "Message-ID: <m-tb-2@163.com>\n",
            "Date: Fri, 20 Dec 2026 09:00:00 +0800\n",
            "Subject: 采购合同附件\n",
            "MIME-Version: 1.0\n",
            "Content-Type: multipart/mixed; boundary=\"B2\"\n\n",
            "--B2\n",
            "Content-Type: text/plain; charset=utf-8\n\n",
            "附带合同 PDF。\n",
            "--B2\n",
            "Content-Type: application/pdf; name=\"contract.pdf\"\n",
            "Content-Disposition: attachment; filename=\"contract.pdf\"\n",
            "Content-Transfer-Encoding: base64\n\n",
            "JVBERi0xLjQK\n",
            "--B2--\n\n",
            "From ghost@spam.com Fri Dec 20 10:00:00 2026\n",
            "X-Mozilla-Status: 0009\n",
            "From: ghost@spam.com\n",
            "To: alice@163.com\n",
            "Message-ID: <m-tb-deleted@spam.com>\n",
            "Date: Fri, 20 Dec 2026 10:00:00 +0800\n",
            "Subject: 幽灵已删邮件不应导入\n\n",
            "deleted ghost\n\n"
        );
        std::fs::write(tb_profile.join("Inbox"), inbox_mbox).expect("write Inbox");
        // Sidecar .msf file must be ignored
        std::fs::write(tb_profile.join("Inbox.msf"), "// mork index").expect("write msf");

        // Nested .sbd folder: Inbox.sbd/Projects
        let sub_mbox = concat!(
            "From pm@qq.com Fri Dec 20 11:00:00 2026\n",
            "X-Mozilla-Status: 0001\n",
            "From: PM <pm@qq.com>\n",
            "To: alice@163.com\n",
            "Message-ID: <m-tb-sub-1@qq.com>\n",
            "Date: Fri, 20 Dec 2026 11:00:00 +0800\n",
            "Subject: 嵌套目录项目周报\n\n",
            "本周完成 ARM64 适配。\n\n"
        );
        std::fs::write(sbd_dir.join("Projects"), sub_mbox).expect("write Projects");

        let data_root = root.join("rustyfox_data");
        let db_path = data_root.join("rustyfox.db");
        let eml_store = EmlStore::new(&data_root).expect("eml store");
        let store = StorageStore::open_file(&db_path).expect("open db");

        let opts = ImportOptions {
            merge_account_id: None,
            archive_name: "TB历史归档".into(),
            batch_size: 2, // force multi-batch commit
            ..ImportOptions::default()
        };
        let stats = import_mbox_path(&store, &eml_store, &tb_profile, &opts).expect("import mbox");
        assert_eq!(stats.folders_touched, 2);
        assert_eq!(stats.imported, 3);
        assert_eq!(stats.skipped_expunged, 1);
        assert_eq!(stats.skipped_duplicates, 0);

        // Verify .sbd folder hierarchy preserved
        let folders = store.list_folders(&stats.account_id).expect("folders");
        let names: Vec<_> = folders.iter().map(|f| f.display_name.as_str()).collect();
        assert!(names.contains(&"Inbox"));
        assert!(names.contains(&"Inbox/Projects"));

        // Verify X-Mozilla-Status flags + mboxrd >From unescaping + attachment on-demand read
        let hits = store.search_messages("发票", 10).expect("search 2-char cjk");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].is_read);
        assert!(hits[0].is_starred);
        assert!(hits[0].eml_rel_path.ends_with(".eml"));
        assert!(!hits[0].eml_rel_path.contains(':'));
        let detail = store.get_message_detail(&hits[0].id).expect("detail").expect("some");
        assert!(detail.text_body.contains("From 这一行需要 mboxrd 反转义"));

        let att_hits = store.search_messages("合同", 10).expect("search att");
        assert_eq!(att_hits.len(), 1);
        assert!(!att_hits[0].is_read);
        let (fname, bytes) = eml_store
            .extract_attachment(&att_hits[0].eml_rel_path, 0)
            .expect("extract")
            .expect("some att");
        assert_eq!(fname, "contract.pdf");
        assert_eq!(bytes, b"%PDF-1.4\n");

        // Verify ghost deleted message was skipped
        assert!(store.search_messages("幽灵已删", 10).expect("ghost").is_empty());

        // Test export-mbox lossless round-trip on Inbox folder
        let inbox_folder = folders.iter().find(|f| f.display_name == "Inbox").expect("inbox");
        let exported_mbox = root.join("exported.mbox");
        let exported_count =
            export_mbox_folder(&store, &eml_store, &inbox_folder.id, &exported_mbox).expect("export");
        assert_eq!(exported_count, 2);
        let exported_text = std::fs::read_to_string(&exported_mbox).expect("read export");
        assert!(exported_text.contains(">From 这一行需要 mboxrd 反转义"));

        // Test --merge-account deduplication into an existing online IMAP account
        store
            .upsert_account(&Account {
                id: "imap_163".into(),
                kind: AccountKind::Imap,
                email: "alice@163.com".into(),
                display_name: "Alice 163".into(),
                imap_host: "imap.163.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.163.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "alice@163.com".into(),
                send_imap_id: true,
                auto_append_sent: true,
            })
            .expect("upsert imap");
        let merge_opts = ImportOptions {
            merge_account_id: Some("imap_163".into()),
            archive_name: String::new(),
            batch_size: 500,
            ..ImportOptions::default()
        };
        let m1 = import_mbox_path(&store, &eml_store, &exported_mbox, &merge_opts).expect("merge 1");
        assert_eq!(m1.imported, 2);
        let m2 = import_mbox_path(&store, &eml_store, &exported_mbox, &merge_opts).expect("merge 2");
        assert_eq!(m2.imported, 0);
        assert_eq!(m2.skipped_duplicates, 2);

        // Test rebuild-index from scratch after wiping rustyfox.db!
        drop(store);
        std::fs::remove_file(&db_path).expect("delete db");
        let fresh_store = StorageStore::open_file(&db_path).expect("reopen empty db");
        let rebuilt = rebuild_index(&fresh_store, &eml_store, 500).expect("rebuild");
        assert_eq!(rebuilt.imported, 5); // 3 in TB archive + 2 merged into imap_163
        assert_eq!(fresh_store.search_messages("税", 20).expect("1-char after rebuild").len(), 2);
        assert_eq!(
            fresh_store
                .search_messages("嵌套目录项目周报", 20)
                .expect("nested after rebuild")
                .len(),
            1
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ignores_body_from_lines_and_guards_oversized_messages() {
        let root = make_temp_dir("mbox_sep_guard");
        let mbox_file = root.join("Inbox");
        let long_line = "A".repeat(1500);
        let content = format!(
            "From a@qq.com Fri Dec 20 08:00:00 2026\n\
             From: a@qq.com\n\
             To: b@qq.com\n\
             Message-ID: <ok1@qq.com>\n\
             Subject: Msg with From in body\n\n\
             First paragraph.\n\n\
             From our engineering review yesterday, everything looks solid.\n\n\
             From big@qq.com Fri Dec 20 09:00:00 2026\n\
             From: big@qq.com\n\
             To: b@qq.com\n\
             Message-ID: <big@qq.com>\n\
             Subject: Oversized\n\n\
             {long_line}\n\n\
             From c@qq.com Fri Dec 20 10:00:00 2026\n\
             From: c@qq.com\n\
             To: b@qq.com\n\
             Message-ID: <ok2@qq.com>\n\
             Subject: Trailing valid message\n\n\
             Small valid body.\n"
        );
        std::fs::write(&mbox_file, content).unwrap();

        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();
        let stats = import_mbox_path(
            &store,
            &eml_store,
            &mbox_file,
            &ImportOptions {
                archive_name: "Guard".into(),
                max_message_bytes: 1024,
                ..ImportOptions::default()
            },
        )
        .unwrap();

        assert_eq!(stats.imported, 2);
        assert_eq!(stats.errors, 1);
        let hits = store.search_messages("engineering review", 10).unwrap();
        assert_eq!(hits.len(), 1);
        let detail = store.get_message_detail(&hits[0].id).unwrap().unwrap();
        assert!(detail.text_body.contains("From our engineering review yesterday"));
        assert_eq!(store.search_messages("Trailing valid", 10).unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn emits_progress_events_during_mbox_and_eml_import() {
        let root = make_temp_dir("mbox_progress");
        let mbox_file = root.join("Inbox");
        std::fs::write(
            &mbox_file,
            "From a@qq.com Fri Dec 20 08:00:00 2026\nFrom: a@qq.com\nTo: b@qq.com\nMessage-ID: <p1@qq.com>\nSubject: One\n\nBody1\n\nFrom c@qq.com Fri Dec 20 09:00:00 2026\nFrom: c@qq.com\nTo: b@qq.com\nMessage-ID: <p2@qq.com>\nSubject: Two\n\nBody2\n",
        )
        .unwrap();

        let eml_dir = root.join("eml_src").join("Work");
        std::fs::create_dir_all(&eml_dir).unwrap();
        std::fs::write(
            eml_dir.join("msg1.eml"),
            b"From: d@qq.com\r\nTo: b@qq.com\r\nMessage-ID: <e1@qq.com>\r\nSubject: Eml1\r\n\r\nHello\r\n",
        )
        .unwrap();

        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();

        let mut mbox_events = Vec::new();
        let mbox_stats = import_mbox_path_with_progress(
            &store,
            &eml_store,
            &mbox_file,
            &ImportOptions {
                archive_name: "Prog".into(),
                batch_size: 1,
                ..ImportOptions::default()
            },
            |p| mbox_events.push(p.clone()),
        )
        .unwrap();
        assert_eq!(mbox_stats.imported, 2);
        assert!(mbox_events.len() >= 2);
        assert!(mbox_events.last().unwrap().done);
        assert_eq!(mbox_events.last().unwrap().imported, 2);
        assert_eq!(mbox_events.last().unwrap().phase, "mbox");

        let mut eml_events = Vec::new();
        let eml_stats = import_eml_dir_with_progress(
            &store,
            &eml_store,
            &root.join("eml_src"),
            &ImportOptions {
                archive_name: "ProgEml".into(),
                batch_size: 1,
                ..ImportOptions::default()
            },
            |p| eml_events.push(p.clone()),
        )
        .unwrap();
        assert_eq!(eml_stats.imported, 1);
        assert!(eml_events.len() >= 2);
        assert!(eml_events.last().unwrap().done);
        assert_eq!(eml_events.last().unwrap().phase, "eml");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn imports_mbox_without_blank_line_empty_sender_and_bounds_overlong_lines() {
        let root = make_temp_dir("mbox_edge");
        let mbox_file = root.join("Inbox");
        // Message 1 lacks trailing blank line; Message 2 uses empty envelope sender ("From  Fri ...");
        // Message 3 contains a single line larger than max_message_bytes without newline.
        let mut raw = Vec::new();
        raw.extend_from_slice(b"From a@example.com Fri Dec 20 08:00:00 2026\r\nFrom: a@example.com\r\nSubject: Msg1\r\nMessage-ID: <m1@ex>\r\n\r\n--boundary--\r\n");
        raw.extend_from_slice(b"From  Fri Dec 20 08:05:00 2026\r\nFrom: bounce@example.com\r\nSubject: Msg2\r\nMessage-ID: <m2@ex>\r\n\r\nBounce body\r\n");
        raw.extend_from_slice(b"From c@example.com Fri Dec 20 08:10:00 2026\r\nFrom: c@example.com\r\nSubject: Huge\r\nMessage-ID: <m3@ex>\r\n\r\n");
        raw.extend_from_slice(&vec![b'X'; 4096]);
        raw.extend_from_slice(b"\r\nFrom d@example.com Fri Dec 20 08:15:00 2026\r\nFrom: d@example.com\r\nSubject: Msg4\r\nMessage-ID: <m4@ex>\r\n\r\nRecovered\r\n");
        std::fs::write(&mbox_file, &raw).unwrap();

        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();
        let stats = import_mbox_path(
            &store,
            &eml_store,
            &mbox_file,
            &ImportOptions {
                archive_name: "Edge".into(),
                batch_size: 2,
                max_message_bytes: 1024,
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(stats.imported, 3, "Msg1, Msg2, and Msg4 should all import");
        assert_eq!(stats.errors, 1, "Huge single-line message should be skipped cleanly");
        assert!(store.is_autocommit());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rebuild_index_preserves_labels_localized_imap_names_and_handles_id_collisions() {
        let root = make_temp_dir("rebuild_preserves");
        let store = StorageStore::open_file(&root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&root).unwrap();

        let acct = Account {
            id: "acc_rb".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "u@qq.com".into(),
            display_name: "U".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: "u@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        let mut inbox = store
            .get_or_create_folder("acc_rb", "INBOX", rustyfox_core::model::FolderRole::Inbox)
            .unwrap();
        inbox.display_name = "收件箱".into();
        store.upsert_folder(&inbox).unwrap();
        let mut arch = store
            .get_or_create_folder("acc_rb", "Archive", rustyfox_core::model::FolderRole::Archive)
            .unwrap();
        arch.display_name = "归档".into();
        store.upsert_folder(&arch).unwrap();

        let raw1 = b"From: a@x.com\r\nSubject: First\r\n\r\nBody1";
        let raw2 = b"From: b@x.com\r\nSubject: Second\r\n\r\nBody2";
        let (rel1, sha1) = eml_store.write_eml("acc_rb", "收件箱", 1_766_320_000, "dup", raw1).unwrap();
        // Uppercase .EML file with colliding `_dup` suffix in another folder
        let arch_dir = eml_store.mail_root().join("acc_rb").join("归档").join("2025-12");
        std::fs::create_dir_all(&arch_dir).unwrap();
        std::fs::write(arch_dir.join("1766320001_dup.EML"), raw2).unwrap();

        let d1 = parse_eml_bytes(
            raw1,
            ParseEmlParams {
                id: "dup".into(),
                account_id: "acc_rb",
                folder_id: &inbox.id,
                imap_uid: None,
                eml_rel_path: rel1,
                content_sha256: sha1,
                is_read: false,
                is_starred: false,
            },
        );
        store.insert_message(&d1).unwrap();
        store.add_label_to_message("dup", "Important").unwrap();

        let stats = rebuild_index(&store, &eml_store, 100).unwrap();
        assert_eq!(stats.imported, 2, "both colliding IDs must survive rebuild");

        let folders = store.list_folders("acc_rb").unwrap();
        assert!(folders.iter().any(|f| f.imap_name == "INBOX" && f.display_name == "收件箱"));
        assert!(folders.iter().any(|f| f.imap_name == "Archive" && f.display_name == "归档"));
        let labels = store.list_labels_with_counts().unwrap();
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].name, "Important");
        assert_eq!(labels[0].total_count, 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rebuild_index_preserves_partial_rows_flags_uids_escaped_accounts_and_sha_labels() {
        let root = make_temp_dir("rebuild_p0");
        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();

        let acct_id = "acc:bad/name";
        let acct = Account {
            id: acct_id.into(),
            kind: AccountKind::Imap,
            email: "u@corp.test".into(),
            display_name: "Corp".into(),
            imap_host: "imap.corp.test".into(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: "smtp.corp.test".into(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: "u@corp.test".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        let mut inbox = store
            .get_or_create_folder_with_display(acct_id, "INBOX", "收件箱", rustyfox_core::model::FolderRole::Inbox)
            .unwrap();
        inbox.uid_validity = Some(77);
        inbox.last_uid = 42;
        store.upsert_folder(&inbox).unwrap();
        store.mark_folder_sync_initialized(&inbox.id).unwrap();

        let arch = store
            .get_or_create_folder_with_display(acct_id, "Archive", "归档", rustyfox_core::model::FolderRole::Archive)
            .unwrap();

        // 1) headers_only and body_only rows (no .eml on disk)
        let hdr_only = rustyfox_core::model::MessageDetail {
            header: rustyfox_core::model::MessageHeader {
                id: "m_hdr".into(),
                account_id: acct_id.into(),
                folder_id: inbox.id.clone(),
                imap_uid: Some(10),
                rfc_message_id: Some("<hdr@corp.test>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_hdr".into(),
                subject: "Header Only".into(),
                from_name: None,
                from_addr: "s@corp.test".into(),
                to_addrs: "u@corp.test".into(),
                cc_addrs: String::new(),
                date_ts: 1_766_320_000,
                snippet: String::new(),
                is_read: false,
                is_starred: true,
                has_attachment: false,
                size_bytes: 100,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: rustyfox_core::model::MessageSyncState::HeadersOnly,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: String::new(),
            html_body: None,
            attachments: vec![],
        };
        store.insert_message(&hdr_only).unwrap();
        store.add_label_to_message("m_hdr", "PartialLbl").unwrap();

        let mut body_only = hdr_only.clone();
        body_only.header.id = "m_body".into();
        body_only.header.imap_uid = Some(11);
        body_only.header.rfc_message_id = Some("<body@corp.test>".into());
        body_only.header.thread_id = "thr_body".into();
        body_only.header.sync_state = rustyfox_core::model::MessageSyncState::BodyOnly;
        body_only.text_body = "BodyOnly Text".into();
        store.insert_message(&body_only).unwrap();

        // 2) Full .eml without X-Mozilla-Status: unread, starred, imap_uid=12, label="KeepLbl"
        let raw_keep = b"From: s@corp.test\r\nTo: u@corp.test\r\nMessage-ID: <keep@corp.test>\r\nSubject: Keep Flags\r\n\r\nBody";
        let (rel_keep, sha_keep) = eml_store.write_eml(acct_id, "收件箱", 1_766_320_010, "m_keep", raw_keep).unwrap();
        let d_keep = parse_eml_bytes(
            raw_keep,
            ParseEmlParams {
                id: "m_keep".into(),
                account_id: acct_id,
                folder_id: &inbox.id,
                imap_uid: Some(12),
                eml_rel_path: rel_keep,
                content_sha256: sha_keep,
                is_read: false,
                is_starred: true,
            },
        );
        store.insert_message(&d_keep).unwrap();
        store.add_label_to_message("m_keep", "KeepLbl").unwrap();

        // 3) Two identical-SHA .eml copies in different folders: only copy A has label "OnlyA"
        let raw_dup = b"From: d@corp.test\r\nMessage-ID: <dup@corp.test>\r\nSubject: Dup\r\n\r\nSame bytes";
        let (rel_a, sha_a) = eml_store.write_eml(acct_id, "收件箱", 1_766_320_020, "m_dup_a", raw_dup).unwrap();
        let (rel_b, sha_b) = eml_store.write_eml(acct_id, "归档", 1_766_320_020, "m_dup_b", raw_dup).unwrap();
        let da = parse_eml_bytes(raw_dup, ParseEmlParams { id: "m_dup_a".into(), account_id: acct_id, folder_id: &inbox.id, imap_uid: None, eml_rel_path: rel_a, content_sha256: sha_a, is_read: true, is_starred: false });
        let db = parse_eml_bytes(raw_dup, ParseEmlParams { id: "m_dup_b".into(), account_id: acct_id, folder_id: &arch.id, imap_uid: None, eml_rel_path: rel_b, content_sha256: sha_b, is_read: true, is_starred: false });
        store.insert_message(&da).unwrap();
        store.insert_message(&db).unwrap();
        store.add_label_to_message("m_dup_a", "OnlyA").unwrap();

        // 4) Stale full row whose .eml disappeared from disk
        let stale_row = parse_eml_bytes(raw_dup, ParseEmlParams { id: "m_stale".into(), account_id: acct_id, folder_id: &inbox.id, imap_uid: None, eml_rel_path: "Mail/missing/stale.eml".into(), content_sha256: "dead".into(), is_read: true, is_starred: false });
        store.insert_message(&stale_row).unwrap();

        let stats = rebuild_index(&store, &eml_store, 2).unwrap();
        assert_eq!(stats.imported, 3);
        assert_eq!(stats.errors, 0);

        // No phantom LocalArchive account created
        assert_eq!(store.list_accounts().unwrap().len(), 1);
        assert_eq!(store.list_accounts().unwrap()[0].id, acct_id);

        // Folder sync metadata preserved
        let inbox_after = store.get_folder(&inbox.id).unwrap().unwrap();
        assert_eq!(inbox_after.uid_validity, Some(77));
        assert_eq!(inbox_after.last_uid, 42);
        assert!(store.is_folder_sync_initialized(&inbox.id).unwrap());

        // Partial rows intact
        assert!(store.get_message_detail("m_hdr").unwrap().is_some());
        assert!(store.get_message_detail("m_body").unwrap().is_some());
        assert_eq!(
            store
                .get_labels_for_messages(&["m_hdr".into()])
                .unwrap()
                .get("m_hdr")
                .map(|v| v.iter().map(|l| l.name.as_str()).collect::<Vec<_>>())
                .unwrap_or_default(),
            vec!["PartialLbl"]
        );

        // Full row flags/UID/labels preserved
        let keep_after = store.get_message_detail("m_keep").unwrap().unwrap();
        assert!(!keep_after.header.is_read);
        assert!(keep_after.header.is_starred);
        assert_eq!(keep_after.header.imap_uid, Some(12));
        assert_eq!(
            store
                .get_labels_for_messages(&["m_keep".into()])
                .unwrap()
                .get("m_keep")
                .map(|v| v.iter().map(|l| l.name.as_str()).collect::<Vec<_>>())
                .unwrap_or_default(),
            vec!["KeepLbl"]
        );

        // Duplicate copy B did NOT inherit OnlyA label
        let lbl_map = store.get_labels_for_messages(&["m_dup_a".into(), "m_dup_b".into()]).unwrap();
        assert_eq!(
            lbl_map
                .get("m_dup_a")
                .map(|v| v.iter().map(|l| l.name.as_str()).collect::<Vec<_>>())
                .unwrap_or_default(),
            vec!["OnlyA"]
        );
        assert!(!lbl_map.contains_key("m_dup_b"));

        // Stale full row cleaned up
        assert!(store.get_message_detail("m_stale").unwrap().is_none());
        assert_eq!(inbox_after.unread_count, 3); // m_hdr + m_body + m_keep

        // P1-3: On Windows NTFS, case difference between DB eml_rel_path (`INBOX`) and disk (`Inbox`)
        // must still preserve message ID, imap_uid, read/starred flags, and labels.
        #[cfg(windows)]
        {
            let rel_upper = eml_store
                .write_eml("acc_case", "INBOX", 1_797_750_000, "m_case", b"From: c@example.com\r\nSubject: CaseTest\r\n\r\nBody\r\n")
                .unwrap();
            let acct_case = Account::new_local_archive("acc_case", "Case");
            store.upsert_account(&acct_case).unwrap();
            let fld_case = store.get_or_create_folder("acc_case", "INBOX", rustyfox_core::model::FolderRole::Inbox).unwrap();
            let mut det_case = parse_eml_bytes(
                b"From: c@example.com\r\nSubject: CaseTest\r\n\r\nBody\r\n",
                ParseEmlParams {
                    id: "m_case".into(),
                    account_id: "acc_case",
                    folder_id: &fld_case.id,
                    imap_uid: Some(77),
                    // Store mixed-case path in DB while disk has uppercase `INBOX`
                    eml_rel_path: rel_upper.0.replace("/INBOX/", "/Inbox/"),
                    content_sha256: rel_upper.1,
                    is_read: false,
                    is_starred: true,
                },
            );
            det_case.header.sync_state = rustyfox_core::model::MessageSyncState::Full;
            store.insert_message(&det_case).unwrap();
            store.add_label_to_message("m_case", "KeepCase").unwrap();

            rebuild_index(&store, &eml_store, 50).unwrap();
            let after = store.get_message_detail("m_case").unwrap().expect("m_case preserved");
            assert_eq!(after.header.imap_uid, Some(77));
            assert!(!after.header.is_read);
            assert!(after.header.is_starred);
            let lbls = store.get_labels_for_messages(&["m_case".to_string()]).unwrap();
            assert_eq!(
                lbls.get("m_case").map(|v| v.iter().map(|l| l.name.as_str()).collect::<Vec<_>>()),
                Some(vec!["KeepCase"])
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn item5_mid_read_io_error_commits_completed_messages_and_keeps_counts_exact() {
        struct FailAfterBytesReader {
            data: Vec<u8>,
            pos: usize,
            fail_at: usize,
        }
        impl std::io::Read for FailAfterBytesReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.pos >= self.fail_at {
                    return Err(std::io::Error::other("simulated disk sector read failure"));
                }
                let max_n = (self.fail_at - self.pos).min(buf.len()).min(self.data.len() - self.pos);
                if max_n == 0 {
                    return Ok(0);
                }
                buf[..max_n].copy_from_slice(&self.data[self.pos..self.pos + max_n]);
                self.pos += max_n;
                Ok(max_n)
            }
        }

        let root = make_temp_dir("mbox_mid_io");
        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();
        let acct = Account::new_local_archive("archive_mid_io", "MidIO");
        store.upsert_account(&acct).unwrap();

        let m1 = b"From a@example.com Fri Dec 20 08:00:00 2026\nFrom: a@example.com\r\nSubject: One\r\nMessage-ID: <m1@example.com>\r\n\r\nBody 1\r\n\n";
        let m2 = b"From a@example.com Fri Dec 20 08:01:00 2026\nFrom: a@example.com\r\nSubject: Two\r\nMessage-ID: <m2@example.com>\r\n\r\nBody 2\r\n\n";
        let m3 = b"From a@example.com Fri Dec 20 08:02:00 2026\nFrom: a@example.com\r\nSubject: Three\r\nMessage-ID: <m3@example.com>\r\n\r\nBody 3 truncated half way";
        let mut combined = Vec::new();
        combined.extend_from_slice(m1);
        combined.extend_from_slice(m2);
        let fail_at = combined.len() + 60; // past m3's `From ` line, halfway through m3 headers
        combined.extend_from_slice(m3);

        let reader = BufReader::new(FailAfterBytesReader {
            data: combined,
            pos: 0,
            fail_at,
        });
        let mut stats = ImportStats {
            account_id: acct.id.clone(),
            ..ImportStats::default()
        };
        let mut failed_messages = Vec::new();
        let mut failed_messages_count = 0usize;
        let res = import_mbox_reader_streaming(
            &store,
            &eml_store,
            &acct.id,
            "BrokenMidway",
            reader,
            DedupScope::Folder,
            500, // larger than 2 messages so they are STILL in the uncommitted batch when read fails!
            DEFAULT_MAX_MBOX_MESSAGE_BYTES,
            None,
            &mut stats,
            0,
            &mut failed_messages,
            &mut failed_messages_count,
            &mut |_| {},
        );
        assert!(matches!(res, Err(FolderStreamError::SourceIo(_))));

        // Count `.eml` files on disk
        let mut eml_files = Vec::new();
        let mut walk_skipped = 0usize;
        walk_all_emls(&eml_store.mail_root(), 0, &mut eml_files, &mut walk_skipped).unwrap();
        assert_eq!(walk_skipped, 0);
        let db_rows = store.search_messages("", 100).unwrap().len();

        // All three MUST agree strictly: 2 completely read messages committed, 0 inflated, 0 orphans!
        assert_eq!(stats.imported, 2);
        assert_eq!(db_rows, 2);
        assert_eq!(eml_files.len(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relaxed_mbox_separators_handle_bare_from_nonstandard_dates_folded_headers_and_body_from_lines() {
        // 1. Bare `From \r\n` + CRLF, non-standard date `From - 2024/01/02`, folded headers,
        //    body `From now on ...` (not split), body `From ` with only 1 header-like line
        //    (not split), and `From ` right before EOF (not split, verbatim preserved).
        let crlf_mbox = concat!(
            "From \r\n",
            "From: alice@example.com\r\n",
            "Subject: Bare CRLF First\r\n",
            "Message-ID: <bare-crlf-1@example.com>\r\n",
            "\r\n",
            "Opening paragraph.\r\n",
            "From now on we ship on Tuesdays.\r\n",
            "Another plain line.\r\n",
            "From fake-one-header\r\n",
            "Note: only one header-like line here\r\n",
            "Not a second header at all.\r\n",
            "\r\n",
            "From - 2024/01/02 99:99\r\n",
            "Received: from mx1.example.com\r\n",
            "\tby mx2.example.com\r\n",
            " with ESMTP id 12345\r\n",
            "Subject: Folded Nonstandard Second\r\n",
            "From: bob@example.com\r\n",
            "Message-ID: <bare-crlf-2@example.com>\r\n",
            "\r\n",
            "Second body line.\r\n",
            "From trailing-eof-candidate\r\n",
            "Only-One-Header: at-eof"
        );

        let root = make_temp_dir("mbox_relaxed_crlf");
        let crlf_file = root.join("InboxCRLF");
        std::fs::write(&crlf_file, crlf_mbox).unwrap();
        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();

        let stats = import_mbox_path(
            &store,
            &eml_store,
            &crlf_file,
            &ImportOptions {
                archive_name: "RelaxedCRLF".into(),
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(stats.imported, 2, "must split into exactly 2 messages");

        let hit1 = store.search_messages("Bare CRLF First", 5).unwrap();
        assert_eq!(hit1.len(), 1);
        let d1 = store.get_message_detail(&hit1[0].id).unwrap().unwrap();
        assert!(d1.text_body.contains("From now on we ship on Tuesdays."));
        assert!(d1.text_body.contains("From fake-one-header"));
        assert!(d1.text_body.contains("Note: only one header-like line here"));
        assert!(d1.text_body.contains("Not a second header at all."));

        let hit2 = store.search_messages("Folded Nonstandard Second", 5).unwrap();
        assert_eq!(hit2.len(), 1);
        let d2 = store.get_message_detail(&hit2[0].id).unwrap().unwrap();
        assert!(d2.text_body.contains("Second body line."));
        assert!(d2.text_body.contains("From trailing-eof-candidate"));
        assert!(d2.text_body.contains("Only-One-Header: at-eof"));

        // 2. LF variant: two messages separated purely by bare `From \n` + a >16 KiB body line
        //    immediately after an unescaped `From ` line (verifying bounded lookahead loses 0 bytes).
        let big_body_line = format!("BIGLINE_START_{}_BIGLINE_END", "Z".repeat(20_000));
        let lf_mbox = format!(
            "From \n\
             From: lf1@example.com\n\
             Subject: UnixNewline UniqueFirst\n\
             Message-ID: <lf-bare-1@example.com>\n\n\
             From body-before-long-line\n\
             {big_body_line}\n\n\
             From \n\
             From: lf2@example.com\n\
             Subject: UnixNewline UniqueSecond\n\
             Message-ID: <lf-bare-2@example.com>\n\n\
             Body two.\n\
             From eof-only-line"
        );
        let lf_file = root.join("InboxLF");
        std::fs::write(&lf_file, &lf_mbox).unwrap();
        let stats_lf = import_mbox_path(
            &store,
            &eml_store,
            &lf_file,
            &ImportOptions {
                archive_name: "RelaxedLF".into(),
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(stats_lf.imported, 2);
        let lf1 = store.search_messages("UnixNewline UniqueFirst", 5).unwrap();
        assert_eq!(lf1.len(), 1);
        let d_lf1 = store.get_message_detail(&lf1[0].id).unwrap().unwrap();
        assert!(d_lf1.text_body.contains("From body-before-long-line"));
        assert!(d_lf1.text_body.contains("BIGLINE_START_"));
        assert!(d_lf1.text_body.contains("_BIGLINE_END"));
        let lf2 = store.search_messages("UnixNewline UniqueSecond", 5).unwrap();
        assert_eq!(lf2.len(), 1);
        let d_lf2 = store.get_message_detail(&lf2[0].id).unwrap().unwrap();
        assert!(d_lf2.text_body.contains("From eof-only-line"));

        let _ = std::fs::remove_dir_all(&root);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]
        #[test]
        fn prop_streaming_mbox_import_never_panics_on_malformed_streams(
            chunks in proptest::collection::vec(
                proptest::prop_oneof![
                    proptest::prelude::Just(b"From sender@example.com Fri Dec 20 08:00:00 2026\n".to_vec()),
                    proptest::prelude::Just(b"From: sender@example.com\r\nSubject: Test\r\n\r\nBody line\r\n".to_vec()),
                    proptest::prelude::Just(b"X-Mozilla-Status: 0008\r\n".to_vec()),
                    proptest::prelude::Just(b"From not a real separator line\n".to_vec()),
                    proptest::collection::vec(proptest::arbitrary::any::<u8>(), 0..64),
                ],
                1..12,
            ),
        ) {
            let root = make_temp_dir("mbox_fuzz");
            let mbox_file = root.join("FuzzInbox");
            let mut raw = Vec::new();
            for c in chunks {
                raw.extend_from_slice(&c);
            }
            std::fs::write(&mbox_file, &raw).unwrap();

            let data_root = root.join("data");
            let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
            let eml_store = EmlStore::new(&data_root).unwrap();
            let res = import_mbox_path(
                &store,
                &eml_store,
                &mbox_file,
                &ImportOptions {
                    archive_name: "Fuzz".into(),
                    batch_size: 4,
                    max_message_bytes: 64 * 1024,
                    ..ImportOptions::default()
                },
            );
            proptest::prop_assert!(res.is_ok());
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn import_mbox_dedup_strict_message_id_and_content_hash() {
        let root = make_temp_dir("mbox_dedup_strict");
        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();

        // 1. Two distinct Message-IDs sharing exact Subject + Date must both import,
        //    plus two messages without Message-ID sharing Subject + Date but different bodies.
        let mbox_file = root.join("Inbox");
        let raw_mbox = concat!(
            "From sender@example.test Mon Jan  1 10:00:00 2024\r\n",
            "From: sender@example.test\r\n",
            "To: user@example.test\r\n",
            "Subject: Daily Report\r\n",
            "Date: Mon, 01 Jan 2024 10:00:00 +0000\r\n",
            "Message-ID: <report-1@example.test>\r\n\r\n",
            "Report body #1\r\n",
            "From sender@example.test Mon Jan  1 10:00:00 2024\r\n",
            "From: sender@example.test\r\n",
            "To: user@example.test\r\n",
            "Subject: Daily Report\r\n",
            "Date: Mon, 01 Jan 2024 10:00:00 +0000\r\n",
            "Message-ID: <report-2@example.test>\r\n\r\n",
            "Report body #2\r\n",
            "From sender@example.test Mon Jan  1 10:00:00 2024\r\n",
            "From: sender@example.test\r\n",
            "To: user@example.test\r\n",
            "Subject: NoId Alert\r\n",
            "Date: Mon, 01 Jan 2024 10:00:00 +0000\r\n\r\n",
            "Alert payload alpha\r\n",
            "From sender@example.test Mon Jan  1 10:00:00 2024\r\n",
            "From: sender@example.test\r\n",
            "To: user@example.test\r\n",
            "Subject: NoId Alert\r\n",
            "Date: Mon, 01 Jan 2024 10:00:00 +0000\r\n\r\n",
            "Alert payload beta\r\n",
        );
        std::fs::write(&mbox_file, raw_mbox).unwrap();

        let opts = ImportOptions {
            archive_name: "StrictDedupMbox".into(),
            ..ImportOptions::default()
        };
        let first = import_mbox_path(&store, &eml_store, &mbox_file, &opts).unwrap();
        assert_eq!(first.imported, 4, "all 4 distinct messages must import: {first:?}");
        assert_eq!(first.skipped_duplicates, 0);

        // 2. Re-importing the exact same mbox must deduplicate all 4 (2 by Message-ID, 2 by sha256).
        let second = import_mbox_path(&store, &eml_store, &mbox_file, &opts).unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.skipped_duplicates, 4);

        // 3. Legacy DB row with empty content_sha256 and no Message-ID must not cause a distinct
        //    incoming message with the same Subject + Date to be dropped.
        let conn = rusqlite::Connection::open(data_root.join("rustyfox.db")).unwrap();
        conn.execute(
            "UPDATE messages SET content_sha256 = '' WHERE subject = 'NoId Alert'",
            [],
        )
        .unwrap();
        drop(conn);

        let third_file = root.join("Inbox");
        std::fs::write(
            &third_file,
            concat!(
                "From sender@example.test Mon Jan  1 10:00:00 2024\r\n",
                "From: sender@example.test\r\n",
                "To: user@example.test\r\n",
                "Subject: NoId Alert\r\n",
                "Date: Mon, 01 Jan 2024 10:00:00 +0000\r\n\r\n",
                "Alert payload gamma\r\n",
            ),
        )
        .unwrap();
        let third = import_mbox_path(&store, &eml_store, &third_file, &opts).unwrap();
        assert_eq!(third.imported, 1, "legacy empty sha256 row must not drop distinct mail");
        assert_eq!(third.skipped_duplicates, 0);

        // Re-importing the newly imported message now deduplicates cleanly via its stored sha256.
        let fourth = import_mbox_path(&store, &eml_store, &third_file, &opts).unwrap();
        assert_eq!(fourth.imported, 0);
        assert_eq!(fourth.skipped_duplicates, 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn import_eml_dir_dedup_strict_message_id_and_content_hash() {
        let root = make_temp_dir("eml_dedup_strict");
        let data_root = root.join("data");
        let src = root.join("emls");
        std::fs::create_dir_all(src.join("FolderA")).unwrap();
        std::fs::create_dir_all(src.join("FolderB")).unwrap();

        std::fs::write(
            src.join("FolderA").join("a1.eml"),
            "From: s@example.test\r\nTo: u@example.test\r\nSubject: SameSubj\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <eml-1@example.test>\r\n\r\nBody 1\r\n",
        )
        .unwrap();
        std::fs::write(
            src.join("FolderA").join("a2.eml"),
            "From: s@example.test\r\nTo: u@example.test\r\nSubject: SameSubj\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <eml-2@example.test>\r\n\r\nBody 2\r\n",
        )
        .unwrap();
        std::fs::write(
            src.join("FolderA").join("n1.eml"),
            "From: s@example.test\r\nTo: u@example.test\r\nSubject: SameNoId\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\n\r\nNoId Body 1\r\n",
        )
        .unwrap();
        std::fs::write(
            src.join("FolderA").join("n2.eml"),
            "From: s@example.test\r\nTo: u@example.test\r\nSubject: SameNoId\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\n\r\nNoId Body 2\r\n",
        )
        .unwrap();
        // Existing account-wide Message-ID dedup behavior across folders remains intact:
        std::fs::write(
            src.join("FolderB").join("dup_cross_folder.eml"),
            "From: s@example.test\r\nTo: u@example.test\r\nSubject: SameSubj\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <eml-1@example.test>\r\n\r\nBody 1\r\n",
        )
        .unwrap();

        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();
        let opts = ImportOptions {
            archive_name: "StrictDedupEml".into(),
            ..ImportOptions::default()
        };

        let first = import_eml_dir(&store, &eml_store, &src, &opts).unwrap();
        assert_eq!(first.imported, 4, "4 distinct messages must import: {first:?}");
        assert_eq!(first.skipped_duplicates, 1, "cross-folder duplicate Message-ID skipped");

        let second = import_eml_dir(&store, &eml_store, &src, &opts).unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.skipped_duplicates, 5);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn import_mbox_enforces_sbd_recursion_depth_and_reports_skipped_dirs() {
        let root = make_temp_dir("mbox_depth_limit");
        let data_root = root.join("data");
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();

        // Top-level mbox imports cleanly.
        std::fs::write(
            src.join("TopBox"),
            "From a@example.test Mon Jan  1 10:00:00 2024\r\nFrom: a@example.test\r\nSubject: Top\r\nMessage-ID: <top-1@example.test>\r\n\r\nhi\r\n",
        )
        .unwrap();

        // Create 35 nested `.sbd` subdirectories (> 32 max depth) with an mbox at the bottom.
        let mut deep = src.clone();
        for i in 0..35 {
            deep = deep.join(format!("d{i}.sbd"));
            std::fs::create_dir(&deep).unwrap();
        }
        std::fs::write(
            deep.join("TooDeep"),
            "From a@example.test Mon Jan  1 10:00:00 2024\r\nFrom: a@example.test\r\nSubject: Deep\r\nMessage-ID: <deep-1@example.test>\r\n\r\ndeep\r\n",
        )
        .unwrap();

        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();
        let stats = import_mbox_path(
            &store,
            &eml_store,
            &src,
            &ImportOptions {
                archive_name: "DepthGuard".into(),
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(stats.imported, 1, "only TopBox should import: {stats:?}");
        assert!(
            stats.errors >= 1,
            "skipped over-depth directory must be visible in stats.errors: {stats:?}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn import_mbox_and_eml_skip_nested_junctions_with_visible_errors_and_allow_junction_root() {
        use std::process::Command;

        let root = make_temp_dir("mbox_junction_guard");
        let data_root = root.join("data");
        let picked_mbox = root.join("picked_mbox");
        let outside_mbox = root.join("outside_mbox");
        let picked_eml = root.join("picked_eml");
        let outside_eml = root.join("outside_eml");
        let direct_target = root.join("direct_target");
        for d in [&picked_mbox, &outside_mbox, &picked_eml, &outside_eml, &direct_target] {
            std::fs::create_dir_all(d).unwrap();
        }

        std::fs::write(
            outside_mbox.join("OutsideBox"),
            "From a@example.test Mon Jan  1 10:00:00 2024\r\nFrom: a@example.test\r\nSubject: Outside\r\nMessage-ID: <out-m1@example.test>\r\n\r\noutside\r\n",
        )
        .unwrap();
        std::fs::write(
            outside_eml.join("outside.eml"),
            "From: a@example.test\r\nSubject: OutsideEml\r\nMessage-ID: <out-e1@example.test>\r\n\r\noutside\r\n",
        )
        .unwrap();
        std::fs::write(
            direct_target.join("DirectBox"),
            "From a@example.test Mon Jan  1 10:00:00 2024\r\nFrom: a@example.test\r\nSubject: Direct\r\nMessage-ID: <dir-1@example.test>\r\n\r\ndirect\r\n",
        )
        .unwrap();

        let mbox_junc = picked_mbox.join("linked.sbd");
        let eml_junc = picked_eml.join("linked_sub");
        let root_junc = root.join("user_selected_junction_root");
        for (link, target) in [
            (&mbox_junc, &outside_mbox),
            (&eml_junc, &outside_eml),
            (&root_junc, &direct_target),
        ] {
            let status = Command::new("cmd")
                .args(["/C", "mklink", "/J", &link.to_string_lossy(), &target.to_string_lossy()])
                .status()
                .expect("mklink /J failed");
            assert!(status.success());
        }

        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();

        // 1. Nested junction inside mbox tree: must be skipped AND counted in stats.errors + progress.
        let mut last_mbox_prog = None;
        let mbox_stats = import_mbox_path_with_progress(
            &store,
            &eml_store,
            &picked_mbox,
            &ImportOptions {
                archive_name: "JuncMbox".into(),
                ..ImportOptions::default()
            },
            |p| last_mbox_prog = Some(p.clone()),
        )
        .unwrap();
        assert_eq!(mbox_stats.imported, 0, "nested junction must not be followed: {mbox_stats:?}");
        assert_eq!(mbox_stats.errors, 1, "skipped nested junction must be reported: {mbox_stats:?}");
        assert_eq!(last_mbox_prog.as_ref().map(|p| p.errors), Some(1));

        // 2. Nested junction inside eml tree: must be skipped AND counted in stats.errors.
        let eml_stats = import_eml_dir(
            &store,
            &eml_store,
            &picked_eml,
            &ImportOptions {
                archive_name: "JuncEml".into(),
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(eml_stats.imported, 0);
        assert_eq!(eml_stats.errors, 1, "skipped nested eml junction must be reported: {eml_stats:?}");

        // 3. Directly selected root directory that is itself a junction imports its own files cleanly.
        let root_stats = import_mbox_path(
            &store,
            &eml_store,
            &root_junc,
            &ImportOptions {
                archive_name: "JuncRoot".into(),
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(root_stats.imported, 1, "explicitly selected junction root should work: {root_stats:?}");
        assert_eq!(root_stats.errors, 0);

        for link in [&mbox_junc, &eml_junc, &root_junc] {
            let _ = std::fs::remove_dir(link);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reparse_tag_classifier_blocks_name_surrogates_and_allows_cloud_and_wof() {
        const FILE_ATTR_DIR_REPARSE: u32 = 0x0010 | 0x0400;
        const FILE_ATTR_FILE_REPARSE: u32 = 0x0020 | 0x0400;
        const FILE_ATTR_REGULAR: u32 = 0x0020;

        // Name-surrogate reparse tags (path redirects) must be blocked.
        const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003; // NTFS junction / volume mount
        const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
        assert!(is_name_surrogate_reparse_point(FILE_ATTR_DIR_REPARSE, IO_REPARSE_TAG_MOUNT_POINT));
        assert!(is_name_surrogate_reparse_point(FILE_ATTR_DIR_REPARSE, IO_REPARSE_TAG_SYMLINK));
        assert!(is_name_surrogate_reparse_point(FILE_ATTR_FILE_REPARSE, IO_REPARSE_TAG_SYMLINK));

        // Non-name-surrogate tags (OneDrive cloud placeholders, WOF, Dedup, custom non-surrogate)
        // must NOT be treated as redirects.
        for non_surrogate_tag in [
            0x9000_001A, // IO_REPARSE_TAG_CLOUD
            0x9000_101A, // IO_REPARSE_TAG_CLOUD_1
            0x9000_601A, // IO_REPARSE_TAG_CLOUD_6
            0x8000_0017, // IO_REPARSE_TAG_WOF
            0x8000_0013, // IO_REPARSE_TAG_DEDUP
            0x8000_001B, // IO_REPARSE_TAG_APPEXECLINK
            0x0000_0042, // Custom non-Microsoft non-surrogate tag
        ] {
            assert!(
                !is_name_surrogate_reparse_point(FILE_ATTR_DIR_REPARSE, non_surrogate_tag),
                "non-surrogate dir reparse tag 0x{non_surrogate_tag:08X} must be allowed"
            );
            assert!(
                !is_name_surrogate_reparse_point(FILE_ATTR_FILE_REPARSE, non_surrogate_tag),
                "non-surrogate file reparse tag 0x{non_surrogate_tag:08X} must be allowed"
            );
        }

        // Regular files without FILE_ATTRIBUTE_REPARSE_POINT are never treated as reparse links.
        assert!(!is_name_surrogate_reparse_point(FILE_ATTR_REGULAR, IO_REPARSE_TAG_SYMLINK));
    }

    #[test]
    fn rebuild_index_preserves_deep_legitimate_folders_and_reports_skipped_entries() {
        let root = make_temp_dir("rebuild_depth_and_errors");
        let data_root = root.join("data");
        let store = StorageStore::open_file(&data_root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_root).unwrap();

        // 1. Legitimate deep folder path (33 folder segments -> 35 directory levels under Mail/:
        //    <account> + 33 folder segments + <YYYY-MM>), exceeding MAX_IMPORT_DIR_DEPTH (32).
        let deep_folder = (0..33)
            .map(|i| format!("f{i}"))
            .collect::<Vec<_>>()
            .join("/");
        let raw_eml = b"From: deep@example.test\r\nTo: u@example.test\r\nSubject: DeepLegit\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <deep-legit-1@example.test>\r\n\r\nLegit deep mail.\r\n";
        let (rel, _) = eml_store
            .write_eml("acc_deep", &deep_folder, 1_704_103_200, "m_deep_1", raw_eml)
            .unwrap();
        assert!(eml_store.resolve_rel_path(&rel).unwrap().is_file());

        let stats_clean = rebuild_index(&store, &eml_store, 100).unwrap();
        assert_eq!(
            stats_clean.imported, 1,
            "legitimate deep folder written by EmlStore must not be dropped during rebuild: {stats_clean:?}"
        );
        assert_eq!(stats_clean.errors, 0, "clean deep tree should have 0 errors: {stats_clean:?}");

        // 2. Create a directory nesting past MAX_REBUILD_EML_DEPTH (130 levels under Mail/)
        //    so walk_all_emls hits its depth guard and reports skipped count in stats.errors.
        let mail_root = eml_store.mail_root();
        let over_deep = {
            let base = std::fs::canonicalize(&mail_root).unwrap_or_else(|_| mail_root.clone());
            let mut p = base;
            for _ in 0..130 {
                p.push("x");
            }
            p
        };
        std::fs::create_dir_all(&over_deep).unwrap();
        std::fs::write(over_deep.join("1_too_deep.eml"), raw_eml).unwrap();

        let stats_over = rebuild_index(&store, &eml_store, 100).unwrap();
        assert_eq!(stats_over.imported, 1, "legitimate deep message still rebuilt");
        assert!(
            stats_over.errors >= 1,
            "exceeding rebuild depth limit must be reported in stats.errors: {stats_over:?}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
