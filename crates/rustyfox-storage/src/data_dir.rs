use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use chrono::Utc;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

/// Canonical data directory name under `%LOCALAPPDATA%` for v0.4+ installs.
pub const NEW_DATA_DIR_NAME: &str = "dev.rustyfox.mail";
/// Legacy data directory name under `%LOCALAPPDATA%` used prior to v0.4.
pub const LEGACY_DATA_DIR_NAME: &str = "RustyFox";
/// Shared persisted choice record stored inside `<local_appdata>/dev.rustyfox.mail/`
/// once a dual-data-directory conflict is resolved by Desktop or a writable CLI command.
/// Read-only callers (including standalone `rustyfox-mcp`) read this file when present
/// and never create or modify it.
pub const DATA_DIR_SELECTION_FILENAME: &str = "data_dir_selection.json";

/// Clock-skew tolerance (seconds) when capping `messages.date_ts` so a forged future `Date:`
/// header (e.g. spam dated year 2099) cannot hijack recency selection.
const FUTURE_DATE_CAP_SKEW_SECS: i64 = 300;
const EML_MTIME_SCAN_BUDGET: usize = 2_000;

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
    "outbox_messages",
    "saved_searches",
];

/// User-activity `(table, timestamp_column)` pairs queried read-only to determine which
/// directory was actually used more recently. Explicitly excludes `mcp_audit_log` and
/// raw SQLite file mtime so read-only probing and MCP audit logging cannot skew recency.
///
/// Known limitations:
/// - Pure read-only UI browsing or toggling read/star flags on existing messages does not
///   update a dedicated per-row timestamp in SQLite, so those actions do not advance recency.
/// - `messages.date_ts` is capped at `now + 300s` to neutralize future-dated spam headers.
/// - `.eml` file mtime reflects local download/import time, which can be reset by third-party
///   backup tools that do not preserve file timestamps.
const ACTIVITY_TIMESTAMP_COLUMNS: &[(&str, &str)] = &[
    ("drafts", "updated_at"),
    ("outbox_messages", "updated_at"),
    ("accounts", "created_at"),
    ("filters", "updated_at"),
    ("signatures", "updated_at"),
    ("contacts", "created_at"),
    ("saved_searches", "updated_at"),
    ("account_sync_policies", "updated_at"),
    ("maintenance_tasks", "updated_at"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectedDataDirKind {
    New,
    Legacy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedDataDirSelection {
    version: u32,
    selected: SelectedDataDirKind,
    selected_path: String,
    alternate_path: String,
    decided_at: String,
    reason: String,
}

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
    /// Both legacy and new directories contained real data; first-time recency rule chose new.
    ConflictResolvedToNew,
    /// Both legacy and new directories contained real data; first-time recency rule chose legacy.
    ConflictResolvedToLegacy,
    /// Reused persisted conflict choice pointing to `%LOCALAPPDATA%\dev.rustyfox.mail`.
    PersistedChoiceToNew,
    /// Reused persisted conflict choice pointing to `%LOCALAPPDATA%\RustyFox`.
    PersistedChoiceToLegacy,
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
    /// Most recent actual user/mailbox activity timestamp (epoch seconds) derived from user
    /// tables (excluding `mcp_audit_log`) and `.eml` files under `Mail/` & `Outbox/`.
    /// Does NOT use `rustyfox.db` / `-wal` mtime when the DB is readable.
    pub latest_activity_ts: Option<i64>,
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

    /// Deterministic conflict tie-breaker prioritizing most recent actual usage first.
    fn recency_key(&self) -> (i64, u64, u64, u64, u8, u8) {
        (
            self.latest_activity_ts.unwrap_or(i64::MIN),
            self.messages_count,
            self.accounts_count,
            self.other_rows_count,
            u8::from(self.has_eml_files),
            u8::from(self.db_unreadable_nonempty),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirConflict {
    pub chosen: PathBuf,
    pub alternate: PathBuf,
    pub chosen_probe: DataDirProbe,
    pub alternate_probe: DataDirProbe,
    /// `true` once the selection has been locked in `data_dir_selection.json`.
    pub persisted: bool,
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

/// Bounded scan for the newest `.eml` file mtime (newest `<YYYY-MM>` buckets visited first).
/// Only invoked during dual-directory conflict evaluation so single-directory startups pay zero cost.
fn latest_eml_mtime_secs(root: &Path, max_depth: usize, remaining_budget: &mut usize) -> Option<i64> {
    if max_depth == 0 || *remaining_budget == 0 {
        return None;
    }
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return None;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return None;
    };
    let mut dirs = Vec::new();
    let mut max_ts: Option<i64> = None;
    for entry in entries.flatten() {
        if *remaining_budget == 0 {
            break;
        }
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
                *remaining_budget = remaining_budget.saturating_sub(1);
                if let Some(ts) = path_mtime_secs(&path) {
                    max_ts = Some(max_ts.map_or(ts, |cur| cur.max(ts)));
                }
            }
        } else if ft.is_dir() {
            dirs.push(path);
        }
    }
    // Visit lexicographically newest subdirectories (e.g. `2026-12` before `2025-01`) first.
    dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    for sub in dirs {
        if *remaining_budget == 0 {
            break;
        }
        if let Some(ts) = latest_eml_mtime_secs(&sub, max_depth - 1, remaining_budget) {
            max_ts = Some(max_ts.map_or(ts, |cur| cur.max(ts)));
        }
    }
    max_ts
}

fn encode_sqlite_uri_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let (prefix, body) = if let Some(rest) = raw
        .strip_prefix("//?/UNC/")
        .or_else(|| raw.strip_prefix("//?/unc/"))
    {
        // SQLite URI parser rejects non-empty/non-localhost authority, so Windows UNC paths
        // must use an empty authority followed by `//server/share/...`: `file:////server/share/...`.
        ("file:////", rest)
    } else if let Some(rest) = raw.strip_prefix("//?/") {
        // Verbatim local drive path `\\?\C:\...` -> `file:///C:/...`
        if rest.starts_with('/') {
            ("file://", rest)
        } else {
            ("file:///", rest)
        }
    } else if let Some(rest) = raw.strip_prefix("//") {
        // Standard Windows UNC path `\\server\share\...` -> `file:////server/share/...`
        ("file:////", rest)
    } else if raw.starts_with('/') {
        ("file://", raw.as_str())
    } else {
        // Windows drive paths like `C:/Users/...` require a leading slash after `file://`.
        ("file:///", raw.as_str())
    };

    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(prefix.len() + body.len() * 3 / 2);
    out.push_str(prefix);
    for &b in body.as_bytes() {
        let is_unreserved_or_path = b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b':' | b'-' | b'_' | b'.' | b'~');
        if is_unreserved_or_path {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn open_db_immutable_readonly(db_path: &Path) -> Result<Connection, rusqlite::Error> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;
    let uri = format!("{}?mode=ro&immutable=1", encode_sqlite_uri_path(db_path));
    Connection::open_with_flags(&uri, flags)
}

fn open_db_strictly_readonly(db_path: &Path) -> Result<Connection, rusqlite::Error> {
    let wal_path = PathBuf::from(format!("{}-wal", db_path.to_string_lossy()));
    let has_nonempty_wal = std::fs::symlink_metadata(&wal_path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);

    if !has_nonempty_wal {
        // When no active WAL exists, open with `immutable=1` so SQLite never creates `-shm`/`-wal`
        // sidecar files during read-only probing.
        if let Ok(conn) = open_db_immutable_readonly(db_path) {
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

fn max_column_i64(
    conn: &Connection,
    table: &str,
    col: &str,
    max_allowed: Option<i64>,
) -> Option<i64> {
    // Only ever called with static compile-time constants from ACTIVITY_TIMESTAMP_COLUMNS / messages.
    let res = if let Some(cap) = max_allowed {
        let sql = format!("SELECT MAX(\"{col}\") FROM \"{table}\" WHERE \"{col}\" <= ?1");
        conn.query_row(&sql, [cap], |row| row.get::<_, Option<i64>>(0))
    } else {
        let sql = format!("SELECT MAX(\"{col}\") FROM \"{table}\"");
        conn.query_row(&sql, [], |row| row.get::<_, Option<i64>>(0))
    };
    match res {
        Ok(Some(v)) if v > 0 => Some(v),
        _ => None,
    }
}

fn query_db_latest_activity_ts(conn: &Connection) -> Option<i64> {
    let cap = Utc::now().timestamp().saturating_add(FUTURE_DATE_CAP_SKEW_SECS);
    let mut best = max_column_i64(conn, "messages", "date_ts", Some(cap));
    for &(table, col) in ACTIVITY_TIMESTAMP_COLUMNS {
        if let Some(ts) = max_column_i64(conn, table, col, Some(cap)) {
            best = Some(best.map_or(ts, |cur| cur.max(ts)));
        }
    }
    best
}

fn enrich_conflict_activity(dir: &Path, probe: &mut DataDirProbe) {
    let mut budget = EML_MTIME_SCAN_BUDGET;
    let eml_mail = latest_eml_mtime_secs(&dir.join("Mail"), 12, &mut budget);
    let eml_outbox = latest_eml_mtime_secs(&dir.join("Outbox"), 8, &mut budget);
    for ts in [eml_mail, eml_outbox].into_iter().flatten() {
        probe.latest_activity_ts = Some(probe.latest_activity_ts.map_or(ts, |cur| cur.max(ts)));
    }
    // Only fall back to DB file mtime when the DB itself could not be opened read-only and no
    // `.eml` timestamps exist; readable DBs deliberately ignore DB/-wal mtime so MCP audit writes
    // and SQLite checkpoints cannot distort recency.
    if probe.latest_activity_ts.is_none() && probe.db_unreadable_nonempty {
        probe.latest_activity_ts = path_mtime_secs(&dir.join("rustyfox.db"));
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
                        probe.latest_activity_ts = query_db_latest_activity_ts(&conn);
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

fn selection_file_path(local_appdata: &str) -> PathBuf {
    PathBuf::from(local_appdata)
        .join(NEW_DATA_DIR_NAME)
        .join(DATA_DIR_SELECTION_FILENAME)
}

fn read_persisted_selection(local_appdata: &str) -> Option<PersistedDataDirSelection> {
    let path = selection_file_path(local_appdata);
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed: PersistedDataDirSelection = serde_json::from_str(&raw).ok()?;
    if parsed.version != 1 {
        return None;
    }
    Some(parsed)
}

fn write_persisted_selection(
    local_appdata: &str,
    selected: SelectedDataDirKind,
    chosen: &Path,
    alternate: &Path,
) -> std::io::Result<()> {
    let path = selection_file_path(local_appdata);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = PersistedDataDirSelection {
        version: 1,
        selected,
        selected_path: chosen.to_string_lossy().to_string(),
        alternate_path: alternate.to_string_lossy().to_string(),
        decided_at: Utc::now().to_rfc3339(),
        reason: "most_recent_activity".to_string(),
    };
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| std::io::Error::other(format!("serialize selection failed: {e}")))?;
    let tmp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4().simple()));
    {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path)
}

fn format_conflict_warning(
    chosen: &Path,
    alternate: &Path,
    chosen_probe: &DataDirProbe,
    alternate_probe: &DataDirProbe,
    persisted: bool,
) -> String {
    let mode = if persisted {
        "locked persisted selection"
    } else {
        "most-recently-used rule"
    };
    format!(
        "Both RustyFox data directories contain real data. Using {} (messages={}, accounts={}) instead of {} (messages={}, accounts={}) via {mode}. Nothing was deleted, moved, or merged; set RUSTYFOX_DATA_DIR to override.",
        chosen.display(),
        chosen_probe.messages_count,
        chosen_probe.accounts_count,
        alternate.display(),
        alternate_probe.messages_count,
        alternate_probe.accounts_count,
    )
}

/// Shared read-only RustyFox data directory resolver used by Desktop, MCP (`rustyfox-mcp`), and
/// CLI (`rustyfox-cli`).
///
/// Inspection is strictly read-only: this function never creates, modifies, deletes, moves, or
/// merges any file or directory (including `data_dir_selection.json`).
///
/// Resolution rules:
/// 1. Non-empty `RUSTYFOX_DATA_DIR` always wins (`EnvOverride`).
/// 2. If `<local_appdata>/dev.rustyfox.mail/data_dir_selection.json` exists and the recorded
///    target directory still exists on disk, stick to that locked selection (`PersistedChoiceToNew`
///    / `PersistedChoiceToLegacy`) so deleting messages or accounts never causes a sudden jump to
///    the other directory. If the alternate directory still holds real data, `conflict` remains
///    populated so Desktop UI can keep informing the user.
/// 3. Otherwise inspect `%LOCALAPPDATA%\dev.rustyfox.mail` (new) and `%LOCALAPPDATA%\RustyFox` (legacy):
///    - Only legacy has real data -> legacy (`LegacyWithData`).
///    - Legacy is absent or only an empty shell -> new (`DefaultNew` or `RecoveredFromLegacyEmptyShell`).
///    - Both have real data -> pick the directory with the most recent actual user/mailbox activity
///      (`latest_activity_ts` from user tables & `.eml` mtime, excluding `mcp_audit_log` and raw
///      DB mtime), falling back to data richness and then `dev.rustyfox.mail` on ties.
/// 4. If neither `RUSTYFOX_DATA_DIR` nor `LOCALAPPDATA` is set -> `.rustyfox-data`.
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

    // Honor persisted conflict selection as long as the chosen directory still exists on disk.
    if let Some(saved) = read_persisted_selection(local) {
        let (chosen, alternate, source) = match saved.selected {
            SelectedDataDirKind::New => {
                (new_dir.clone(), legacy_dir.clone(), DataDirSource::PersistedChoiceToNew)
            }
            SelectedDataDirKind::Legacy => {
                (legacy_dir.clone(), new_dir.clone(), DataDirSource::PersistedChoiceToLegacy)
            }
        };
        if chosen.is_dir() {
            let chosen_probe = probe_data_dir(&chosen);
            let alternate_probe = probe_data_dir(&alternate);
            let (warning, conflict) = if alternate_probe.has_real_data() {
                let warn = format_conflict_warning(
                    &chosen,
                    &alternate,
                    &chosen_probe,
                    &alternate_probe,
                    true,
                );
                (
                    Some(warn),
                    Some(DataDirConflict {
                        chosen: chosen.clone(),
                        alternate,
                        chosen_probe,
                        alternate_probe,
                        persisted: true,
                    }),
                )
            } else {
                (None, None)
            };
            return DataDirResolution {
                path: chosen,
                source,
                warning,
                conflict,
            };
        }
    }

    let mut new_probe = probe_data_dir(&new_dir);
    let mut legacy_probe = probe_data_dir(&legacy_dir);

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
            enrich_conflict_activity(&new_dir, &mut new_probe);
            enrich_conflict_activity(&legacy_dir, &mut legacy_probe);
            let legacy_key = legacy_probe.recency_key();
            let new_key = new_probe.recency_key();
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
            let warning = format_conflict_warning(
                &chosen,
                &alternate,
                &chosen_probe,
                &alternate_probe,
                false,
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
                    persisted: false,
                }),
            }
        }
    }
}

