use std::{
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use chrono::{DateTime, NaiveDate, Utc};
use rustyfox_core::{eml::extract_attachment_bytes, mime::sanitize_windows_filename};
use sha2::{Digest, Sha256};

use crate::StorageError;

static TMP_WRITE_SEQ: AtomicU64 = AtomicU64::new(1);

fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.eml");
    let seq = TMP_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!("{file_name}.tmp.{}.{seq}", std::process::id());
    let tmp_path = dest.with_file_name(tmp_name);

    let write_res = (|| -> Result<(), StorageError> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    // Rust's `std::fs::rename` replaces existing targets atomically on both Unix and Windows
    // (`SetFileInformationByHandle(FileRenameInfo, ReplaceIfExists=TRUE)`). Retry transiently
    // locked targets instead of ever calling `remove_file(dest)` before rename.
    let mut last_err = None;
    for attempt in 0..5 {
        match std::fs::rename(&tmp_path, dest) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(10u64 << attempt));
                }
            }
        }
    }
    if let Some(rename_err) = last_err {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(rename_err.into());
    }
    Ok(())
}

fn remove_stale_tmp_under(dir: &Path) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            removed += remove_stale_tmp_under(&path);
        } else if path.is_file()
            && let Some(name) = path.file_name().and_then(|s| s.to_str())
            && name.contains(".eml.tmp.")
            && std::fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// Standard RFC 5322 `.eml` directory-tree store (Single Source of Truth).
///
/// Layout:
/// `<data_root>/Mail/<account_slug>/<folder_segments...>/<YYYY-MM>/<ts>_<id>.eml`
///
/// Every segment is sanitized for Windows NTFS safety (zero Maildir `:2,S` colons,
/// no reserved Windows device names, no path traversal).
#[derive(Debug, Clone)]
pub struct EmlStore {
    data_root: PathBuf,
}

impl EmlStore {
    pub fn new(data_root: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let data_root = data_root.into();
        std::fs::create_dir_all(data_root.join("Mail"))?;
        Ok(Self { data_root })
    }

