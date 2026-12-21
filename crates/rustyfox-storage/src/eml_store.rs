use std::{
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
};

use chrono::{DateTime, Utc};
use rustyfox_core::{eml::extract_attachment_bytes, mime::sanitize_windows_filename};
use sha2::{Digest, Sha256};

use crate::StorageError;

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

    /// Persist a raw RFC 5322 `.eml` payload into the SSOT directory tree.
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
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&full_path, raw_eml)?;
        Ok((rel_path, sha256))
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
        if let Some(parent) = new_full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::rename(&old_full, &new_full) {
            Ok(()) => {}
            Err(_) => {
                let bytes = std::fs::read(&old_full)?;
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&new_full)?;
                f.write_all(&bytes)?;
                f.sync_all()?;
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
        let acct_seg = safe_id_dir_segment(account_id);
        let rel = format!("Mail/{acct_seg}");
        let full = self.resolve_rel_path(&rel)?;
        let mail_root = self.mail_root();
        if full == mail_root || !full.starts_with(&mail_root) {
            return Err(StorageError::Io(std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!("refusing to delete unsafe account dir: {rel}"),
            )));
        }
        let existed = if full.exists() {
            std::fs::remove_dir_all(&full)?;
            true
        } else {
            false
        };
        let legacy_seg = sanitize_path_segment(account_id);
        if legacy_seg != acct_seg {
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