/// Resolve and (for writable processes such as Desktop or write CLI commands) persist a
/// dual-directory conflict decision to `<local_appdata>/dev.rustyfox.mail/data_dir_selection.json`.
/// Also cleans up a stale selection file if its recorded target directory no longer exists.
///
/// Never call this from read-only standalone `rustyfox-mcp`.
pub fn resolve_and_persist_data_dir_with(
    custom_data_dir: Option<&str>,
    local_appdata: Option<&str>,
) -> DataDirResolution {
    let mut res = resolve_data_dir_with(custom_data_dir, local_appdata);
    let Some(local) = local_appdata.map(str::trim).filter(|s| !s.is_empty()) else {
        return res;
    };
    if custom_data_dir.is_some_and(|s| !s.trim().is_empty()) {
        return res;
    }

    match res.source {
        DataDirSource::ConflictResolvedToNew | DataDirSource::ConflictResolvedToLegacy => {
            if let Some(ref mut conflict) = res.conflict {
                let kind = if res.source == DataDirSource::ConflictResolvedToLegacy {
                    SelectedDataDirKind::Legacy
                } else {
                    SelectedDataDirKind::New
                };
                if write_persisted_selection(local, kind, &conflict.chosen, &conflict.alternate)
                    .is_ok()
                {
                    conflict.persisted = true;
                    res.warning = Some(format_conflict_warning(
                        &conflict.chosen,
                        &conflict.alternate,
                        &conflict.chosen_probe,
                        &conflict.alternate_probe,
                        true,
                    ));
                }
            }
        }
        DataDirSource::DefaultNew
        | DataDirSource::LegacyWithData
        | DataDirSource::RecoveredFromLegacyEmptyShell => {
            // If a stale selection file pointed to a directory that no longer exists, remove only
            // our own selection marker file so recreating an empty folder later cannot resurrect it.
            if let Some(saved) = read_persisted_selection(local) {
                let target = match saved.selected {
                    SelectedDataDirKind::New => PathBuf::from(local).join(NEW_DATA_DIR_NAME),
                    SelectedDataDirKind::Legacy => PathBuf::from(local).join(LEGACY_DATA_DIR_NAME),
                };
                if !target.is_dir() {
                    let _ = std::fs::remove_file(selection_file_path(local));
                }
            }
        }
        _ => {}
    }

    res
}