    /// Open an `EmlStore` handle without creating `<data_root>/Mail` on disk.
    /// Used by read-only / standalone MCP probes so missing data dirs stay untouched.
    pub fn open_lazy(data_root: impl Into<PathBuf>) -> Self {
        Self {
            data_root: data_root.into(),
        }
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    pub fn mail_root(&self) -> PathBuf {
        self.data_root.join("Mail")
    }

    /// Resolve the canonical NTFS-safe directory for a given account folder under `Mail/`.
    pub fn folder_dir(&self, account_id: &str, folder_path: &str) -> Result<PathBuf, StorageError> {
        let acct_seg = safe_id_dir_segment(account_id);
        let mut rel_parts: Vec<String> = vec!["Mail".to_string(), acct_seg];
        let folder_parts: Vec<String> = folder_path
            .split(['/', '\\'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_path_segment)
            .collect();
        if folder_parts.is_empty() {
            rel_parts.push("INBOX".to_string());
        } else {
            rel_parts.extend(folder_parts);
        }
        self.resolve_mail_path(&rel_parts.join("/"))
    }

    /// Persist a raw RFC 5322 `.eml` payload atomically into the SSOT directory tree
    /// (same-directory temp file + `sync_all` + atomic rename).
    /// Returns `(eml_rel_path_posix, content_sha256_hex)`.
    pub fn write_eml(
        &self,
        account_id: &str,
        folder_path: &str,
        date_ts: i64,
        msg_id: &str,
        raw_eml: &[u8],
    ) -> Result<(String, String), StorageError> {
        let sha256 = hex_sha256(raw_eml);
        let rel_path = build_eml_rel_path(account_id, folder_path, date_ts, msg_id);
        let full_path = self.resolve_mail_path(&rel_path)?;
        write_file_atomic(&full_path, raw_eml)?;
        Ok((rel_path, sha256))
    }

    pub fn quarantine_root(&self) -> PathBuf {
        self.data_root.join("Quarantine")
    }

    /// Move a server-deleted `.eml` from `Mail/` into `<data_root>/Quarantine/<YYYY-MM-DD>/...`
    /// where it is excluded from SQLite search and `rebuild-index`, yet recoverable for 30 days.
    pub fn quarantine_eml(&self, eml_rel_path: &str) -> Result<Option<String>, StorageError> {
        self.quarantine_eml_on_date(eml_rel_path, Utc::now().date_naive())
    }

    pub fn quarantine_eml_on_date(
        &self,
        eml_rel_path: &str,
        bucket_date: NaiveDate,
    ) -> Result<Option<String>, StorageError> {
        let src_full = self.resolve_mail_path(eml_rel_path)?;
        if !src_full.is_file() {
            return Ok(None);
        }
        let sub_rel = eml_rel_path
            .strip_prefix("Mail/")
            .unwrap_or(eml_rel_path)
            .trim_start_matches('/');
        let date_str = bucket_date.format("%Y-%m-%d").to_string();
        let mut q_rel = format!("Quarantine/{date_str}/{sub_rel}");
        let q_root = self.quarantine_root();
        let mut dst_full = self.resolve_rel_path(&q_rel)?;
        let mut suffix = 1usize;
        while dst_full.exists() {
            let stem = sub_rel.strip_suffix(".eml").unwrap_or(sub_rel);
            q_rel = format!("Quarantine/{date_str}/{stem}_{suffix}.eml");
            dst_full = self.resolve_rel_path(&q_rel)?;
            suffix += 1;
        }
        if !dst_full.starts_with(&q_root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe quarantine path: {q_rel}"),
            )));
        }
        if let Some(parent) = dst_full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::rename(&src_full, &dst_full) {
            Ok(()) => {}
            Err(_) => {
                let bytes = std::fs::read(&src_full)?;
                write_file_atomic(&dst_full, &bytes)?;
                std::fs::remove_file(&src_full)?;
            }
        }
        Ok(Some(q_rel))
    }

    /// Restore a quarantined `.eml` back into `<data_root>/Mail/...` (collision-safe).
    /// Returns the restored `Mail/...` relative path.
    pub fn restore_quarantined_eml(&self, quarantine_rel_path: &str) -> Result<String, StorageError> {
        let src_full = self.resolve_rel_path(quarantine_rel_path)?;
        let q_root = self.quarantine_root();
        if !src_full.starts_with(&q_root) || !src_full.is_file() {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::NotFound,
                format!("quarantined .eml not found: {quarantine_rel_path}"),
            )));
        }
        let rest = quarantine_rel_path
            .strip_prefix("Quarantine/")
            .ok_or_else(|| {
                StorageError::Io(std::io::Error::new(
                    ErrorKind::InvalidInput,
                    format!("invalid quarantine path: {quarantine_rel_path}"),
                ))
            })?;
        // Strip leading `<YYYY-MM-DD>/` bucket directory.
        let (_, sub_rel) = rest.split_once('/').ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                ErrorKind::InvalidInput,
                format!("quarantine path missing date bucket: {quarantine_rel_path}"),
            ))
        })?;
        let mut mail_rel = format!("Mail/{sub_rel}");
        let mut dst_full = self.resolve_mail_path(&mail_rel)?;
        let mut suffix = 1usize;
        while dst_full.exists() {
            let stem = sub_rel.strip_suffix(".eml").unwrap_or(sub_rel);
            mail_rel = format!("Mail/{stem}_restored_{suffix}.eml");
            dst_full = self.resolve_mail_path(&mail_rel)?;
            suffix += 1;
        }
        if let Some(parent) = dst_full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::rename(&src_full, &dst_full) {
            Ok(()) => {}
            Err(_) => {
                let bytes = std::fs::read(&src_full)?;
                write_file_atomic(&dst_full, &bytes)?;
                std::fs::remove_file(&src_full)?;
            }
        }
        Ok(mail_rel)
    }

    /// Purge quarantine date buckets strictly older than `retention_days` (default 30).
    pub fn purge_expired_quarantine(&self, retention_days: i64) -> usize {
        self.purge_expired_quarantine_as_of(Utc::now().date_naive(), retention_days)
    }

    pub fn purge_expired_quarantine_as_of(&self, today: NaiveDate, retention_days: i64) -> usize {
        let q_root = self.quarantine_root();
        let Ok(entries) = std::fs::read_dir(&q_root) else {
            return 0;
        };
        let cutoff = today - chrono::Duration::days(retention_days.max(1));
        let mut purged = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Ok(bucket_date) = NaiveDate::parse_from_str(name, "%Y-%m-%d")
                && bucket_date < cutoff
                && std::fs::remove_dir_all(&path).is_ok()
            {
                purged += 1;
            }
        }
        purged
    }

    /// Remove any stale `*.eml.tmp.*` files left behind by interrupted writes under `Mail/` and `Outbox/`.
    pub fn cleanup_stale_tmp_files(&self) -> usize {
        remove_stale_tmp_under(&self.mail_root()) + remove_stale_tmp_under(&self.outbox_root())
    }

    pub fn read_eml(&self, eml_rel_path: &str) -> Result<Vec<u8>, StorageError> {
        let full_path = self.resolve_mail_path(eml_rel_path)?;
        let meta = std::fs::symlink_metadata(&full_path)?;
        if meta.file_type().is_symlink() {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("refusing to follow symlinked .eml: {eml_rel_path}"),
            )));
        }
        let mail_root_canon = std::fs::canonicalize(self.mail_root())?;
        let file_canon = std::fs::canonicalize(&full_path)?;
        if !file_canon.starts_with(&mail_root_canon) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("eml canonical path escapes Mail directory: {eml_rel_path}"),
            )));
        }
        Ok(std::fs::read(&file_canon)?)
    }

    /// Read ONLY the RFC 5322 header prefix of a `.eml` file, stopping at the blank-line
    /// header/body separator or `max_bytes` (whichever comes first). Avoids reading large
    /// MIME bodies and attachments from disk when only header inspection is needed.
    pub fn read_eml_header(
        &self,
        eml_rel_path: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, StorageError> {
        use std::io::Read;

        let full_path = self.resolve_mail_path(eml_rel_path)?;
        let meta = std::fs::symlink_metadata(&full_path)?;
        if meta.file_type().is_symlink() {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("refusing to follow symlinked .eml: {eml_rel_path}"),
            )));
        }
        let mail_root_canon = std::fs::canonicalize(self.mail_root())?;
        let file_canon = std::fs::canonicalize(&full_path)?;
        if !file_canon.starts_with(&mail_root_canon) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("eml canonical path escapes Mail directory: {eml_rel_path}"),
            )));
        }
        let cap = max_bytes.max(1024);
        let mut file = std::fs::File::open(&file_canon)?;
        let mut buf = Vec::with_capacity(cap.min(8192));
        let mut chunk = [0u8; 4096];
        while buf.len() < cap {
            let want = chunk.len().min(cap - buf.len());
            let n = file.read(&mut chunk[..want])?;
            if n == 0 {
                break;
            }
            let scan_from = buf.len().saturating_sub(3);
            buf.extend_from_slice(&chunk[..n]);
            let tail = &buf[scan_from..];
            if let Some(pos) = tail
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|p| scan_from + p + 4)
                .or_else(|| {
                    tail.windows(2)
                        .position(|w| w == b"\n\n")
                        .map(|p| scan_from + p + 2)
                })
            {
                buf.truncate(pos);
                break;
            }
        }
        Ok(buf)
    }

    /// Compute a collision-free target relative path for moving an `.eml` without modifying disk.
    pub fn plan_move_eml_rel_path(
        &self,
        old_rel_path: &str,
        account_id: &str,
        target_folder_path: &str,
        date_ts: i64,
        msg_id: &str,
    ) -> Result<String, StorageError> {
        let mut candidate_rel = build_eml_rel_path(account_id, target_folder_path, date_ts, msg_id);
        if candidate_rel == old_rel_path {
            return Ok(candidate_rel);
        }
        let mut new_full = self.resolve_mail_path(&candidate_rel)?;
        let mut suffix = 1usize;
        while new_full.exists() {
            candidate_rel = build_eml_rel_path(
                account_id,
                target_folder_path,
                date_ts,
                &format!("{msg_id}_{suffix}"),
            );
            new_full = self.resolve_mail_path(&candidate_rel)?;
            suffix += 1;
        }
        Ok(candidate_rel)
    }

    /// Move an `.eml` file to a pre-planned relative path (called after DB transaction commit).
    pub fn move_eml_to_rel(
        &self,
        old_rel_path: &str,
        new_rel_path: &str,
    ) -> Result<(), StorageError> {
        if old_rel_path == new_rel_path {
            return Ok(());
        }
        let old_full = self.resolve_mail_path(old_rel_path)?;
        if !old_full.is_file() {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::NotFound,
                format!("source .eml missing on disk: {old_rel_path}"),
            )));
        }
        let new_full = self.resolve_mail_path(new_rel_path)?;
        if new_full.exists() {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::AlreadyExists,
                format!("target .eml already exists on disk: {new_rel_path}"),
            )));
        }
        if let Some(parent) = new_full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::rename(&old_full, &new_full) {
            Ok(()) => {}
            Err(_) => {
                let bytes = std::fs::read(&old_full)?;
                write_file_atomic(&new_full, &bytes)?;
                std::fs::remove_file(&old_full)?;
            }
        }
        Ok(())
    }

    /// Move an `.eml` file atomically to a target folder bucket under `Mail/`,
    /// avoiding overwrites with `_1`, `_2` suffixes when a collision occurs.
    pub fn move_eml(
        &self,
        old_rel_path: &str,
        account_id: &str,
        target_folder_path: &str,
        date_ts: i64,
        msg_id: &str,
    ) -> Result<String, StorageError> {
        let old_full = self.resolve_mail_path(old_rel_path)?;
        if !old_full.is_file() {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::NotFound,
                format!("source .eml missing on disk: {old_rel_path}"),
            )));
        }
        let candidate_rel =
            self.plan_move_eml_rel_path(old_rel_path, account_id, target_folder_path, date_ts, msg_id)?;
        self.move_eml_to_rel(old_rel_path, &candidate_rel)?;
        Ok(candidate_rel)
    }

    pub fn rollback_move_eml(&self, current_rel_path: &str, original_rel_path: &str) {
        if current_rel_path == original_rel_path {
            return;
        }
        if let (Ok(cur), Ok(orig)) = (
            self.resolve_mail_path(current_rel_path),
            self.resolve_mail_path(original_rel_path),
        ) && cur.is_file()
            && !orig.exists()
        {
            if let Some(parent) = orig.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::rename(cur, orig);
        }
    }

    pub fn delete_eml(&self, eml_rel_path: &str) -> Result<bool, StorageError> {
        let full = self.resolve_mail_path(eml_rel_path)?;
        match std::fs::remove_file(&full) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn delete_account_dir(&self, account_id: &str) -> Result<bool, StorageError> {
        self.delete_account_dir_with_retained(account_id, &[])
    }

    /// Delete the `.eml` directory for `account_id` while refusing to delete any directory segment
    /// (including legacy unsalted segments) still owned by any remaining account in `retained_account_ids`.
    pub fn delete_account_dir_with_retained(
        &self,
        account_id: &str,
        retained_account_ids: &[String],
    ) -> Result<bool, StorageError> {
        let acct_seg = safe_id_dir_segment(account_id);
        let seg_owned_by_other = |seg: &str| {
            retained_account_ids.iter().any(|other| {
                other != account_id
                    && (safe_id_dir_segment(other).eq_ignore_ascii_case(seg)
                        || sanitize_path_segment(other).eq_ignore_ascii_case(seg))
            })
        };
        let rel = format!("Mail/{acct_seg}");
        let full = self.resolve_rel_path(&rel)?;
        let mail_root = self.mail_root();
        if full == mail_root || !full.starts_with(&mail_root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("refusing to delete unsafe account dir: {rel}"),
            )));
        }
        let existed = if full.exists() && !seg_owned_by_other(&acct_seg) {
            std::fs::remove_dir_all(&full)?;
            true
        } else {
            false
        };
        let legacy_seg = sanitize_path_segment(account_id);
        if legacy_seg != acct_seg && !seg_owned_by_other(&legacy_seg) {
            let legacy_rel = format!("Mail/{legacy_seg}");
            if let Ok(legacy_full) = self.resolve_rel_path(&legacy_rel)
                && legacy_full != mail_root
                && legacy_full.starts_with(&mail_root)
                && legacy_full.exists()
            {
                let _ = std::fs::remove_dir_all(&legacy_full);
            }
        }
        Ok(existed)
    }

    pub fn prune_empty_folder_dirs(&self, account_id: &str, folder_path: &str) {
        let acct_seg = safe_id_dir_segment(account_id);
        let acct_dir = self.mail_root().join(&acct_seg);
        let folder_parts: Vec<String> = folder_path
            .split(['/', '\\'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_path_segment)
            .collect();
        if folder_parts.is_empty() {
            return;
        }
        let mut target = acct_dir.clone();
        for seg in &folder_parts {
            target.push(seg);
        }
        if !target.is_dir() {
            return;
        }
        if let Ok(entries) = std::fs::read_dir(&target) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let _ = std::fs::remove_dir(&p);
                }
            }
        }
        let mut cur = target;
        while cur != acct_dir && cur.starts_with(&acct_dir) {
            if std::fs::remove_dir(&cur).is_err() {
                break;
            }
            let Some(parent) = cur.parent() else {
                break;
            };
            cur = parent.to_path_buf();
        }
    }

    pub fn draft_staging_root(&self) -> PathBuf {
        self.data_root.join("DraftStaging")
    }

    pub fn outbox_root(&self) -> PathBuf {
        self.data_root.join("Outbox")
    }

    /// Atomically write an outbox `.eml` outside `Mail/` so `rebuild-index` never imports unsent mail.
    /// Returns `(rel_path_posix, content_sha256_hex)`.
    pub fn write_outbox_eml(
        &self,
        account_id: &str,
        outbox_id: &str,
        raw_eml: &[u8],
    ) -> Result<(String, String), StorageError> {
        let acct_seg = safe_id_dir_segment(account_id);
        let id_seg = safe_id_dir_segment(outbox_id);
        let rel = format!("Outbox/{acct_seg}/{id_seg}.eml");
        let full = self.resolve_rel_path(&rel)?;
        let root = self.outbox_root();
        if !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe outbox path: {rel}"),
            )));
        }
        write_file_atomic(&full, raw_eml)?;
        Ok((rel, hex_sha256(raw_eml)))
    }

    pub fn read_outbox_eml(&self, rel_path: &str) -> Result<Vec<u8>, StorageError> {
        let full = self.resolve_rel_path(rel_path)?;
        let root = self.outbox_root();
        if !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe outbox path: {rel_path}"),
            )));
        }
        Ok(std::fs::read(full)?)
    }

    pub fn delete_outbox_eml(&self, rel_path: &str) -> Result<bool, StorageError> {
        let full = self.resolve_rel_path(rel_path)?;
        let root = self.outbox_root();
        if !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe outbox path: {rel_path}"),
            )));
        }
        match std::fs::remove_file(&full) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn write_draft_attachment(
        &self,
        draft_id: &str,
        att_id: &str,
        filename: &str,
        bytes: &[u8],
    ) -> Result<String, StorageError> {
        let draft_seg = safe_id_dir_segment(draft_id);
        let att_seg = sanitize_path_segment(att_id);
        let file_seg = sanitize_path_segment(filename);
        let rel = format!("DraftStaging/{draft_seg}/{att_seg}_{file_seg}");
        let full = self.resolve_rel_path(&rel)?;
        let root = self.draft_staging_root();
        if !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe draft attachment path: {rel}"),
            )));
        }
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&full, bytes)?;
        Ok(rel)
    }

    pub fn read_draft_attachment(&self, staging_rel_path: &str) -> Result<Vec<u8>, StorageError> {
        let full = self.resolve_rel_path(staging_rel_path)?;
        let root = self.draft_staging_root();
        if !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe draft attachment path: {staging_rel_path}"),
            )));
        }
        Ok(std::fs::read(full)?)
    }

    pub fn delete_draft_attachment(&self, staging_rel_path: &str) -> Result<bool, StorageError> {
        let full = self.resolve_rel_path(staging_rel_path)?;
        let root = self.draft_staging_root();
        if !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe draft attachment path: {staging_rel_path}"),
            )));
        }
        match std::fs::remove_file(&full) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn delete_draft_staging_dir(&self, draft_id: &str) -> Result<bool, StorageError> {
        let draft_seg = safe_id_dir_segment(draft_id);
        let rel = format!("DraftStaging/{draft_seg}");
        let full = self.resolve_rel_path(&rel)?;
        let root = self.draft_staging_root();
        if full == root || !full.starts_with(&root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("unsafe draft staging dir: {rel}"),
            )));
        }
        if !full.exists() {
            return Ok(false);
        }
        std::fs::remove_dir_all(&full)?;
        Ok(true)
    }

    pub fn extract_attachment(
        &self,
        eml_rel_path: &str,
        part_index: usize,
    ) -> Result<Option<(String, Vec<u8>)>, StorageError> {
        let raw = self.read_eml(eml_rel_path)?;
        Ok(extract_attachment_bytes(&raw, part_index))
    }

    /// Resolve a relative `.eml` path and enforce strict containment inside `<data_root>/Mail/`.
    pub fn resolve_mail_path(&self, rel: &str) -> Result<PathBuf, StorageError> {
        let full = self.resolve_rel_path(rel)?;
        let mail_root = self.mail_root();
        if full == mail_root || !full.starts_with(&mail_root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("eml path escapes Mail directory: {rel}"),
            )));
        }
        Ok(full)
    }

    /// Safely resolve a forward-slash relative path under `data_root`, rejecting `..` or rooted paths.
    pub fn resolve_rel_path(&self, rel: &str) -> Result<PathBuf, StorageError> {
        let mut out = self.data_root.clone();
        for comp in Path::new(rel).components() {
            match comp {
                Component::Normal(seg) => out.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(StorageError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("unsafe relative eml path: {rel}"),
                    )));
                }
            }
        }
        Ok(out)
    }
}

