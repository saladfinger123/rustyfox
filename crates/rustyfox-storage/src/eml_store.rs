use std::path::{Component, Path, PathBuf};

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
        let full_path = self.resolve_rel_path(&rel_path)?;
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&full_path, raw_eml)?;
        Ok((rel_path, sha256))
    }

    pub fn read_eml(&self, eml_rel_path: &str) -> Result<Vec<u8>, StorageError> {
        let full_path = self.resolve_rel_path(eml_rel_path)?;
        Ok(std::fs::read(full_path)?)
    }

    pub fn extract_attachment(
        &self,
        eml_rel_path: &str,
        part_index: usize,
    ) -> Result<Option<(String, Vec<u8>)>, StorageError> {
        let raw = self.read_eml(eml_rel_path)?;
        Ok(extract_attachment_bytes(&raw, part_index))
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

/// Build the canonical NTFS-safe relative path:
/// `Mail/<account>/<folder>/<YYYY-MM>/<ts>_<id>.eml`
pub fn build_eml_rel_path(account_id: &str, folder_path: &str, date_ts: i64, msg_id: &str) -> String {
    let acct_seg = sanitize_path_segment(account_id);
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
}
