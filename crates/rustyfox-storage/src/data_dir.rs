use std::{
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use rusqlite::{Connection, OpenFlags};

/// Canonical data directory name under `%LOCALAPPDATA%` for v0.4+ installs.
pub const NEW_DATA_DIR_NAME: &str = "dev.rustyfox.mail";
/// Legacy data directory name under `%LOCALAPPDATA%` used prior to v0.4.
pub const LEGACY_DATA_DIR_NAME: &str = "RustyFox";

/// Tables that contain real user mailbox/configuration data (explicitly excluding
/// `mcp_audit_log`, `schema_migrations`, and internal metadata so an accidental
/// read-only MCP call against an empty shell never masquerades as real user data).
const USER_DATA_TABLES: &[&str] = &[
    "accounts",
    "folders",
    "messages",
    "drafts",
    "labels",
    "filters",
    "contacts",
    "signatures",
    "outbox",
    "saved_searches",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDirSource {
    /// Explicitly specified via `RUSTYFOX_DATA_DIR`.
    EnvOverride,
    /// Fresh install or existing data in `%LOCALAPPDATA%\dev.rustyfox.mail`.
    DefaultNew,
    /// Existing legacy install with real user data in `%LOCALAPPDATA%\RustyFox`.
    LegacyWithData,
    /// Legacy `%LOCALAPPDATA%\RustyFox` contained only an empty shell (no real user data);
    /// automatically recovered to `%LOCALAPPDATA%\dev.rustyfox.mail`.
    RecoveredFromLegacyEmptyShell,
    /// Both legacy and new directories contained real data; deterministically chose new.
    ConflictResolvedToNew,
    /// Both legacy and new directories contained real data; deterministically chose legacy.
    ConflictResolvedToLegacy,
    /// Fallback when neither `RUSTYFOX_DATA_DIR` nor `LOCALAPPDATA` is available.
    FallbackRelative,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataDirProbe {
    pub dir_exists: bool,
    pub db_exists: bool,
    pub mail_dir_exists: bool,
    pub db_readable: bool,
    /// True if a non-empty `rustyfox.db` exists on disk but could not be inspected read-only;
    /// treated conservatively as containing real data so we never ignore an unreadable user DB.
    pub db_unreadable_nonempty: bool,
    pub accounts_count: u64,
    pub messages_count: u64,
    pub other_rows_count: u64,
    pub has_eml_files: bool,
    pub latest_mtime_secs: Option<i64>,
}

impl DataDirProbe {
    /// Returns `true` if this directory holds real user data (any `.eml` file, any user row
    /// in SQLite, or a non-empty unreadable `rustyfox.db`).
    pub fn has_real_data(&self) -> bool {
        self.has_eml_files
            || self.accounts_count > 0
            || self.messages_count > 0
            || self.other_rows_count > 0
            || self.db_unreadable_nonempty
    }

    /// Returns `true` if the directory looks like an empty shell (has `rustyfox.db` or `Mail/`
    /// created by an accidental startup, but zero real user data).
    pub fn is_empty_shell(&self) -> bool {
        self.dir_exists && (self.db_exists || self.mail_dir_exists) && !self.has_real_data()
    }

    fn richness_key(&self) -> (u64, u64, u64, u8, u8, i64) {
        (
            self.messages_count,
            self.accounts_count,
            self.other_rows_count,
            u8::from(self.has_eml_files),
            u8::from(self.db_unreadable_nonempty),
            self.latest_mtime_secs.unwrap_or(i64::MIN),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirConflict {
    pub chosen: PathBuf,
    pub alternate: PathBuf,
    pub chosen_probe: DataDirProbe,
    pub alternate_probe: DataDirProbe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirResolution {
    pub path: PathBuf,
    pub source: DataDirSource,
    pub warning: Option<String>,
    pub conflict: Option<DataDirConflict>,
}

fn path_mtime_secs(path: &Path) -> Option<i64> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    match modified.duration_since(UNIX_EPOCH) {
        Ok(d) => Some(d.as_secs().min(i64::MAX as u64) as i64),
        Err(e) => Some(-(e.duration().as_secs().min(i64::MAX as u64) as i64)),
    }
}

fn dir_contains_eml(root: &Path, max_depth: usize) -> bool {
    if max_depth == 0 {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_file() {
            if path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
            {
                return true;
            }
        } else if ft.is_dir() && dir_contains_eml(&path, max_depth - 1) {
            return true;
        }
    }
    false
}

fn encode_sqlite_uri_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(raw.len() + 16);
    if raw.starts_with('/') {
        out.push_str("file://");
    } else {
        // Windows drive paths like `C:/Users/...` require a leading slash after `file://`.
        out.push_str("file:///");
    }
    for byte in raw.as_bytes() {
        match byte {
            b'?' => out.push_str("%3F"),
            b'#' => out.push_str("%23"),
            b'%' => out.push_str("%25"),
            _ => out.push(*byte as char),
        }
    }
    out
}

fn open_db_strictly_readonly(db_path: &Path) -> Result<Connection, rusqlite::Error> {
    let wal_path = PathBuf::from(format!("{}-wal", db_path.to_string_lossy()));
    let has_nonempty_wal = std::fs::symlink_metadata(&wal_path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);

    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;

    if !has_nonempty_wal {
        // When no active WAL exists, open with `immutable=1` so SQLite never creates `-shm`/`-wal`
        // sidecar files during read-only probing.
        let uri = format!("{}?mode=ro&immutable=1", encode_sqlite_uri_path(db_path));
        if let Ok(conn) = Connection::open_with_flags(&uri, flags) {
            return Ok(conn);
        }
    }

    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(150));
    Ok(conn)
}

fn count_table_rows(conn: &Connection, table: &str) -> Result<u64, rusqlite::Error> {
    // Only ever called with static compile-time constants from USER_DATA_TABLES.
    let sql = format!("SELECT COUNT(*) FROM \"{table}\"");
    match conn.query_row(&sql, [], |row| row.get::<_, i64>(0)) {
        Ok(n) => Ok(n.max(0) as u64),
        Err(rusqlite::Error::SqliteFailure(_, Some(ref msg)))
            if msg.contains("no such table") =>
        {
            Ok(0)
        }
        Err(e) => Err(e),
    }
}

/// Inspect a candidate RustyFox data directory strictly read-only (never creates, modifies,
/// deletes, or moves any file or directory).
pub fn probe_data_dir(dir: &Path) -> DataDirProbe {
    let mut probe = DataDirProbe::default();
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else {
        return probe;
    };
    if !dir_meta.is_dir() {
        return probe;
    }
    probe.dir_exists = true;

    let mail_dir = dir.join("Mail");
    probe.mail_dir_exists = std::fs::symlink_metadata(&mail_dir)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    probe.has_eml_files = dir_contains_eml(&mail_dir, 12)
        || dir_contains_eml(&dir.join("Outbox"), 8)
        || dir_contains_eml(&dir.join("Quarantine"), 12);

    let db_path = dir.join("rustyfox.db");
    let wal_path = dir.join("rustyfox.db-wal");
    let mut latest_mtime = path_mtime_secs(&db_path);
    if let Some(wm) = path_mtime_secs(&wal_path) {
        latest_mtime = Some(latest_mtime.map_or(wm, |cur| cur.max(wm)));
    }
    if latest_mtime.is_none() && probe.mail_dir_exists {
        latest_mtime = path_mtime_secs(&mail_dir);
    }
    probe.latest_mtime_secs = latest_mtime;

    if let Ok(db_meta) = std::fs::symlink_metadata(&db_path)
        && db_meta.is_file()
    {
        probe.db_exists = true;
        if db_meta.len() > 0 {
            match open_db_strictly_readonly(&db_path) {
                Ok(conn) => {
                    let mut read_ok = true;
                    let mut accounts = 0u64;
                    let mut messages = 0u64;
                    let mut other = 0u64;
                    for &table in USER_DATA_TABLES {
                        match count_table_rows(&conn, table) {
                            Ok(count) => match table {
                                "accounts" => accounts = count,
                                "messages" => messages = count,
                                _ => other = other.saturating_add(count),
                            },
                            Err(_) => {
                                read_ok = false;
                                break;
                            }
                        }
                    }
                    if read_ok {
                        probe.db_readable = true;
                        probe.accounts_count = accounts;
                        probe.messages_count = messages;
                        probe.other_rows_count = other;
                    } else {
                        probe.db_unreadable_nonempty = true;
                    }
                }
                Err(_) => {
                    probe.db_unreadable_nonempty = true;
                }
            }
        }
    }

    probe
}

/// Shared RustyFox data directory resolver used by Desktop, MCP (`rustyfox-mcp`), and CLI (`rustyfox-cli`).
///
/// Inspection is strictly read-only: this function never creates, deletes, moves, or merges user data.
///
/// Resolution rules:
/// 1. Non-empty `RUSTYFOX_DATA_DIR` always wins (`EnvOverride`).
/// 2. Under `LOCALAPPDATA`, inspect `%LOCALAPPDATA%\dev.rustyfox.mail` (new) and `%LOCALAPPDATA%\RustyFox` (legacy):
///    - Only legacy has real data -> legacy (`LegacyWithData`).
///    - Legacy is absent or only an empty shell -> new (`DefaultNew` or `RecoveredFromLegacyEmptyShell`).
///    - Both have real data -> deterministic richness tie-breaker (`messages_count`, then
///      `accounts_count`, then `other_rows_count`, then `.eml` presence, then unreadable non-empty DB,
///      then latest mtime, then `dev.rustyfox.mail`), emitting a clear warning naming both directories
///      and instructing how to pin either one via `RUSTYFOX_DATA_DIR`.
/// 3. If neither `RUSTYFOX_DATA_DIR` nor `LOCALAPPDATA` is set -> `.rustyfox-data`.
pub fn resolve_data_dir_with(
    custom_data_dir: Option<&str>,
    local_appdata: Option<&str>,
) -> DataDirResolution {
    if let Some(custom) = custom_data_dir
        && !custom.trim().is_empty()
    {
        return DataDirResolution {
            path: PathBuf::from(custom),
            source: DataDirSource::EnvOverride,
            warning: None,
            conflict: None,
        };
    }

    let Some(local) = local_appdata.map(str::trim).filter(|s| !s.is_empty()) else {
        return DataDirResolution {
            path: PathBuf::from(".rustyfox-data"),
            source: DataDirSource::FallbackRelative,
            warning: None,
            conflict: None,
        };
    };

    let new_dir = PathBuf::from(local).join(NEW_DATA_DIR_NAME);
    let legacy_dir = PathBuf::from(local).join(LEGACY_DATA_DIR_NAME);
    let new_probe = probe_data_dir(&new_dir);
    let legacy_probe = probe_data_dir(&legacy_dir);

    match (legacy_probe.has_real_data(), new_probe.has_real_data()) {
        (true, false) => DataDirResolution {
            path: legacy_dir,
            source: DataDirSource::LegacyWithData,
            warning: None,
            conflict: None,
        },
        (false, _) => {
            if legacy_probe.is_empty_shell() {
                let warning = format!(
                    "Detected empty legacy shell at {} (0 accounts, 0 messages, no .eml files); using {} instead. No files were deleted or moved.",
                    legacy_dir.display(),
                    new_dir.display()
                );
                DataDirResolution {
                    path: new_dir,
                    source: DataDirSource::RecoveredFromLegacyEmptyShell,
                    warning: Some(warning),
                    conflict: None,
                }
            } else {
                DataDirResolution {
                    path: new_dir,
                    source: DataDirSource::DefaultNew,
                    warning: None,
                    conflict: None,
                }
            }
        }
        (true, true) => {
            let legacy_key = legacy_probe.richness_key();
            let new_key = new_probe.richness_key();
            let choose_legacy = legacy_key > new_key;
            let (chosen, alternate, chosen_probe, alternate_probe, source) = if choose_legacy {
                (
                    legacy_dir,
                    new_dir,
                    legacy_probe,
                    new_probe,
                    DataDirSource::ConflictResolvedToLegacy,
                )
            } else {
                (
                    new_dir,
                    legacy_dir,
                    new_probe,
                    legacy_probe,
                    DataDirSource::ConflictResolvedToNew,
                )
            };
            let warning = format!(
                "Both RustyFox data directories contain real data. Selected {} (messages={}, accounts={}, other_rows={}, has_eml={}) over {} (messages={}, accounts={}, other_rows={}, has_eml={}) by deterministic richness/recency rule. Nothing was deleted, moved, or merged; set RUSTYFOX_DATA_DIR to pin a specific directory.",
                chosen.display(),
                chosen_probe.messages_count,
                chosen_probe.accounts_count,
                chosen_probe.other_rows_count,
                chosen_probe.has_eml_files,
                alternate.display(),
                alternate_probe.messages_count,
                alternate_probe.accounts_count,
                alternate_probe.other_rows_count,
                alternate_probe.has_eml_files,
            );
            DataDirResolution {
                path: chosen.clone(),
                source,
                warning: Some(warning),
                conflict: Some(DataDirConflict {
                    chosen,
                    alternate,
                    chosen_probe,
                    alternate_probe,
                }),
            }
        }
    }
}

/// Resolve the default data directory from process environment variables (`RUSTYFOX_DATA_DIR`, `LOCALAPPDATA`).
pub fn resolve_default_data_dir() -> DataDirResolution {
    let custom = std::env::var("RUSTYFOX_DATA_DIR").ok();
    let local = std::env::var("LOCALAPPDATA").ok();
    resolve_data_dir_with(custom.as_deref(), local.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EmlStore, McpAuditRecord, StorageStore};
    use rustyfox_core::model::{Account, FolderRole};

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_datadir_{tag}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed_account_and_messages(dir: &Path, account_id: &str, msg_count: usize) {
        let _eml = EmlStore::new(dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let acct = Account::new_local_archive(account_id, "Archive");
        store.upsert_account(&acct).unwrap();
        let inbox = store
            .get_or_create_folder(account_id, "INBOX", FolderRole::Inbox)
            .unwrap();
        for idx in 0..msg_count {
            let raw = format!(
                "From: sender{idx}@example.test\r\nTo: user@example.test\r\nSubject: Msg {idx}\r\n\r\nHello {idx}\r\n"
            );
            let detail = rustyfox_core::eml::parse_eml_bytes(
                raw.as_bytes(),
                rustyfox_core::eml::ParseEmlParams {
                    id: format!("m_{account_id}_{idx}"),
                    account_id,
                    folder_id: &inbox.id,
                    imap_uid: None,
                    eml_rel_path: String::new(),
                    content_sha256: format!("sha_{account_id}_{idx}"),
                    is_read: false,
                    is_starred: false,
                },
            );
            store.insert_message(&detail).unwrap();
        }
    }

    #[test]
    fn fresh_install_uses_new_dir_without_creating_anything() {
        let root = temp_root("fresh");
        let res = resolve_data_dir_with(None, root.to_str());
        assert_eq!(res.path, root.join(NEW_DATA_DIR_NAME));
        assert_eq!(res.source, DataDirSource::DefaultNew);
        assert!(res.warning.is_none());
        assert!(res.conflict.is_none());
        assert!(!root.join(NEW_DATA_DIR_NAME).exists());
        assert!(!root.join(LEGACY_DATA_DIR_NAME).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn env_override_takes_precedence_even_when_legacy_or_new_has_data() {
        let root = temp_root("override");
        seed_account_and_messages(&root.join(LEGACY_DATA_DIR_NAME), "acc_old", 3);
        seed_account_and_messages(&root.join(NEW_DATA_DIR_NAME), "acc_new", 5);

        let custom = root.join("CustomMailbox");
        let res = resolve_data_dir_with(custom.to_str(), root.to_str());
        assert_eq!(res.path, custom);
        assert_eq!(res.source, DataDirSource::EnvOverride);
        assert!(res.warning.is_none());
        assert!(!custom.exists(), "resolver must stay read-only");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_user_with_real_data_stays_on_legacy_dir() {
        let root = temp_root("legacy");
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);
        seed_account_and_messages(&legacy_dir, "acc_legacy", 2);

        let res = resolve_data_dir_with(None, root.to_str());
        assert_eq!(res.path, legacy_dir);
        assert_eq!(res.source, DataDirSource::LegacyWithData);
        assert!(res.warning.is_none());
        assert!(res.conflict.is_none());
        // Verify probing left no extra sidecar files when DB was cleanly closed.
        assert!(!legacy_dir.join("rustyfox.db-shm").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recovers_automatically_from_accidental_empty_legacy_shell() {
        let root = temp_root("empty_shell");
        let new_dir = root.join(NEW_DATA_DIR_NAME);
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);

        // Real v0.4.0 data lives in dev.rustyfox.mail.
        seed_account_and_messages(&new_dir, "acc_real", 4);

        // Simulate v0.4.0 standalone MCP bug: empty rustyfox.db + empty Mail/ + an audit row in legacy dir.
        let _eml = EmlStore::new(&legacy_dir).unwrap();
        let shell_db = StorageStore::open_file(&legacy_dir.join("rustyfox.db")).unwrap();
        shell_db
            .record_mcp_audit(&McpAuditRecord {
                ts: 1_780_000_000,
                transport: "stdio",
                tool_name: "list_accounts",
                account_id: None,
                args_digest: "0123456789abcdef",
                allowed: true,
                outcome: "ok",
                detail: "",
            })
            .unwrap();
        drop(shell_db);

        let res = resolve_data_dir_with(None, root.to_str());
        assert_eq!(res.path, new_dir);
        assert_eq!(res.source, DataDirSource::RecoveredFromLegacyEmptyShell);
        assert!(res.warning.is_some());
        assert!(res.conflict.is_none());
        // Read-only invariant: legacy shell is NOT deleted or moved.
        assert!(legacy_dir.join("rustyfox.db").is_file());
        assert!(legacy_dir.join("Mail").is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn both_dirs_with_real_data_applies_deterministic_rule_and_warns_without_mutating() {
        let root = temp_root("both_data");
        let new_dir = root.join(NEW_DATA_DIR_NAME);
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);

        // Case A: new_dir has more messages -> chooses new_dir with conflict warning.
        seed_account_and_messages(&legacy_dir, "acc_old", 1);
        seed_account_and_messages(&new_dir, "acc_new", 5);

        let res_new = resolve_data_dir_with(None, root.to_str());
        assert_eq!(res_new.path, new_dir);
        assert_eq!(res_new.source, DataDirSource::ConflictResolvedToNew);
        let warn = res_new.warning.as_deref().unwrap_or("");
        assert!(warn.contains("RUSTYFOX_DATA_DIR"));
        assert!(warn.contains("messages=5"));
        assert!(warn.contains("messages=1"));
        let conflict = res_new.conflict.expect("conflict details must be reported");
        assert_eq!(conflict.chosen, new_dir);
        assert_eq!(conflict.alternate, legacy_dir);
        assert!(legacy_dir.join("rustyfox.db").is_file());
        assert!(new_dir.join("rustyfox.db").is_file());

        // Case B: legacy_dir has more messages -> chooses legacy_dir with conflict warning.
        seed_account_and_messages(&legacy_dir, "acc_old_extra", 10);
        let res_legacy = resolve_data_dir_with(None, root.to_str());
        assert_eq!(res_legacy.path, legacy_dir);
        assert_eq!(res_legacy.source, DataDirSource::ConflictResolvedToLegacy);
        assert!(res_legacy.warning.is_some());
        assert_eq!(res_legacy.conflict.unwrap().chosen, legacy_dir);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn eml_files_only_in_legacy_mail_tree_counts_as_real_data() {
        let root = temp_root("legacy_eml_only");
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);
        let eml = EmlStore::new(&legacy_dir).unwrap();
        eml.write_eml(
            "acc1",
            "INBOX",
            1_780_000_000,
            "m1",
            b"From: a@example.test\r\nSubject: Hi\r\n\r\nBody\r\n",
        )
        .unwrap();

        let res = resolve_data_dir_with(None, root.to_str());
        assert_eq!(res.path, legacy_dir);
        assert_eq!(res.source, DataDirSource::LegacyWithData);
        let _ = std::fs::remove_dir_all(&root);
    }
}