pub fn sanitize_path_segment(seg: &str) -> String {
    let cleaned = sanitize_windows_filename(seg);
    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

/// Collision-safe NTFS directory segment for account/draft IDs.
/// Unmodified for normal safe IDs (`acc_<uuid>`, `local_archive`, `alice@qq.com`); appends an
/// 8-hex SHA-256 suffix whenever sanitization alters the ID so distinct IDs never collide on disk.
pub fn safe_id_dir_segment(id: &str) -> String {
    let cleaned = sanitize_path_segment(id);
    if cleaned == id && !id.contains(['/', '\\']) {
        cleaned
    } else {
        let hash = hex_sha256(id.as_bytes());
        format!("{cleaned}_{}", &hash[..8])
    }
}

/// Build the canonical NTFS-safe relative path:
/// `Mail/<account>/<folder>/<YYYY-MM>/<ts>_<id>.eml`
pub fn build_eml_rel_path(account_id: &str, folder_path: &str, date_ts: i64, msg_id: &str) -> String {
    let acct_seg = safe_id_dir_segment(account_id);
    let mut segs: Vec<String> = vec!["Mail".to_string(), acct_seg];
    let folder_parts: Vec<String> = folder_path
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_path_segment)
        .collect();
    if folder_parts.is_empty() {
        segs.push("INBOX".to_string());
    } else {
        segs.extend(folder_parts);
    }

    let ym = DateTime::<Utc>::from_timestamp(date_ts, 0)
        .map(|dt| dt.format("%Y-%m").to_string())
        .unwrap_or_else(|| "1970-01".to_string());
    segs.push(ym);

    let safe_id = sanitize_path_segment(msg_id);
    let ts_part = date_ts.max(0);
    segs.push(format!("{ts_part}_{safe_id}.eml"));
    segs.join("/")
}