/// Resolve the default data directory read-only from process environment variables
/// (`RUSTYFOX_DATA_DIR`, `LOCALAPPDATA`). Never creates or writes files.
pub fn resolve_default_data_dir() -> DataDirResolution {
    let custom = std::env::var("RUSTYFOX_DATA_DIR").ok();
    let local = std::env::var("LOCALAPPDATA").ok();
    resolve_data_dir_with(custom.as_deref(), local.as_deref())
}

/// Resolve the default data directory and persist a first-time conflict choice for writable
/// processes (Desktop startup and writable CLI commands).
pub fn resolve_and_persist_default_data_dir() -> DataDirResolution {
    let custom = std::env::var("RUSTYFOX_DATA_DIR").ok();
    let local = std::env::var("LOCALAPPDATA").ok();
    resolve_and_persist_data_dir_with(custom.as_deref(), local.as_deref())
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

    fn seed_account_and_messages_with_ts(
        dir: &Path,
        account_id: &str,
        msg_count: usize,
        date_ts: i64,
        account_created_at: i64,
    ) {
        let _eml = EmlStore::new(dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();
        let acct = Account::new_local_archive(account_id, "Archive");
        store.upsert_account(&acct).unwrap();
        let inbox = store
            .get_or_create_folder(account_id, "INBOX", FolderRole::Inbox)
            .unwrap();
        for idx in 0..msg_count {
            let raw = format!(
                "From: sender{idx}@example.test\r\nTo: user@example.test\r\nSubject: Msg {idx}\r\n\r\nHello {idx}\r\n"
            );
            let mut detail = rustyfox_core::eml::parse_eml_bytes(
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
            detail.header.date_ts = date_ts;
            store.insert_message(&detail).unwrap();
        }
        drop(store);
        // Set deterministic account `created_at` so tests control SQLite user-activity timestamps.
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "UPDATE accounts SET created_at = ?1 WHERE id = ?2",
            rusqlite::params![account_created_at, account_id],
        )
        .unwrap();
    }

    fn seed_account_and_messages(dir: &Path, account_id: &str, msg_count: usize) {
        let now = Utc::now().timestamp() - 120;
        seed_account_and_messages_with_ts(dir, account_id, msg_count, now, now);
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
        assert!(!legacy_dir.join("rustyfox.db-shm").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recovers_automatically_from_accidental_empty_legacy_shell() {
        let root = temp_root("empty_shell");
        let new_dir = root.join(NEW_DATA_DIR_NAME);
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);

        seed_account_and_messages(&new_dir, "acc_real", 4);

        let _eml = EmlStore::new(&legacy_dir).unwrap();
        let shell_db = StorageStore::open_file(&legacy_dir.join("rustyfox.db")).unwrap();
        shell_db
            .record_mcp_audit(&McpAuditRecord {
                ts: Utc::now().timestamp(),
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
        assert!(legacy_dir.join("rustyfox.db").is_file());
        assert!(legacy_dir.join("Mail").is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn both_dirs_old_large_vs_new_small_picks_more_recent_and_ignores_mcp_audit_and_future_spam() {
        let root = temp_root("old_large_new_small");
        let new_dir = root.join(NEW_DATA_DIR_NAME);
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);
        let now = Utc::now().timestamp();

        // Old large legacy mailbox (25 messages from 2023)
        seed_account_and_messages_with_ts(&legacy_dir, "acc_old", 25, 1_700_000_000, 1_700_000_000);
        // Inject a forged future-dated spam message (year 2099) + recent MCP audit row into legacy DB
        {
            let store = StorageStore::open_file(&legacy_dir.join("rustyfox.db")).unwrap();
            let inbox = store
                .get_or_create_folder("acc_old", "INBOX", FolderRole::Inbox)
                .unwrap();
            let mut spam = rustyfox_core::eml::parse_eml_bytes(
                b"From: spam@example.test\r\nSubject: Future\r\n\r\nSpam\r\n",
                rustyfox_core::eml::ParseEmlParams {
                    id: "m_future_spam".into(),
                    account_id: "acc_old",
                    folder_id: &inbox.id,
                    imap_uid: None,
                    eml_rel_path: String::new(),
                    content_sha256: "sha_future_spam".into(),
                    is_read: false,
                    is_starred: false,
                },
            );
            spam.header.date_ts = 4_070_908_800; // 2099-01-01
            store.insert_message(&spam).unwrap();
            store
                .record_mcp_audit(&McpAuditRecord {
                    ts: now,
                    transport: "stdio",
                    tool_name: "list_accounts",
                    account_id: None,
                    args_digest: "fedcba9876543210",
                    allowed: true,
                    outcome: "ok",
                    detail: "",
                })
                .unwrap();
        }

        // Smaller, actively used new mailbox (2 messages from 1 minute ago)
        seed_account_and_messages_with_ts(&new_dir, "acc_new", 2, now - 60, now - 120);

        // Read-only resolution (standalone MCP) chooses new_dir and writes NOTHING
        let ro_res = resolve_data_dir_with(None, root.to_str());
        assert_eq!(ro_res.path, new_dir);
        assert_eq!(ro_res.source, DataDirSource::ConflictResolvedToNew);
        assert!(
            !new_dir.join(DATA_DIR_SELECTION_FILENAME).exists(),
            "read-only resolver must never persist selection file"
        );
        let ro_conflict = ro_res.conflict.expect("conflict details");
        assert!(!ro_conflict.persisted);
        assert_eq!(ro_conflict.chosen, new_dir);
        assert_eq!(ro_conflict.alternate, legacy_dir);

        // Writable resolution (Desktop / write CLI) picks the SAME dir and persists the choice
        let rw_res = resolve_and_persist_data_dir_with(None, root.to_str());
        assert_eq!(rw_res.path, new_dir);
        assert_eq!(rw_res.source, DataDirSource::ConflictResolvedToNew);
        assert!(new_dir.join(DATA_DIR_SELECTION_FILENAME).is_file());
        assert!(rw_res.conflict.as_ref().unwrap().persisted);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn persisted_choice_does_not_jump_after_deleting_messages_or_accounts_and_all_three_agree() {
        let root = temp_root("persisted_no_jump");
        let new_dir = root.join(NEW_DATA_DIR_NAME);
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);
        let now = Utc::now().timestamp();

        seed_account_and_messages_with_ts(&legacy_dir, "acc_old", 15, 1_700_000_000, 1_700_000_000);
        seed_account_and_messages_with_ts(&new_dir, "acc_new", 2, now - 30, now - 60);

        // 1. Desktop resolves & locks choice to new_dir
        let desktop_initial = resolve_and_persist_data_dir_with(None, root.to_str());
        assert_eq!(desktop_initial.path, new_dir);
        assert!(new_dir.join(DATA_DIR_SELECTION_FILENAME).is_file());

        // 2. User deletes ALL messages and the account in new_dir (new_dir is now empty of rows!)
        {
            let conn = Connection::open(new_dir.join("rustyfox.db")).unwrap();
            conn.execute("DELETE FROM messages", []).unwrap();
            conn.execute("DELETE FROM folders", []).unwrap();
            conn.execute("DELETE FROM accounts", []).unwrap();
        }

        // 3. All three programs (Desktop, CLI, standalone MCP) MUST stick to new_dir and NOT jump to legacy_dir
        let desktop_next = resolve_and_persist_data_dir_with(None, root.to_str());
        let mcp_readonly = resolve_data_dir_with(None, root.to_str());
        let cli_readonly = resolve_data_dir_with(None, root.to_str());
        assert_eq!(desktop_next.path, new_dir);
        assert_eq!(mcp_readonly.path, new_dir);
        assert_eq!(cli_readonly.path, new_dir);
        assert_eq!(desktop_next.source, DataDirSource::PersistedChoiceToNew);
        assert_eq!(mcp_readonly.source, DataDirSource::PersistedChoiceToNew);
        // Conflict remains reported while legacy_dir still holds real data
        assert!(desktop_next.conflict.as_ref().is_some_and(|c| c.persisted && c.alternate == legacy_dir));

        // 4. Only if the chosen directory itself is removed from disk does resolution re-evaluate
        std::fs::remove_dir_all(&new_dir).unwrap();
        let after_delete = resolve_data_dir_with(None, root.to_str());
        assert_eq!(after_delete.path, legacy_dir);
        assert_eq!(after_delete.source, DataDirSource::LegacyWithData);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn persisted_choice_to_legacy_stays_locked_until_legacy_dir_removed() {
        let root = temp_root("persisted_legacy");
        let new_dir = root.join(NEW_DATA_DIR_NAME);
        let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);
        let now = Utc::now().timestamp();

        // Legacy is more recently used than new
        seed_account_and_messages_with_ts(&new_dir, "acc_new", 10, 1_700_000_000, 1_700_000_000);
        seed_account_and_messages_with_ts(&legacy_dir, "acc_legacy", 1, now - 10, now - 20);

        let first = resolve_and_persist_data_dir_with(None, root.to_str());
        assert_eq!(first.path, legacy_dir);
        assert_eq!(first.source, DataDirSource::ConflictResolvedToLegacy);

        // Delete all data inside legacy_dir while keeping the directory itself
        {
            let conn = Connection::open(legacy_dir.join("rustyfox.db")).unwrap();
            conn.execute("DELETE FROM messages", []).unwrap();
            conn.execute("DELETE FROM accounts", []).unwrap();
        }

        // Still locked to legacy_dir across read-only and writable callers
        assert_eq!(resolve_data_dir_with(None, root.to_str()).path, legacy_dir);
        assert_eq!(
            resolve_and_persist_data_dir_with(None, root.to_str()).source,
            DataDirSource::PersistedChoiceToLegacy
        );

        // Remove legacy_dir completely -> re-evaluates to new_dir and cleans up stale marker
        std::fs::remove_dir_all(&legacy_dir).unwrap();
        let after = resolve_and_persist_data_dir_with(None, root.to_str());
        assert_eq!(after.path, new_dir);
        assert_eq!(after.source, DataDirSource::DefaultNew);
        assert!(!new_dir.join(DATA_DIR_SELECTION_FILENAME).exists());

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

    #[test]
    fn probe_table_and_column_constants_match_migrated_schema() {
        let root = temp_root("schema_constants_match");
        let db_path = root.join("rustyfox.db");
        let _store = StorageStore::open_file(&db_path).unwrap();
        let conn = Connection::open(&db_path).unwrap();

        for &table in USER_DATA_TABLES {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |r| r.get(0),
                )
                .ok();
            assert!(
                exists.is_some(),
                "USER_DATA_TABLES entry `{table}` does not exist in migrated schema"
            );
        }

        for &(table, col) in ACTIVITY_TIMESTAMP_COLUMNS {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |r| r.get(0),
                )
                .ok();
            assert!(
                exists.is_some(),
                "ACTIVITY_TIMESTAMP_COLUMNS table `{table}` does not exist in migrated schema"
            );
            let mut stmt = conn
                .prepare(&format!("PRAGMA table_info(\"{table}\")"))
                .unwrap();
            let cols: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert!(
                cols.iter().any(|c| c == col),
                "ACTIVITY_TIMESTAMP_COLUMNS column `{table}.{col}` missing; actual columns: {cols:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn encode_sqlite_uri_handles_unicode_spaces_specials_and_unc_and_keeps_probe_readonly() {
        // 1. URI encoding matrix: Chinese, space, #, ?, %, drive path, verbatim path, UNC path
        let cjk_uri = encode_sqlite_uri_path(Path::new(r"C:\Users\测试 用户\a#b?c%d\rustyfox.db"));
        assert!(cjk_uri.starts_with("file:///C:/Users/"), "cjk_uri={cjk_uri}");
        assert!(cjk_uri.contains("%20"), "space must be percent-encoded: {cjk_uri}");
        assert!(cjk_uri.contains("%23"), "# must be percent-encoded: {cjk_uri}");
        assert!(cjk_uri.contains("%3F"), "? must be percent-encoded: {cjk_uri}");
        assert!(cjk_uri.contains("%25"), "% must be percent-encoded: {cjk_uri}");
        assert!(
            cjk_uri.contains("%E6%B5%8B%E8%AF%95"),
            "UTF-8 bytes for 测试 must be percent-encoded cleanly: {cjk_uri}"
        );
        assert!(cjk_uri.is_ascii(), "encoded SQLite URI must be valid ASCII: {cjk_uri}");

        let unc_uri = encode_sqlite_uri_path(Path::new(r"\\fileserver\mail share\测试\rustyfox.db"));
        assert_eq!(
            unc_uri,
            "file:////fileserver/mail%20share/%E6%B5%8B%E8%AF%95/rustyfox.db"
        );
        let verbatim_unc =
            encode_sqlite_uri_path(Path::new(r"\\?\UNC\fileserver\mail share\rustyfox.db"));
        assert_eq!(
            verbatim_unc,
            "file:////fileserver/mail%20share/rustyfox.db"
        );

        // 2. Real read-only probe on a directory containing Chinese, space, `#`, and `%`
        //    must open directly via immutable=1 URI (not fallback) without creating `-shm`/`-wal`.
        let root = temp_root("uri_readonly_cjk");
        let dir = root.join("中文 空格 #hash %25 目录");
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        {
            let _store = StorageStore::open_file(&db_path).unwrap();
        }
        let shm_path = PathBuf::from(format!("{}-shm", db_path.to_string_lossy()));
        let wal_path = PathBuf::from(format!("{}-wal", db_path.to_string_lossy()));
        assert!(!shm_path.exists() && !wal_path.exists());

        let imm_conn = open_db_immutable_readonly(&db_path)
            .expect("immutable=1 URI open itself must succeed on Unicode/#/% path");
        let count: i64 = imm_conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        drop(imm_conn);

        let probe = probe_data_dir(&dir);
        assert!(probe.db_readable, "probe must read DB in Unicode/#/% dir: {probe:?}");
        assert!(
            !shm_path.exists() && !wal_path.exists(),
            "immutable=1 probe must not create sidecars: shm={}, wal={}",
            shm_path.exists(),
            wal_path.exists()
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn open_db_immutable_readonly_supports_windows_unc_path() {
        let root = temp_root("uri_readonly_unc");
        let dir = root.join("中文 #1 %25");
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        {
            let _store = StorageStore::open_file(&db_path).unwrap();
        }
        let shm_path = PathBuf::from(format!("{}-shm", db_path.to_string_lossy()));
        let wal_path = PathBuf::from(format!("{}-wal", db_path.to_string_lossy()));
        assert!(!shm_path.exists() && !wal_path.exists());

        let raw = db_path.to_string_lossy();
        let bytes = raw.as_bytes();
        let unc_path = if bytes.len() >= 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
            let drive = (bytes[0] as char).to_ascii_uppercase();
            PathBuf::from(format!(r"\\127.0.0.1\{drive}$\{}", &raw[3..]))
        } else {
            eprintln!("[skip] temp path is not drive-rooted, skipping live UNC SQLite test: {raw}");
            let _ = std::fs::remove_dir_all(&root);
            return;
        };

        if let Err(err) = std::fs::metadata(&unc_path) {
            eprintln!(
                "[skip] Windows admin share unavailable for live UNC SQLite open ({}): {err}",
                unc_path.display()
            );
            let _ = std::fs::remove_dir_all(&root);
            return;
        }

        let imm_conn = open_db_immutable_readonly(&unc_path).unwrap_or_else(|e| {
            panic!(
                "immutable=1 URI open failed on UNC path {} (uri={}): {e}",
                unc_path.display(),
                encode_sqlite_uri_path(&unc_path)
            )
        });
        let count: i64 = imm_conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        drop(imm_conn);

        // Also verify verbatim UNC `\\?\UNC\127.0.0.1\<drive>$\...` opens via immutable=1 URI.
        let drive = (bytes[0] as char).to_ascii_uppercase();
        let verbatim_unc = PathBuf::from(format!(r"\\?\UNC\127.0.0.1\{drive}$\{}", &raw[3..]));
        let imm_conn2 = open_db_immutable_readonly(&verbatim_unc).unwrap_or_else(|e| {
            panic!(
                "immutable=1 URI open failed on verbatim UNC path {} (uri={}): {e}",
                verbatim_unc.display(),
                encode_sqlite_uri_path(&verbatim_unc)
            )
        });
        let count2: i64 = imm_conn2
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count2, 0);
        drop(imm_conn2);

        assert!(
            !shm_path.exists() && !wal_path.exists(),
            "immutable=1 UNC open must not create sidecars: shm={}, wal={}",
            shm_path.exists(),
            wal_path.exists()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