pub fn hex_sha256(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_ntfs_safe_eml_paths_without_colons() {
        let rel = build_eml_rel_path("alice@qq.com", "Inbox/CON/2026:Q3", 1_797_740_000, "msg:1/2");
        assert!(rel.starts_with("Mail/alice@qq.com/Inbox/_CON/2026_Q3/2026-12/"));
        assert!(rel.ends_with(".eml"));
        assert!(!rel.contains(':'));
    }

    #[test]
    fn read_and_delete_eml_reject_paths_outside_mail_root() {
        let dir = std::env::temp_dir().join(format!("rustyfox_eml_guard_{}", uuid::Uuid::new_v4()));
        let store = EmlStore::new(&dir).unwrap();
        let policy_file = dir.join("mcp_policy.toml");
        let db_file = dir.join("rustyfox.db");
        std::fs::write(&policy_file, b"secret").unwrap();
        std::fs::write(&db_file, b"db").unwrap();

        assert!(store.read_eml("mcp_policy.toml").is_err());
        assert!(store.delete_eml("rustyfox.db").is_err());
        assert!(store.read_eml("Mail/../mcp_policy.toml").is_err());
        assert!(store.read_eml("Mail").is_err());
        assert!(db_file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_id_dir_segment_prevents_collisions_across_sanitized_ids() {
        assert_ne!(safe_id_dir_segment("team/alice"), safe_id_dir_segment("alice"));
        assert_ne!(safe_id_dir_segment("CON"), safe_id_dir_segment("_CON"));
        assert_eq!(safe_id_dir_segment("acc_1234abcd"), "acc_1234abcd");
    }

    #[test]
    fn atomic_write_stale_tmp_cleanup_and_30d_quarantine_restore_work() {
        let dir = std::env::temp_dir().join(format!("rustyfox_a4_eml_{}", uuid::Uuid::new_v4()));
        let store = EmlStore::new(&dir).unwrap();
        let raw = b"From: alice@example.com\r\nTo: bob@example.com\r\nSubject: Q\r\n\r\nHello\r\n";

        // 1. Atomic write succeeds and leaves zero `.eml.tmp.*` artifacts behind.
        let (rel, _sha) = store.write_eml("acc1", "INBOX", 1_797_740_000, "m1", raw).unwrap();
        assert_eq!(store.read_eml(&rel).unwrap(), raw);
        let parent = store.resolve_mail_path(&rel).unwrap().parent().unwrap().to_path_buf();
        let leftover_tmp: Vec<_> = std::fs::read_dir(&parent)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".eml.tmp."))
            .collect();
        assert!(leftover_tmp.is_empty());

        // 2. Interrupted partial `.eml.tmp.*` is skipped by rebuild-index and removed on startup cleanup.
        let stale_tmp = parent.join("1797740000_partial.eml.tmp.99999.1");
        std::fs::write(&stale_tmp, b"partial truncated").unwrap();
        let db = crate::StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let stats = crate::rebuild_index(&db, &store, 100).unwrap();
        assert_eq!(stats.imported, 1, "rebuild_index must skip partial .eml.tmp.* files");
        assert_eq!(store.cleanup_stale_tmp_files(), 1);
        assert!(!stale_tmp.exists());

        // 3. Quarantine moves `.eml` outside Mail/, invisible to rebuild_index, and restores cleanly.
        let d_old = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let d_recent = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        let d_today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let q_rel = store.quarantine_eml_on_date(&rel, d_recent).unwrap().expect("quarantined");
        assert!(q_rel.starts_with("Quarantine/2026-12-20/"));
        assert!(!store.resolve_mail_path(&rel).unwrap().exists());
        assert!(store.resolve_rel_path(&q_rel).unwrap().is_file());

        // Rebuild index on fresh DB must NOT import quarantined files.
        let db2 = crate::StorageStore::open_file(&dir.join("fresh.db")).unwrap();
        let stats2 = crate::rebuild_index(&db2, &store, 100).unwrap();
        assert_eq!(stats2.imported, 0, "quarantined .eml must not be indexed");

        // Restore brings the exact bytes back under Mail/ so rebuild-index recovers the message!
        let restored_rel = store.restore_quarantined_eml(&q_rel).unwrap();
        assert_eq!(store.read_eml(&restored_rel).unwrap(), raw);
        let stats3 = crate::rebuild_index(&db2, &store, 100).unwrap();
        assert_eq!(stats3.imported, 1);

        // 4. 30-day retention purge removes buckets strictly older than 30 days and keeps recent ones.
        let (rel2, _) = store.write_eml("acc1", "INBOX", 1_797_740_001, "m2", raw).unwrap();
        let (rel3, _) = store.write_eml("acc1", "INBOX", 1_797_740_002, "m3", raw).unwrap();
        let q_old = store.quarantine_eml_on_date(&rel2, d_old).unwrap().unwrap();
        let q_new = store.quarantine_eml_on_date(&rel3, d_recent).unwrap().unwrap();
        assert_eq!(store.purge_expired_quarantine_as_of(d_today, 30), 1);
        assert!(!store.resolve_rel_path(&q_old).unwrap().exists());
        assert!(store.resolve_rel_path(&q_new).unwrap().is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_delete_account_dir_with_retained_never_deletes_other_accounts_legacy_dir() {
        let dir = std::env::temp_dir().join(format!("rf_p1_acct_del_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = EmlStore::new(&dir).unwrap();

        // Suppose account `alice` owns `Mail/alice` (legacy unsalted dir) and another account
        // `team/alice` sanitizes to legacy segment `alice` (or `team_alice` vs `team/alice`).
        let legacy_dir = store.mail_root().join("team_alice");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        let kept_file = legacy_dir.join("keep.eml");
        std::fs::write(&kept_file, b"From: a@b.com\r\n\r\nhi\r\n").unwrap();

        // Deleting `team/alice` while `team_alice` is still retained MUST preserve `Mail/team_alice`!
        let _ = store
            .delete_account_dir_with_retained("team/alice", &["team_alice".to_string()])
            .unwrap();
        assert!(kept_file.is_file(), "retained account dir must never be deleted");

        let _ = std::fs::remove_dir_all(&dir);
    }

    proptest::proptest! {
        #[test]
        fn prop_build_eml_rel_path_is_always_ntfs_safe_and_contained(
            account_id in ".{0,40}",
            folder_path in ".{0,60}",
            date_ts in proptest::arbitrary::any::<i64>(),
            msg_id in ".{0,40}",
        ) {
            let rel = build_eml_rel_path(&account_id, &folder_path, date_ts, &msg_id);
            proptest::prop_assert!(rel.starts_with("Mail/"));
            proptest::prop_assert!(rel.ends_with(".eml"));
            let has_forbidden = rel.chars().any(|c| {
                matches!(c, '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20
            });
            proptest::prop_assert!(!has_forbidden, "forbidden char in {rel:?}");
            for seg in rel.split('/') {
                proptest::prop_assert!(!seg.is_empty());
                proptest::prop_assert_ne!(seg, ".");
                proptest::prop_assert_ne!(seg, "..");
            }
            let store = EmlStore {
                data_root: PathBuf::from("rustyfox_virtual_root"),
            };
            let resolved = store.resolve_rel_path(&rel).expect("built rel path must resolve safely");
            proptest::prop_assert!(resolved.starts_with(&store.data_root));
        }
    }
}
