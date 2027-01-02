use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags};
use rustyfox_core::{
    mime::decode_mutf7_folder,
    signature::{
        LocalImageResolve, MAX_SIGNATURE_IMAGE_BYTES, decode_signature_html_bytes,
        import_signature_html_with_resolver, parse_local_file_uri_path,
    },
    vcard::{ParsedVcardContact, parse_vcard},
};
use uuid::Uuid;

use super::{
    ClientImportSource, ClientKind, DiscoveredAccountInternal, DiscoveredAccountSummary,
    DiscoveredAddressBookInternal, DiscoveredImapSettings, DiscoveredProfileInternal,
    DiscoveredProfileSummary, DiscoveredSecurityMode, DiscoveryEnvironment, MAX_ADDRESS_BOOK_SQLITE_BYTES,
    MAX_FOLDER_CACHE_BYTES, MAX_INI_BYTES, MAX_MSF_BYTES, MAX_PREFS_JS_BYTES,
    MAX_SIGNATURE_FILE_BYTES, SourceAccountKind, StorageFormatKind, is_forbidden_credential_file,
    is_microsoft_oauth_account, is_unc_or_device_path, read_bounded_jailed_file,
    resolve_jailed_path, verify_profile_dir_not_symlink, verify_user_selected_profile_dir,
};
use crate::mbox::{FolderImportTarget, is_mbox_file_start_line, is_symlink_or_reparse};

const STORE_BERKELEY_MBOX: &str = "@mozilla.org/msgstore/berkeleystore;1";
const STORE_MAILDIR: &str = "@mozilla.org/msgstore/maildirstore;1";
const MAX_FOLDER_DEPTH: usize = 32;

/// Strict Mozilla sidecar extensions that are NEVER mbox mail files.
/// Deliberately excludes user-plausible extensions (`.db`, `.log`, `.txt`, `.dat`, `.json`,
/// `.html`, `.xml`, `.ini`, `.bak`) so folders like `合同.db`, `Project.log`, or `v1.txt`
/// are detected by sibling `.msf` and mbox header inspection instead of silently skipped.
const MOZILLA_SIDECAR_EXTENSIONS: &[&str] = &[
    "msf", "sbd", "mozmsgs", "wdseml", "eml", "sqlite", "sqlite-wal", "sqlite-shm", "mab",
];

/// Exact Mozilla internal metadata/state filenames that are never mail folders.
const MOZILLA_INTERNAL_FILENAMES: &[&str] = &[
    "msgfilterrules.dat",
    "popstate.dat",
    "panacea.dat",
    "foldercache.json",
    "prefs.js",
    "virtualfolders.dat",
    "feeds.rdf",
    "feeditems.rdf",
    "filterlog.html",
    "junklog.html",
    "training.dat",
    "traits.dat",
    "mailviews.dat",
    "localstore.rdf",
    "xulstore.json",
    "session.json",
    "directorytree.json",
];

fn push_unique_warning(warnings: &mut Vec<String>, code: &str) {
    if !warnings.iter().any(|w| w == code) {
        warnings.push(code.to_string());
    }
}

fn is_mozilla_sidecar_file(disk_name: &str, path: &Path) -> bool {
    if MOZILLA_INTERNAL_FILENAMES
        .iter()
        .any(|name| disk_name.eq_ignore_ascii_case(name))
    {
        return true;
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && MOZILLA_SIDECAR_EXTENSIONS
            .iter()
            .any(|skip| ext.eq_ignore_ascii_case(skip))
    {
        return true;
    }
    false
}

pub struct MozillaImportSource;

impl ClientImportSource for MozillaImportSource {
    fn source_id(&self) -> &'static str {
        "mozilla"
    }

    fn discover_profiles(
        &self,
        env: &DiscoveryEnvironment,
        existing_imap_emails: &HashSet<String>,
    ) -> Vec<DiscoveredProfileInternal> {
        let Some(ref appdata) = env.appdata_roaming else {
            return Vec::new();
        };

        let running_procs = env.query_running_processes();
        let mut results = Vec::new();
        let mut seen_canon = HashSet::new();

        // Standard Windows profile locations verified against official docs:
        // - Thunderbird & Betterbird: %APPDATA%\Thunderbird\profiles.ini (Betterbird shares this root
        //   by design per betterbird.eu; we also check %APPDATA%\Betterbird if present).
        // - SeaMonkey: %APPDATA%\Mozilla\SeaMonkey\profiles.ini.
        let candidates: [(PathBuf, ClientKind); 3] = [
            (appdata.join("Thunderbird"), ClientKind::Thunderbird),
            (appdata.join("Betterbird"), ClientKind::Betterbird),
            (
                appdata.join("Mozilla").join("SeaMonkey"),
                ClientKind::SeaMonkey,
            ),
        ];

        for (root_dir, default_kind) in candidates {
            let Ok(root_meta) = std::fs::symlink_metadata(&root_dir) else {
                continue;
            };
            if is_symlink_or_reparse(&root_meta) || !root_meta.is_dir() {
                continue;
            }
            let entries = parse_profiles_root(&root_dir);
            for entry in entries {
                if is_unc_or_device_path(&entry.raw_path) {
                    continue;
                }
                let resolved_dir = if entry.is_relative {
                    match resolve_jailed_path(&root_dir, &entry.raw_path) {
                        Ok(p) => p,
                        Err(_) => continue,
                    }
                } else {
                    match verify_profile_dir_not_symlink(&entry.raw_path) {
                        Ok(p) => p,
                        Err(_) => continue,
                    }
                };

                let canon_key = canonical_identity_key(&resolved_dir);
                if !seen_canon.insert(canon_key.clone()) {
                    continue;
                }

                let client_kind = detect_client_kind_for_profile(&resolved_dir, default_kind);
                if let Some(prof) = inspect_single_mozilla_profile(
                    &resolved_dir,
                    canon_key,
                    client_kind,
                    entry.name,
                    entry.is_default,
                    false,
                    &running_procs,
                    existing_imap_emails,
                ) {
                    results.push(prof);
                }
            }
        }

        results
    }

    fn inspect_directory(
        &self,
        dir: &Path,
        env: &DiscoveryEnvironment,
        existing_imap_emails: &HashSet<String>,
    ) -> Vec<DiscoveredProfileInternal> {
        let Ok(canon_dir) = verify_user_selected_profile_dir(dir) else {
            return Vec::new();
        };
        let running_procs = env.query_running_processes();

        // Case 1: User picked a client root directory containing `profiles.ini` (e.g. a backup
        // of `%APPDATA%\Thunderbird` on an external drive). Manual selection stays strictly
        // jailed within `canon_dir` even for `IsRelative=0` entries.
        let ini_path = canon_dir.join("profiles.ini");
        if std::fs::symlink_metadata(&ini_path)
            .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.is_file())
        {
            let mut results = Vec::new();
            let mut seen = HashSet::new();
            for entry in parse_profiles_root(&canon_dir) {
                if is_unc_or_device_path(&entry.raw_path) {
                    continue;
                }
                let resolved_dir = match resolve_jailed_path(&canon_dir, &entry.raw_path) {
                    Ok(p) => p,
                    Err(_) => continue,
                };
                let canon_key = canonical_identity_key(&resolved_dir);
                if !seen.insert(canon_key.clone()) {
                    continue;
                }
                let client_kind =
                    detect_client_kind_for_profile(&resolved_dir, ClientKind::Thunderbird);
                if let Some(prof) = inspect_single_mozilla_profile(
                    &resolved_dir,
                    canon_key,
                    client_kind,
                    entry.name,
                    entry.is_default,
                    true,
                    &running_procs,
                    existing_imap_emails,
                ) {
                    results.push(prof);
                }
            }
            if !results.is_empty() {
                return results;
            }
        }

        // Case 2: User picked a profile directory directly.
        if !looks_like_mozilla_profile(&canon_dir) {
            return Vec::new();
        }
        let canon_key = canonical_identity_key(&canon_dir);
        let client_kind = detect_client_kind_for_profile(&canon_dir, ClientKind::Thunderbird);
        let fallback_name = canon_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Profile")
            .to_string();
        inspect_single_mozilla_profile(
            &canon_dir,
            canon_key,
            client_kind,
            fallback_name,
            true,
            true,
            &running_procs,
            existing_imap_emails,
        )
        .into_iter()
        .collect()
    }
}

fn looks_like_mozilla_profile(dir: &Path) -> bool {
    let markers = [
        "prefs.js",
        "Mail",
        "ImapMail",
        "abook.sqlite",
        "history.sqlite",
        "abook.mab",
    ];
    markers.iter().any(|m| {
        let p = dir.join(m);
        std::fs::symlink_metadata(&p).is_ok_and(|meta| !is_symlink_or_reparse(&meta))
    })
}

fn canonical_identity_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    #[cfg(windows)]
    {
        stripped.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        stripped.to_string()
    }
}

#[derive(Debug, Clone)]
struct ParsedIniProfile {
    name: String,
    is_relative: bool,
    raw_path: PathBuf,
    is_default: bool,
}

fn parse_profiles_root(root_dir: &Path) -> Vec<ParsedIniProfile> {
    let ini_bytes = match read_bounded_jailed_file(root_dir, &root_dir.join("profiles.ini"), MAX_INI_BYTES) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let ini_text = String::from_utf8_lossy(&ini_bytes);

    let mut install_defaults: HashSet<String> = HashSet::new();
    // Modern Thunderbird / Betterbird also writes `installs.ini` with `[<hash>] Default=<path>`.
    if let Ok(inst_bytes) =
        read_bounded_jailed_file(root_dir, &root_dir.join("installs.ini"), MAX_INI_BYTES)
    {
        let inst_text = String::from_utf8_lossy(&inst_bytes);
        collect_install_defaults(&inst_text, &mut install_defaults);
    }
    collect_install_defaults(&ini_text, &mut install_defaults);

    let mut profiles = Vec::new();
    let mut cur_is_profile = false;
    let mut cur_name: Option<String> = None;
    let mut cur_is_relative = true;
    let mut cur_path: Option<String> = None;
    let mut cur_default = false;

    let flush = |profiles: &mut Vec<ParsedIniProfile>,
                 is_profile: bool,
                 name: &mut Option<String>,
                 is_relative: &mut bool,
                 path: &mut Option<String>,
                 is_default: &mut bool,
                 install_defaults: &HashSet<String>| {
        if is_profile
            && let Some(raw_path_str) = path.take()
            && !raw_path_str.trim().is_empty()
        {
            let norm_str = raw_path_str.trim().replace('/', "\\");
            let match_key = norm_str.to_ascii_lowercase();
            let final_default = *is_default || install_defaults.contains(&match_key);
            let prof_name = name
                .take()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    Path::new(&norm_str)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Default")
                        .to_string()
                });
            profiles.push(ParsedIniProfile {
                name: prof_name,
                is_relative: *is_relative,
                raw_path: PathBuf::from(norm_str),
                is_default: final_default,
            });
        }
        *name = None;
        *is_relative = true;
        *path = None;
        *is_default = false;
    };

    for raw_line in ini_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(
                &mut profiles,
                cur_is_profile,
                &mut cur_name,
                &mut cur_is_relative,
                &mut cur_path,
                &mut cur_default,
                &install_defaults,
            );
            let section = &line[1..line.len() - 1];
            cur_is_profile = section
                .as_bytes()
                .get(..7)
                .is_some_and(|b| b.eq_ignore_ascii_case(b"Profile"))
                && section
                    .as_bytes()
                    .get(7..)
                    .is_some_and(|rest| !rest.is_empty() && rest.iter().all(|b| b.is_ascii_digit()));
            continue;
        }
        if !cur_is_profile {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("Name") {
                cur_name = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("IsRelative") {
                cur_is_relative = val != "0";
            } else if key.eq_ignore_ascii_case("Path") {
                cur_path = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("Default") {
                cur_default = val == "1";
            }
        }
    }
    flush(
        &mut profiles,
        cur_is_profile,
        &mut cur_name,
        &mut cur_is_relative,
        &mut cur_path,
        &mut cur_default,
        &install_defaults,
    );

    profiles
}

fn collect_install_defaults(ini_text: &str, out: &mut HashSet<String>) {
    let mut in_install = false;
    for raw_line in ini_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = &line[1..line.len() - 1];
            in_install = section
                .as_bytes()
                .get(..7)
                .is_some_and(|b| b.eq_ignore_ascii_case(b"Install"));
            continue;
        }
        if in_install
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("Default")
            && !v.trim().is_empty()
        {
            out.insert(v.trim().replace('/', "\\").to_ascii_lowercase());
        }
    }
}

fn detect_client_kind_for_profile(profile_dir: &Path, fallback: ClientKind) -> ClientKind {
    if let Ok(bytes) =
        read_bounded_jailed_file(profile_dir, &profile_dir.join("compatibility.ini"), MAX_INI_BYTES)
    {
        let text = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
        if text.contains("betterbird") {
            return ClientKind::Betterbird;
        }
        if text.contains("seamonkey") {
            return ClientKind::SeaMonkey;
        }
        if text.contains("thunderbird") {
            return ClientKind::Thunderbird;
        }
    }
    fallback
}

/// Detect whether the profile is currently held open by a running Mozilla client.
///
/// Uses a pure read-only open of `parent.lock` (never creates, writes, or acquires a lock).
/// On Windows, Mozilla opens `parent.lock` with `CreateFileW(..., dwShareMode = 0)` in
/// `toolkit/profile/nsProfileLock.cpp`, so a read-only open returns `ERROR_SHARING_VIOLATION` (32)
/// while the profile is actively in use and succeeds (or `NotFound`) when closed.
pub fn is_profile_lock_active(profile_dir: &Path) -> bool {
    let lock_path = profile_dir.join("parent.lock");
    let Ok(meta) = std::fs::symlink_metadata(&lock_path) else {
        return false;
    };
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return false;
    }
    match File::open(&lock_path) {
        Ok(_) => false,
        Err(err) => {
            #[cfg(windows)]
            {
                matches!(err.raw_os_error(), Some(32) | Some(33))
                    || err.kind() == std::io::ErrorKind::PermissionDenied
            }
            #[cfg(not(windows))]
            {
                err.kind() == std::io::ErrorKind::PermissionDenied
            }
        }
    }
}

fn check_client_running(
    profile_dir: &Path,
    client_kind: ClientKind,
    is_manual: bool,
    running_procs: &[String],
) -> (bool, Option<String>) {
    if is_profile_lock_active(profile_dir) {
        return (true, Some("lock_file".to_string()));
    }
    if !is_manual {
        let matched = match client_kind {
            ClientKind::Thunderbird | ClientKind::Betterbird => running_procs
                .iter()
                .any(|p| p == "thunderbird.exe" || p == "betterbird.exe"),
            ClientKind::SeaMonkey => running_procs.iter().any(|p| p == "seamonkey.exe"),
        };
        if matched {
            return (true, Some("process".to_string()));
        }
    }
    (false, None)
}

#[allow(clippy::too_many_arguments)]
fn inspect_single_mozilla_profile(
    profile_dir: &Path,
    profile_identity: String,
    client_kind: ClientKind,
    profile_name: String,
    is_default: bool,
    is_manual: bool,
    running_procs: &[String],
    existing_imap_emails: &HashSet<String>,
) -> Option<DiscoveredProfileInternal> {
    let mut warnings = Vec::new();
    let (client_running, running_reason) =
        check_client_running(profile_dir, client_kind, is_manual, running_procs);

    let prefs = match read_bounded_jailed_file(profile_dir, &profile_dir.join("prefs.js"), MAX_PREFS_JS_BYTES)
    {
        Ok(bytes) => parse_prefs_js(&String::from_utf8_lossy(&bytes)),
        Err(_) => {
            warnings.push("prefs_missing_or_unreadable".to_string());
            PrefsMap::default()
        }
    };

    let folder_cache = load_folder_cache(profile_dir);
    let default_store_contract = prefs
        .get_str("mail.serverDefaultStoreContractID")
        .unwrap_or(STORE_BERKELEY_MBOX)
        .to_string();

    let mut accounts = extract_accounts_from_prefs(
        profile_dir,
        &prefs,
        &default_store_contract,
        &folder_cache,
        existing_imap_emails,
        &mut warnings,
    );

    // Fallback: if prefs.js was missing/corrupted and yielded no accounts, still inspect
    // standard `Mail/Local Folders` if present inside the profile directory.
    if accounts.is_empty() {
        let local_folders_dir = profile_dir.join("Mail").join("Local Folders");
        if let Ok(safe_dir) = resolve_jailed_path(profile_dir, &local_folders_dir)
            && safe_dir.is_dir()
        {
            let (fmt, targets, bytes, unsupported_label) = scan_account_storage(
                profile_dir,
                &safe_dir,
                STORE_BERKELEY_MBOX,
                &folder_cache,
            );
            if !targets.is_empty() || fmt == StorageFormatKind::Unsupported {
                let has_mail = !targets.is_empty();
                accounts.push(DiscoveredAccountInternal {
                    summary: DiscoveredAccountSummary {
                        id: format!("imp_acc_{}", Uuid::new_v4().simple()),
                        source_kind: SourceAccountKind::LocalFolders,
                        display_name: "Local Folders".to_string(),
                        email: None,
                        storage_format: fmt,
                        unsupported_format_label: unsupported_label,
                        folder_count: targets.len(),
                        estimated_bytes: bytes,
                        has_local_mail: has_mail,
                        default_import_mail: has_mail && fmt != StorageFormatKind::Unsupported,
                        external_storage_required: false,
                        external_storage_authorized: false,
                        imap_settings: None,
                    },
                    stable_key: "fallback_local_folders".to_string(),
                    store_contract: STORE_BERKELEY_MBOX.to_string(),
                    folder_targets: targets,
                });
            }
        }
    }

    let (address_books, parsed_contacts, has_unsupported_legacy_contacts) =
        discover_and_read_address_books(profile_dir, &prefs);

    if accounts.is_empty() && parsed_contacts.is_empty() && !has_unsupported_legacy_contacts {
        return None;
    }

    let summary = DiscoveredProfileSummary {
        id: format!("imp_prof_{}", Uuid::new_v4().simple()),
        client_kind,
        profile_name,
        is_default,
        is_manual,
        client_running,
        running_reason,
        accounts: accounts.iter().map(|a| a.summary.clone()).collect(),
        contacts_count: parsed_contacts.len(),
        has_unsupported_legacy_contacts,
        warnings,
    };

    Some(DiscoveredProfileInternal {
        summary,
        profile_dir: profile_dir.to_path_buf(),
        profile_identity,
        accounts,
        address_books,
        parsed_contacts,
    })
}

// ---------------------------------------------------------------------------
// Safe Data-Only `prefs.js` Parser (NEVER executes JavaScript)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PrefValue {
    Str(String),
    Int(i64),
    Bool(bool),
}

#[derive(Debug, Default, Clone)]
pub(crate) struct PrefsMap {
    map: HashMap<String, PrefValue>,
}

impl PrefsMap {
    pub(crate) fn get_str(&self, key: &str) -> Option<&str> {
        match self.map.get(key) {
            Some(PrefValue::Str(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn get_int(&self, key: &str) -> Option<i64> {
        match self.map.get(key) {
            Some(PrefValue::Int(i)) => Some(*i),
            _ => None,
        }
    }

    pub(crate) fn get_bool(&self, key: &str) -> Option<bool> {
        match self.map.get(key) {
            Some(PrefValue::Bool(b)) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }
}

/// Pure lexical data parser for Mozilla `prefs.js`.
/// Supports `user_pref`, `pref`, `sticky_pref`, `/* ... */` and `// ...` comments,
/// escaped ASCII/hex/Unicode/UTF-16 surrogate pairs, and skips corrupted lines gracefully.
pub(crate) fn parse_prefs_js(input: &str) -> PrefsMap {
    let mut out = PrefsMap::default();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        skip_ws_and_comments(bytes, &mut i);
        if i >= len {
            break;
        }
        // Match call identifier (`user_pref`, `pref`, `sticky_pref`) on ASCII bytes only.
        let ident_start = i;
        while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let ident = &bytes[ident_start..i];
        if !matches!(ident, b"user_pref" | b"pref" | b"sticky_pref") {
            skip_to_next_statement(bytes, &mut i);
            continue;
        }
        skip_ws_and_comments(bytes, &mut i);
        if i >= len || bytes[i] != b'(' {
            skip_to_next_statement(bytes, &mut i);
            continue;
        }
        i += 1;
        skip_ws_and_comments(bytes, &mut i);
        let Some(key) = parse_js_string(input, &mut i) else {
            skip_to_next_statement(bytes, &mut i);
            continue;
        };
        skip_ws_and_comments(bytes, &mut i);
        if i >= len || bytes[i] != b',' {
            skip_to_next_statement(bytes, &mut i);
            continue;
        }
        i += 1;
        skip_ws_and_comments(bytes, &mut i);
        let Some(val) = parse_js_value(input, &mut i) else {
            skip_to_next_statement(bytes, &mut i);
            continue;
        };
        skip_ws_and_comments(bytes, &mut i);
        if i < len && bytes[i] == b')' {
            i += 1;
            skip_ws_and_comments(bytes, &mut i);
            if i < len && bytes[i] == b';' {
                i += 1;
            }
            out.map.insert(key, val);
        } else {
            skip_to_next_statement(bytes, &mut i);
        }
    }
    out
}

fn skip_ws_and_comments(bytes: &[u8], i: &mut usize) {
    let len = bytes.len();
    loop {
        while *i < len && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if *i + 1 < len && bytes[*i] == b'/' && bytes[*i + 1] == b'/' {
            *i += 2;
            while *i < len && bytes[*i] != b'\n' {
                *i += 1;
            }
            continue;
        }
        if *i + 1 < len && bytes[*i] == b'/' && bytes[*i + 1] == b'*' {
            *i += 2;
            while *i + 1 < len && !(bytes[*i] == b'*' && bytes[*i + 1] == b'/') {
                *i += 1;
            }
            if *i + 1 < len {
                *i += 2;
            } else {
                *i = len;
            }
            continue;
        }
        break;
    }
}

fn skip_to_next_statement(bytes: &[u8], i: &mut usize) {
    let len = bytes.len();
    while *i < len && bytes[*i] != b';' && bytes[*i] != b'\n' {
        *i += 1;
    }
    if *i < len {
        *i += 1;
    }
}

fn parse_ascii_hex_u32(bytes: &[u8], start: usize, count: usize) -> Option<u32> {
    let slice = bytes.get(start..start.checked_add(count)?)?;
    let mut val = 0u32;
    for &b in slice {
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'f' => (b - b'a' + 10) as u32,
            b'A'..=b'F' => (b - b'A' + 10) as u32,
            _ => return None,
        };
        val = (val << 4) | digit;
    }
    Some(val)
}

fn parse_js_value(input: &str, i: &mut usize) -> Option<PrefValue> {
    let bytes = input.as_bytes();
    let &first = bytes.get(*i)?;
    match first {
        b'"' | b'\'' => parse_js_string(input, i).map(PrefValue::Str),
        b't' if bytes.get(*i..)?.starts_with(b"true") => {
            *i += 4;
            Some(PrefValue::Bool(true))
        }
        b'f' if bytes.get(*i..)?.starts_with(b"false") => {
            *i += 5;
            Some(PrefValue::Bool(false))
        }
        b'-' | b'0'..=b'9' => {
            let start = *i;
            if bytes[*i] == b'-' {
                *i += 1;
            }
            let digits_start = *i;
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                *i += 1;
            }
            if *i == digits_start {
                return None;
            }
            std::str::from_utf8(bytes.get(start..*i)?)
                .ok()?
                .parse::<i64>()
                .ok()
                .map(PrefValue::Int)
        }
        _ => None,
    }
}

fn parse_js_string(input: &str, i: &mut usize) -> Option<String> {
    let bytes = input.as_bytes();
    let &quote = bytes.get(*i)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    *i += 1;

    let mut out = String::new();
    let mut pending_high_surrogate: Option<u16> = None;

    let flush_surrogate = |out: &mut String, pending: &mut Option<u16>| {
        if pending.take().is_some() {
            out.push('\u{FFFD}');
        }
    };

    while let Some(&b) = bytes.get(*i) {
        if b == quote {
            *i += 1;
            flush_surrogate(&mut out, &mut pending_high_surrogate);
            return Some(out);
        }
        if b == b'\n' || b == b'\r' {
            // Unterminated string literal on malformed line
            return None;
        }
        if b == b'\\' {
            *i += 1;
            let esc_ch = input.get(*i..)?.chars().next()?;
            *i += esc_ch.len_utf8();
            match esc_ch {
                '\\' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\\');
                }
                '"' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('"');
                }
                '\'' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\'');
                }
                'n' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\n');
                }
                'r' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\r');
                }
                't' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\t');
                }
                'b' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\u{0008}');
                }
                'f' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push('\u{000C}');
                }
                'x' => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    let v = parse_ascii_hex_u32(bytes, *i, 2)?;
                    out.push(char::from_u32(v).unwrap_or('\u{FFFD}'));
                    *i += 2;
                }
                'u' => {
                    let unit = parse_ascii_hex_u32(bytes, *i, 4)? as u16;
                    *i += 4;
                    if let Some(high) = pending_high_surrogate.take() {
                        if (0xDC00..=0xDFFF).contains(&unit) {
                            let cp = 0x10000
                                + (((high as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        } else {
                            out.push('\u{FFFD}');
                            if (0xD800..=0xDBFF).contains(&unit) {
                                pending_high_surrogate = Some(unit);
                            } else {
                                out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}'));
                            }
                        }
                    } else if (0xD800..=0xDBFF).contains(&unit) {
                        pending_high_surrogate = Some(unit);
                    } else if (0xDC00..=0xDFFF).contains(&unit) {
                        out.push('\u{FFFD}');
                    } else {
                        out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}'));
                    }
                }
                '\r' => {
                    // Line continuation `\` + `\r\n`
                    if bytes.get(*i) == Some(&b'\n') {
                        *i += 1;
                    }
                }
                '\n' => {}
                other => {
                    flush_surrogate(&mut out, &mut pending_high_surrogate);
                    out.push(other);
                }
            }
        } else {
            flush_surrogate(&mut out, &mut pending_high_surrogate);
            let ch = input.get(*i..)?.chars().next()?;
            out.push(ch);
            *i += ch.len_utf8();
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Account / Server / Identity / Signature Extraction
// ---------------------------------------------------------------------------

fn extract_accounts_from_prefs(
    profile_dir: &Path,
    prefs: &PrefsMap,
    default_store_contract: &str,
    folder_cache: &FolderNameCache,
    existing_imap_emails: &HashSet<String>,
    warnings: &mut Vec<String>,
) -> Vec<DiscoveredAccountInternal> {
    let mut account_keys: Vec<String> = prefs
        .get_str("mail.accountmanager.accounts")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    // Also pick up any `mail.account.<k>.server` entries in case `accounts` list was truncated.
    let mut extra_acct_keys: Vec<String> = prefs
        .keys()
        .filter_map(|k| {
            let rest = k.strip_prefix("mail.account.")?;
            let acct = rest.strip_suffix(".server")?;
            if !acct.is_empty() && !acct.contains('.') {
                Some(acct.to_string())
            } else {
                None
            }
        })
        .collect();
    extra_acct_keys.sort();
    for k in extra_acct_keys {
        if !account_keys.contains(&k) {
            account_keys.push(k);
        }
    }

    let local_folders_server = prefs
        .get_str("mail.accountmanager.localfoldersserver")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let default_smtp_key = prefs
        .get_str("mail.smtp.defaultserver")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut seen_servers: HashSet<String> = HashSet::new();
    let mut server_entries: Vec<(String, Option<String>)> = Vec::new();
    for acct_key in account_keys {
        let Some(srv) = prefs
            .get_str(&format!("mail.account.{acct_key}.server"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen_servers.insert(srv.to_string()) {
            continue;
        }
        let primary_id = prefs
            .get_str(&format!("mail.account.{acct_key}.identities"))
            .and_then(|ids| ids.split(',').map(str::trim).find(|s| !s.is_empty()))
            .map(str::to_string);
        server_entries.push((srv.to_string(), primary_id));
    }

    if let Some(ref lf_srv) = local_folders_server
        && seen_servers.insert(lf_srv.clone())
    {
        server_entries.push((lf_srv.clone(), None));
    }

    let mut out = Vec::new();
    for (srv_key, primary_id) in server_entries {
        let srv_type = prefs
            .get_str(&format!("mail.server.{srv_key}.type"))
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        let source_kind = match srv_type.as_str() {
            "none" => SourceAccountKind::LocalFolders,
            "pop3" => SourceAccountKind::Pop3,
            "imap" => SourceAccountKind::Imap,
            "" if local_folders_server.as_deref() == Some(srv_key.as_str()) => {
                SourceAccountKind::LocalFolders
            }
            // Skip news (nntp), RSS feeds, chat (im), etc.
            _ => continue,
        };

        let hostname = prefs
            .get_str(&format!("mail.server.{srv_key}.realhostname"))
            .filter(|s| !s.trim().is_empty())
            .or_else(|| prefs.get_str(&format!("mail.server.{srv_key}.hostname")))
            .unwrap_or("")
            .trim()
            .to_string();

        let username = prefs
            .get_str(&format!("mail.server.{srv_key}.realuserName"))
            .filter(|s| !s.trim().is_empty())
            .or_else(|| prefs.get_str(&format!("mail.server.{srv_key}.userName")))
            .unwrap_or("")
            .trim()
            .to_string();

        let id_email = primary_id
            .as_deref()
            .and_then(|id| prefs.get_str(&format!("mail.identity.{id}.useremail")))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let id_fullname = primary_id
            .as_deref()
            .and_then(|id| prefs.get_str(&format!("mail.identity.{id}.fullName")))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let server_display_name = prefs
            .get_str(&format!("mail.server.{srv_key}.name"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| id_email.clone())
            .unwrap_or_else(|| match source_kind {
                SourceAccountKind::LocalFolders => "Local Folders".to_string(),
                _ => {
                    if !hostname.is_empty() {
                        hostname.clone()
                    } else {
                        srv_key.clone()
                    }
                }
            });

        let store_contract = prefs
            .get_str(&format!("mail.server.{srv_key}.storeContractID"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_store_contract);

        let storage_lookup = resolve_server_storage_dir(
            profile_dir,
            prefs,
            &srv_key,
            source_kind,
            &hostname,
            warnings,
        );
        let external_storage_required = matches!(storage_lookup, StorageDirLookup::OutsideProfile);

        let (storage_format, folder_targets, estimated_bytes, unsupported_label) =
            match &storage_lookup {
                StorageDirLookup::Found(sdir) => {
                    scan_account_storage(profile_dir, sdir, store_contract, folder_cache)
                }
                StorageDirLookup::OutsideProfile | StorageDirLookup::Missing => {
                    if !is_known_store_contract(store_contract) {
                        (
                            StorageFormatKind::Unsupported,
                            Vec::new(),
                            0,
                            Some(store_contract.to_string()),
                        )
                    } else {
                        (StorageFormatKind::Mbox, Vec::new(), 0, None)
                    }
                }
            };

        let imap_settings = if source_kind == SourceAccountKind::Imap {
            let email = id_email
                .clone()
                .or_else(|| username.contains('@').then(|| username.clone()))
                .unwrap_or_default();

            let imap_sec = map_mozilla_socket_type(
                prefs.get_int(&format!("mail.server.{srv_key}.socketType")),
            );
            let imap_port = prefs
                .get_int(&format!("mail.server.{srv_key}.port"))
                .and_then(|p| u16::try_from(p).ok())
                .filter(|&p| p > 0)
                .unwrap_or(match imap_sec {
                    DiscoveredSecurityMode::ImplicitTls => 993,
                    _ => 143,
                });
            let imap_auth_oauth =
                prefs.get_int(&format!("mail.server.{srv_key}.authMethod")) == Some(10);

            let smtp_key = primary_id
                .as_deref()
                .and_then(|id| prefs.get_str(&format!("mail.identity.{id}.smtpServer")))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| default_smtp_key.clone());

            let (smtp_host, smtp_port, smtp_sec, smtp_auth_oauth, raw_smtp_user) =
                if let Some(ref sk) = smtp_key {
                    let shost = prefs
                        .get_str(&format!("mail.smtpserver.{sk}.hostname"))
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let ssec = map_mozilla_socket_type(
                        prefs.get_int(&format!("mail.smtpserver.{sk}.try_ssl")),
                    );
                    let sport = prefs
                        .get_int(&format!("mail.smtpserver.{sk}.port"))
                        .and_then(|p| u16::try_from(p).ok())
                        .filter(|&p| p > 0)
                        .unwrap_or(match ssec {
                            DiscoveredSecurityMode::ImplicitTls => 465,
                            _ => 587,
                        });
                    let soauth =
                        prefs.get_int(&format!("mail.smtpserver.{sk}.authMethod")) == Some(10);
                    let suser = prefs
                        .get_str(&format!("mail.smtpserver.{sk}.username"))
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    (shost, sport, ssec, soauth, suser)
                } else {
                    (
                        String::new(),
                        465,
                        DiscoveredSecurityMode::ImplicitTls,
                        false,
                        String::new(),
                    )
                };

            let (sig_text, sig_html, external_signature_skipped) = primary_id
                .as_deref()
                .map(|id| extract_identity_signature(profile_dir, prefs, id, warnings))
                .unwrap_or_default();

            let already = !email.is_empty()
                && existing_imap_emails.contains(&email.trim().to_ascii_lowercase());
            let requires_oauth_unsupported =
                is_microsoft_oauth_account(&email, &hostname, &smtp_host);
            let needs_tls_choice = imap_sec.needs_tls_choice()
                || (!smtp_host.is_empty() && smtp_sec.needs_tls_choice());

            let effective_username = if !username.is_empty() {
                username.clone()
            } else {
                email.clone()
            };
            let smtp_username = if !raw_smtp_user.is_empty()
                && !raw_smtp_user.eq_ignore_ascii_case(&effective_username)
            {
                Some(raw_smtp_user)
            } else {
                None
            };
            let effective_display = id_fullname
                .clone()
                .unwrap_or_else(|| server_display_name.clone());

            if !email.is_empty() || !hostname.is_empty() {
                Some(DiscoveredImapSettings {
                    email,
                    display_name: effective_display,
                    username: effective_username,
                    smtp_username,
                    imap_host: hostname.clone(),
                    imap_port,
                    imap_security: imap_sec,
                    smtp_host,
                    smtp_port,
                    smtp_security: smtp_sec,
                    imap_auth_oauth,
                    smtp_auth_oauth,
                    requires_oauth_unsupported,
                    needs_tls_choice,
                    signature_text: sig_text,
                    signature_html: sig_html,
                    external_signature_skipped,
                    already_in_rustyfox: already,
                })
            } else {
                None
            }
        } else {
            None
        };

        let has_local_mail = !folder_targets.is_empty();
        // Local folders and POP3 local mail are checked by default; IMAP offline caches are
        // unchecked by default (and only imported as isolated LocalArchive if explicitly checked).
        let default_import_mail = matches!(
            source_kind,
            SourceAccountKind::LocalFolders | SourceAccountKind::Pop3
        ) && has_local_mail
            && storage_format != StorageFormatKind::Unsupported;

        // Keep accounts whose mail lives outside the profile so the user can explicitly grant
        // access to that folder via the OS directory picker instead of silently dropping them.
        if source_kind != SourceAccountKind::Imap
            && !has_local_mail
            && !external_storage_required
            && storage_format != StorageFormatKind::Unsupported
        {
            continue;
        }

        // Use the immutable Mozilla server key (e.g. `server1`) so renaming the account or later
        // authorizing an external directory never changes the archive account ID.
        let stable_key = srv_key.clone();

        out.push(DiscoveredAccountInternal {
            summary: DiscoveredAccountSummary {
                id: format!("imp_acc_{}", Uuid::new_v4().simple()),
                source_kind,
                display_name: server_display_name,
                email: id_email,
                storage_format,
                unsupported_format_label: unsupported_label,
                folder_count: folder_targets.len(),
                estimated_bytes,
                has_local_mail,
                default_import_mail,
                external_storage_required,
                external_storage_authorized: false,
                imap_settings,
            },
            stable_key,
            store_contract: store_contract.to_string(),
            folder_targets,
        });
    }

    out
}

/// Mozilla `nsMsgSocketType` (`MailNewsTypes2.idl` in comm-central):
/// 0 = plain, 1 = trySTARTTLS (deprecated), 2 = alwaysSTARTTLS, 3 = SSL/TLS.
/// When absent in `prefs.js`, Mozilla's default is 0 (plain) — we never silently upgrade it!
fn map_mozilla_socket_type(raw: Option<i64>) -> DiscoveredSecurityMode {
    match raw.unwrap_or(0) {
        3 => DiscoveredSecurityMode::ImplicitTls,
        2 => DiscoveredSecurityMode::StartTls,
        1 => DiscoveredSecurityMode::TryStartTls,
        _ => DiscoveredSecurityMode::Plaintext,
    }
}

enum StorageDirLookup {
    Found(PathBuf),
    OutsideProfile,
    Missing,
}

fn resolve_server_storage_dir(
    profile_dir: &Path,
    prefs: &PrefsMap,
    srv_key: &str,
    source_kind: SourceAccountKind,
    hostname: &str,
    warnings: &mut Vec<String>,
) -> StorageDirLookup {
    let mut saw_outside = false;

    // 1. Prefer `directory-rel` (`[ProfD]Mail/...`) so copied/portable profiles resolve reliably.
    if let Some(rel_raw) = prefs.get_str(&format!("mail.server.{srv_key}.directory-rel")) {
        match resolve_mozilla_rel_path(profile_dir, rel_raw) {
            Ok(dir) if dir.is_dir() => return StorageDirLookup::Found(dir),
            Err(reason)
                if reason.contains("outside")
                    || reason.contains("symlink")
                    || reason.contains("escapes") =>
            {
                saw_outside = true;
            }
            _ => {}
        }
    }

    // 2. Fallback to `directory` (absolute path), strictly jailed within `profile_dir`.
    if let Some(abs_raw) = prefs.get_str(&format!("mail.server.{srv_key}.directory"))
        && !abs_raw.trim().is_empty()
    {
        match resolve_jailed_path(profile_dir, Path::new(abs_raw.trim())) {
            Ok(dir) if dir.is_dir() => return StorageDirLookup::Found(dir),
            Err(reason)
                if reason.contains("outside")
                    || reason.contains("symlink")
                    || reason.contains("escapes") =>
            {
                saw_outside = true;
            }
            _ => {}
        }
    }

    if saw_outside {
        push_unique_warning(warnings, "blocked_unsafe_storage_path");
        return StorageDirLookup::OutsideProfile;
    }

    // 3. Fallback to standard directory inside profile when prefs omitted directory keys.
    let default_rel = match source_kind {
        SourceAccountKind::LocalFolders => PathBuf::from("Mail").join("Local Folders"),
        SourceAccountKind::Pop3 if !hostname.is_empty() => PathBuf::from("Mail").join(hostname),
        SourceAccountKind::Imap if !hostname.is_empty() => PathBuf::from("ImapMail").join(hostname),
        _ => return StorageDirLookup::Missing,
    };
    match resolve_jailed_path(profile_dir, &default_rel) {
        Ok(p) if p.is_dir() => StorageDirLookup::Found(p),
        _ => StorageDirLookup::Missing,
    }
}

fn resolve_mozilla_rel_path(profile_dir: &Path, raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("[ProfD]")
        .ok_or_else(|| "unsupported relative token".to_string())?;
    let rel = rest.trim_start_matches(['/', '\\']);
    if rel.is_empty() {
        return Err("empty relative path".to_string());
    }
    let normalized = rel.replace('/', "\\");
    let candidate = Path::new(&normalized);
    if candidate.is_absolute() || candidate.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("path escapes profile boundary".to_string());
    }
    resolve_jailed_path(profile_dir, candidate)
}

fn resolve_profile_signature_image(
    profile_dir: &Path,
    base_dir: &Path,
    raw_src: &str,
) -> LocalImageResolve {
    let trimmed = raw_src.trim();
    if trimmed.is_empty() || trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return LocalImageResolve::BlockedPath;
    }

    let candidate_path: PathBuf = if trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"file://"))
    {
        let Some(local_str) = parse_local_file_uri_path(trimmed) else {
            return LocalImageResolve::BlockedPath;
        };
        PathBuf::from(local_str)
    } else {
        let without_query = trimmed.split(['?', '#']).next().unwrap_or("");
        let decoded = rustyfox_core::html::percent_decode_cid(without_query);
        let rel = PathBuf::from(decoded.replace('/', "\\"));
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir))
        {
            return LocalImageResolve::BlockedPath;
        }
        base_dir.join(rel)
    };

    match resolve_jailed_path(profile_dir, &candidate_path) {
        Ok(safe_path) => {
            match read_bounded_jailed_file(profile_dir, &safe_path, MAX_SIGNATURE_IMAGE_BYTES as u64)
            {
                Ok(bytes) => LocalImageResolve::Bytes(bytes),
                Err(msg) if msg.contains("size limit") => LocalImageResolve::TooLarge,
                Err(_) => LocalImageResolve::Missing,
            }
        }
        Err(msg) if msg.contains("missing") => LocalImageResolve::Missing,
        Err(_) => LocalImageResolve::BlockedPath,
    }
}

fn extract_identity_signature(
    profile_dir: &Path,
    prefs: &PrefsMap,
    id_key: &str,
    warnings: &mut Vec<String>,
) -> (String, Option<String>, bool) {
    let attach_file = prefs
        .get_bool(&format!("mail.identity.{id_key}.attach_signature"))
        .unwrap_or(false);
    let mut external_signature_skipped = false;

    if attach_file {
        let sig_path = prefs
            .get_str(&format!("mail.identity.{id_key}.sig_file-rel"))
            .and_then(|raw| match resolve_mozilla_rel_path(profile_dir, raw) {
                Ok(p) => Some(p),
                Err(_) => {
                    external_signature_skipped = true;
                    push_unique_warning(warnings, "blocked_unsafe_signature_path");
                    None
                }
            })
            .or_else(|| {
                prefs
                    .get_str(&format!("mail.identity.{id_key}.sig_file"))
                    .and_then(|raw| match resolve_jailed_path(profile_dir, Path::new(raw.trim())) {
                        Ok(p) => Some(p),
                        Err(_) => {
                            external_signature_skipped = true;
                            push_unique_warning(warnings, "blocked_unsafe_signature_path");
                            None
                        }
                    })
            });

        if let Some(sp) = sig_path
            && let Ok(bytes) = read_bounded_jailed_file(profile_dir, &sp, MAX_SIGNATURE_FILE_BYTES)
        {
            let content = decode_signature_html_bytes(&bytes).trim().to_string();
            if !content.is_empty() {
                let is_html = sp
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
                if is_html {
                    let base_dir = sp.parent().unwrap_or(profile_dir);
                    let res = import_signature_html_with_resolver(&content, |src| {
                        resolve_profile_signature_image(profile_dir, base_dir, src)
                    });
                    for w in &res.warnings {
                        if w == "blocked_unsafe_image_path" {
                            push_unique_warning(warnings, "blocked_unsafe_signature_path");
                        }
                    }
                    let opt_html = (!res.html_body.trim().is_empty()).then_some(res.html_body);
                    return (res.text_body, opt_html, false);
                }
                return (content, None, false);
            }
        }
    }

    if let Some(raw_sig) = prefs.get_str(&format!("mail.identity.{id_key}.htmlSigText")) {
        let trimmed = raw_sig.trim();
        if !trimmed.is_empty() {
            let is_html = prefs
                .get_bool(&format!("mail.identity.{id_key}.htmlSigFormat"))
                .unwrap_or(false);
            if is_html {
                let res = import_signature_html_with_resolver(trimmed, |src| {
                    resolve_profile_signature_image(profile_dir, profile_dir, src)
                });
                for w in &res.warnings {
                    if w == "blocked_unsafe_image_path" {
                        push_unique_warning(warnings, "blocked_unsafe_signature_path");
                    }
                }
                let opt_html = (!res.html_body.trim().is_empty()).then_some(res.html_body);
                return (res.text_body, opt_html, external_signature_skipped);
            }
            return (trimmed.to_string(), None, external_signature_skipped);
        }
    }

    (String::new(), None, external_signature_skipped)
}

// ---------------------------------------------------------------------------
// Storage Format Detection & Folder Name Restoration
// ---------------------------------------------------------------------------

fn is_known_store_contract(contract_id: &str) -> bool {
    contract_id.is_empty()
        || contract_id.eq_ignore_ascii_case(STORE_BERKELEY_MBOX)
        || contract_id.eq_ignore_ascii_case(STORE_MAILDIR)
}

/// Scan a user-authorized external mail storage directory for one account.
/// Jails all `.msf` and folder reads strictly to `authorized_dir` while reusing `folderCache.json`
/// from `profile_dir` when available.
pub(crate) fn scan_authorized_external_account_dir(
    profile_dir: &Path,
    authorized_dir: &Path,
    store_contract: &str,
) -> (StorageFormatKind, Vec<FolderImportTarget>, u64, Option<String>) {
    let folder_cache = load_folder_cache(profile_dir);
    scan_account_storage(authorized_dir, authorized_dir, store_contract, &folder_cache)
}

fn scan_account_storage(
    jail_root: &Path,
    account_dir: &Path,
    store_contract: &str,
    folder_cache: &FolderNameCache,
) -> (StorageFormatKind, Vec<FolderImportTarget>, u64, Option<String>) {
    if !is_known_store_contract(store_contract) {
        return (
            StorageFormatKind::Unsupported,
            Vec::new(),
            0,
            Some(store_contract.to_string()),
        );
    }

    let prefer_maildir = store_contract.eq_ignore_ascii_case(STORE_MAILDIR);
    let mut mbox_targets = Vec::new();
    let mut mbox_bytes = 0u64;
    let mut maildir_targets = Vec::new();
    let mut maildir_bytes = 0u64;

    if prefer_maildir {
        collect_maildir_folders(
            jail_root,
            account_dir,
            "",
            0,
            folder_cache,
            &mut maildir_targets,
            &mut maildir_bytes,
        );
        return (StorageFormatKind::Maildir, maildir_targets, maildir_bytes, None);
    }

    collect_mbox_folders(
        jail_root,
        account_dir,
        "",
        0,
        folder_cache,
        &mut mbox_targets,
        &mut mbox_bytes,
    );
    if !mbox_targets.is_empty() {
        return (StorageFormatKind::Mbox, mbox_targets, mbox_bytes, None);
    }

    // Check if the directory actually contains Maildir folders (e.g., when prefs.js was missing).
    collect_maildir_folders(
        jail_root,
        account_dir,
        "",
        0,
        folder_cache,
        &mut maildir_targets,
        &mut maildir_bytes,
    );
    if !maildir_targets.is_empty() {
        return (StorageFormatKind::Maildir, maildir_targets, maildir_bytes, None);
    }

    (StorageFormatKind::Mbox, Vec::new(), 0, None)
}

#[allow(clippy::too_many_arguments)]
fn collect_mbox_folders(
    jail_root: &Path,
    dir: &Path,
    prefix: &str,
    depth: usize,
    folder_cache: &FolderNameCache,
    out: &mut Vec<FolderImportTarget>,
    total_bytes: &mut u64,
) {
    if depth > MAX_FOLDER_DEPTH {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read_dir.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_symlink_or_reparse(&meta) {
            continue;
        }
        let disk_name = entry.file_name().to_string_lossy().to_string();
        if is_forbidden_credential_file(&disk_name) {
            continue;
        }
        if meta.is_dir() {
            if let Some(base_disk_name) = disk_name.strip_suffix(".sbd") {
                let display_seg =
                    resolve_folder_display_name(jail_root, dir, base_disk_name, folder_cache);
                let next_prefix = if prefix.is_empty() {
                    display_seg
                } else {
                    format!("{prefix}/{display_seg}")
                };
                collect_mbox_folders(
                    jail_root,
                    &path,
                    &next_prefix,
                    depth + 1,
                    folder_cache,
                    out,
                    total_bytes,
                );
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        if is_mozilla_sidecar_file(&disk_name, &path) {
            continue;
        }
        if meta.len() == 0 {
            continue;
        }

        let msf_path = dir.join(format!("{disk_name}.msf"));
        let has_sibling_msf = std::fs::symlink_metadata(&msf_path)
            .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.is_file());

        let mut first_line = Vec::new();
        let read_res = File::open(&path).and_then(|f| {
            let mut rdr = BufReader::new(f.take(1024));
            rdr.read_until(b'\n', &mut first_line).map(|_| ())
        });

        let display_seg = resolve_folder_display_name(jail_root, dir, &disk_name, folder_cache);
        let folder_path = if prefix.is_empty() {
            display_seg
        } else {
            format!("{prefix}/{display_seg}")
        };

        match read_res {
            Ok(()) if is_mbox_file_start_line(&first_line) => {
                *total_bytes = total_bytes.saturating_add(meta.len());
                out.push(FolderImportTarget {
                    path,
                    folder_path,
                    is_maildir: false,
                    corrupted_reason: None,
                });
            }
            Ok(()) if has_sibling_msf => {
                // Non-empty file backed by a `.msf` summary that does NOT begin with a valid
                // `From ` mbox envelope: surface as a failed folder instead of silently skipping.
                out.push(FolderImportTarget {
                    path,
                    folder_path,
                    is_maildir: false,
                    corrupted_reason: Some("invalid_mbox_header".to_string()),
                });
            }
            Err(_) if has_sibling_msf => {
                // Unreadable folder backed by `.msf`: let streaming import report the open error.
                *total_bytes = total_bytes.saturating_add(meta.len());
                out.push(FolderImportTarget {
                    path,
                    folder_path,
                    is_maildir: false,
                    corrupted_reason: None,
                });
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_maildir_folders(
    profile_dir: &Path,
    dir: &Path,
    prefix: &str,
    depth: usize,
    folder_cache: &FolderNameCache,
    out: &mut Vec<FolderImportTarget>,
    total_bytes: &mut u64,
) {
    if depth > MAX_FOLDER_DEPTH {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read_dir.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_symlink_or_reparse(&meta) || !meta.is_dir() {
            continue;
        }
        let disk_name = entry.file_name().to_string_lossy().to_string();
        if let Some(base_disk_name) = disk_name.strip_suffix(".sbd") {
            let display_seg =
                resolve_folder_display_name(profile_dir, dir, base_disk_name, folder_cache);
            let next_prefix = if prefix.is_empty() {
                display_seg
            } else {
                format!("{prefix}/{display_seg}")
            };
            collect_maildir_folders(
                profile_dir,
                &path,
                &next_prefix,
                depth + 1,
                folder_cache,
                out,
                total_bytes,
            );
            continue;
        }

        // Mozilla Maildir folder directory contains `cur/` (and optionally `tmp/` / `new/`).
        let cur_dir = path.join("cur");
        let is_maildir = std::fs::symlink_metadata(&cur_dir)
            .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.is_dir());
        if !is_maildir {
            continue;
        }

        let folder_bytes = sum_maildir_message_bytes(&path);
        if folder_bytes == 0 {
            continue;
        }
        let display_seg = resolve_folder_display_name(profile_dir, dir, &disk_name, folder_cache);
        let folder_path = if prefix.is_empty() {
            display_seg
        } else {
            format!("{prefix}/{display_seg}")
        };
        *total_bytes = total_bytes.saturating_add(folder_bytes);
        out.push(FolderImportTarget {
            path,
            folder_path,
            is_maildir: true,
            corrupted_reason: None,
        });
    }
}

fn sum_maildir_message_bytes(maildir_dir: &Path) -> u64 {
    let mut sum = 0u64;
    for sub in ["cur", "new"] {
        let sub_dir = maildir_dir.join(sub);
        let Ok(sub_meta) = std::fs::symlink_metadata(&sub_dir) else {
            continue;
        };
        if is_symlink_or_reparse(&sub_meta) || !sub_meta.is_dir() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&sub_dir) else {
            continue;
        };
        for entry in rd.filter_map(Result::ok) {
            if let Ok(m) = std::fs::symlink_metadata(entry.path())
                && !is_symlink_or_reparse(&m)
                && m.is_file()
            {
                sum = sum.saturating_add(m.len());
            }
        }
    }
    sum
}

// ---------------------------------------------------------------------------
// Folder Display Name Restoration (`folderCache.json` + `.msf` Mork + MUTF-7)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct FolderNameCache {
    /// Normalized relative path from `Mail/` or `ImapMail/` (e.g. `mail/local folders/abc12345.msf`) -> folderName
    by_rel_msf: HashMap<String, String>,
}

fn load_folder_cache(profile_dir: &Path) -> FolderNameCache {
    let mut cache = FolderNameCache::default();
    let Ok(bytes) = read_bounded_jailed_file(
        profile_dir,
        &profile_dir.join("folderCache.json"),
        MAX_FOLDER_CACHE_BYTES,
    ) else {
        return cache;
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return cache;
    };
    let Some(obj) = json.as_object() else {
        return cache;
    };
    for (raw_key, val) in obj {
        let Some(name) = val
            .get("folderName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if let Some(norm) = normalize_folder_cache_key(raw_key) {
            cache.by_rel_msf.insert(norm, name.to_string());
        }
    }
    cache
}

fn normalize_folder_cache_key(raw_key: &str) -> Option<String> {
    let lower = raw_key.trim().replace('\\', "/").to_lowercase();
    for marker in ["/mail/", "/imapmail/", "[profd]/mail/", "[profd]/imapmail/"] {
        if let Some(idx) = lower.rfind(marker) {
            let start = if marker.starts_with("[profd]/") {
                idx + "[profd]/".len()
            } else {
                idx + 1
            };
            return Some(lower[start..].to_string());
        }
    }
    if lower.starts_with("mail/") || lower.starts_with("imapmail/") {
        return Some(lower);
    }
    None
}

fn resolve_folder_display_name(
    profile_dir: &Path,
    parent_dir: &Path,
    disk_name: &str,
    folder_cache: &FolderNameCache,
) -> String {
    let msf_path = parent_dir.join(format!("{disk_name}.msf"));

    // 1. Try `folderCache.json` by relative path from profile dir.
    if let Ok(rel) = msf_path.strip_prefix(profile_dir) {
        let rel_key = rel.to_string_lossy().replace('\\', "/").to_lowercase();
        if let Some(name) = folder_cache.by_rel_msf.get(&rel_key) {
            return sanitize_display_folder_segment(name, disk_name);
        }
    }

    // 2. Try sibling `.msf` Mork file (`folderName` property).
    if let Ok(msf_bytes) = read_bounded_jailed_file(profile_dir, &msf_path, MAX_MSF_BYTES)
        && let Some(mork_name) = extract_mork_folder_name(&msf_bytes)
    {
        return sanitize_display_folder_segment(&mork_name, disk_name);
    }

    // 3. Try IMAP Modified UTF-7 decoding when `&...-` is present.
    if disk_name.contains('&') && disk_name.contains('-') {
        let decoded = decode_mutf7_folder(disk_name);
        if decoded != disk_name && !decoded.trim().is_empty() {
            return sanitize_display_folder_segment(&decoded, disk_name);
        }
    }

    // 4. Fallback to exact disk filename (never drop a folder).
    disk_name.to_string()
}

fn sanitize_display_folder_segment(candidate: &str, fallback: &str) -> String {
    let cleaned = candidate
        .trim()
        .replace(['/', '\\', '\0'], "_")
        .trim()
        .to_string();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

/// Bounded Mork `.msf` extractor for Mozilla's `folderName` property.
///
/// Mozilla stores column dictionary entries like `(80=folderName)` and value atoms like
/// `(8A=$E9$A1$B9$E7$9B$AE)` or literal cell values `(^80=中文文件夹)` / `(^80^8A)`.
pub(crate) fn extract_mork_folder_name(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut col_dict: HashMap<String, String> = HashMap::new();
    let mut val_dict: HashMap<String, String> = HashMap::new();

    // Scan `< ... >` dictionaries for column IDs (`a=c`) and value atoms.
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let mut folder_name_col_id: Option<String> = None;
    let mut found_name: Option<String> = None;

    while i < chars.len() {
        if chars[i] == '<' {
            let start = i + 1;
            let mut depth = 1usize;
            i += 1;
            while i < chars.len() && depth > 0 {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '<' {
                    depth += 1;
                } else if chars[i] == '>' {
                    depth -= 1;
                }
                i += 1;
            }
            let end = if depth == 0 { i.saturating_sub(1) } else { i };
            let dict_slice: String = chars
                .get(start..end)
                .map(|s| s.iter().collect())
                .unwrap_or_default();
            let is_col_dict = dict_slice.contains("(a=c)");
            for (k, v) in parse_mork_pairs(&dict_slice) {
                if is_col_dict {
                    if v == "folderName" {
                        folder_name_col_id = Some(k.clone());
                    }
                    col_dict.insert(k, v);
                } else {
                    val_dict.insert(k, v);
                }
            }
            continue;
        }
        if chars[i] == '(' {
            let start = i + 1;
            i += 1;
            let mut buf = String::new();
            while i < chars.len() && chars[i] != ')' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    buf.push(chars[i]);
                    buf.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                buf.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            let _ = start;
            if let Some(ref col_id) = folder_name_col_id {
                let prefix_lit = format!("^{col_id}=");
                let prefix_ref = format!("^{col_id}^");
                if let Some(raw_val) = buf.strip_prefix(&prefix_lit) {
                    let decoded = decode_mork_value(raw_val);
                    if !decoded.trim().is_empty() {
                        found_name = Some(decoded);
                    }
                } else if let Some(atom_id) = buf.strip_prefix(&prefix_ref)
                    && let Some(atom_val) = val_dict.get(atom_id.trim())
                {
                    let decoded = decode_mork_value(atom_val);
                    if !decoded.trim().is_empty() {
                        found_name = Some(decoded);
                    }
                }
            }
            continue;
        }
        i += 1;
    }

    let _ = col_dict;
    found_name
}

fn parse_mork_pairs(slice: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let chars: Vec<char> = slice.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '(' {
            i += 1;
            let mut buf = String::new();
            while i < chars.len() && chars[i] != ')' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    buf.push(chars[i]);
                    buf.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                buf.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            if let Some((k, v)) = buf.split_once('=') {
                pairs.push((k.trim().to_string(), v.to_string()));
            }
        } else {
            i += 1;
        }
    }
    pairs
}

fn decode_mork_value(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut decoded_bytes = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(val) = u8::from_str_radix(hex_str, 16)
            {
                decoded_bytes.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'\\' && i + 1 < bytes.len() {
            decoded_bytes.push(bytes[i + 1]);
            i += 2;
            continue;
        }
        decoded_bytes.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&decoded_bytes).into_owned()
}

// ---------------------------------------------------------------------------
// Read-Only SQLite Address Book Reader (via temporary copy for WAL safety)
// ---------------------------------------------------------------------------

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn discover_and_read_address_books(
    profile_dir: &Path,
    prefs: &PrefsMap,
) -> (Vec<DiscoveredAddressBookInternal>, Vec<ParsedVcardContact>, bool) {
    let mut book_files: Vec<(String, String)> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();

    // 1. Collect configured local SQLite address books from `prefs.js` (`ldap_2.servers.*.filename`).
    let mut server_ids: Vec<String> = prefs
        .keys()
        .filter_map(|k| {
            let rest = k.strip_prefix("ldap_2.servers.")?;
            let id = rest.strip_suffix(".filename")?;
            if !id.is_empty() && !id.contains('.') {
                Some(id.to_string())
            } else {
                None
            }
        })
        .collect();
    server_ids.sort();

    for sid in server_ids {
        let Some(fname) = prefs.get_str(&format!("ldap_2.servers.{sid}.filename")) else {
            continue;
        };
        let clean_name = fname.trim();
        if !clean_name.to_ascii_lowercase().ends_with(".sqlite")
            || clean_name.contains(['/', '\\'])
            || is_forbidden_credential_file(clean_name)
        {
            continue;
        }
        if seen_files.insert(clean_name.to_ascii_lowercase()) {
            let desc = prefs
                .get_str(&format!("ldap_2.servers.{sid}.description"))
                .unwrap_or("")
                .trim()
                .to_string();
            let group = if sid.eq_ignore_ascii_case("pab") || sid.eq_ignore_ascii_case("history") {
                String::new()
            } else {
                desc
            };
            book_files.push((clean_name.to_string(), group));
        }
    }

    // 2. Also include standard `abook.sqlite`, `history.sqlite`, and `abook-*.sqlite` files.
    for std_name in ["abook.sqlite", "history.sqlite"] {
        if seen_files.insert(std_name.to_string()) {
            book_files.push((std_name.to_string(), String::new()));
        }
    }
    if let Ok(rd) = std::fs::read_dir(profile_dir) {
        let mut extras: Vec<String> = rd
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let lower = name.to_ascii_lowercase();
                if lower.starts_with("abook-") && lower.ends_with(".sqlite") {
                    Some(name)
                } else {
                    None
                }
            })
            .collect();
        extras.sort();
        for name in extras {
            if seen_files.insert(name.to_ascii_lowercase()) {
                book_files.push((name, String::new()));
            }
        }
    }

    let mut books = Vec::new();
    let mut contacts = Vec::new();
    for (fname, group_name) in book_files {
        let candidate = profile_dir.join(&fname);
        let Ok(safe_path) = resolve_jailed_path(profile_dir, &candidate) else {
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(&safe_path) else {
            continue;
        };
        if is_symlink_or_reparse(&meta)
            || !meta.is_file()
            || meta.len() == 0
            || meta.len() > MAX_ADDRESS_BOOK_SQLITE_BYTES
        {
            continue;
        }
        if let Ok(parsed) = read_mozilla_address_book_sqlite(profile_dir, &safe_path, &group_name) {
            books.push(DiscoveredAddressBookInternal {
                path: safe_path,
                group_name: group_name.clone(),
            });
            contacts.extend(parsed);
        }
    }

    // Check for legacy `.mab` Mork address books (e.g. older SeaMonkey) when no sqlite books exist.
    let has_legacy_mab = books.is_empty()
        && ["abook.mab", "history.mab"].iter().any(|name| {
            let p = profile_dir.join(name);
            std::fs::symlink_metadata(&p)
                .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.is_file() && m.len() > 0)
        });

    (books, contacts, has_legacy_mab)
}

fn read_mozilla_address_book_sqlite(
    profile_dir: &Path,
    db_path: &Path,
    group_name: &str,
) -> Result<Vec<ParsedVcardContact>, String> {
    // Copy the SQLite file (plus any matching `-wal` / `-shm`) into a private temp directory so
    // we NEVER lock, write, or alter the source profile directory even when WAL is present.
    let tmp_dir = std::env::temp_dir().join(format!("rustyfox-ab-{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).map_err(|_| "failed to create temp dir".to_string())?;
    let _guard = TempDirGuard(tmp_dir.clone());

    let tmp_db = tmp_dir.join("abook.sqlite");
    std::fs::copy(db_path, &tmp_db).map_err(|_| "failed to copy sqlite".to_string())?;

    let mut has_wal = false;
    for suffix in ["-wal", "-shm"] {
        let mut sidecar_os = db_path.as_os_str().to_os_string();
        sidecar_os.push(suffix);
        let sidecar = PathBuf::from(sidecar_os);
        if let Ok(safe_sidecar) = resolve_jailed_path(profile_dir, &sidecar)
            && let Ok(meta) = std::fs::symlink_metadata(&safe_sidecar)
            && !is_symlink_or_reparse(&meta)
            && meta.is_file()
            && meta.len() <= MAX_ADDRESS_BOOK_SQLITE_BYTES
        {
            let tmp_sidecar = tmp_dir.join(format!("abook.sqlite{suffix}"));
            if std::fs::copy(&safe_sidecar, &tmp_sidecar).is_ok() && suffix == "-wal" {
                has_wal = true;
            }
        }
    }

    // Open temp copy read-only; if WAL recovery is needed on the temp copy, open read-write on
    // the temp copy only (the source file is never touched).
    let conn = if has_wal {
        Connection::open_with_flags(&tmp_db, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .or_else(|_| Connection::open_with_flags(&tmp_db, OpenFlags::SQLITE_OPEN_READ_ONLY))
    } else {
        Connection::open_with_flags(&tmp_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }
    .map_err(|_| "failed to open sqlite copy".to_string())?;

    let has_properties: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'properties' LIMIT 1",
            [],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if !has_properties {
        return Ok(Vec::new());
    }

    let mut stmt = conn
        .prepare("SELECT card, name, value FROM properties")
        .map_err(|_| "failed to query properties".to_string())?;
    let mut rows = stmt
        .query([])
        .map_err(|_| "failed to read properties".to_string())?;

    let mut cards: HashMap<String, HashMap<String, String>> = HashMap::new();
    while let Ok(Some(row)) = rows.next() {
        let Ok(card) = row.get::<_, String>(0) else {
            continue;
        };
        let Ok(name) = row.get::<_, String>(1) else {
            continue;
        };
        let value = match row.get_ref(2) {
            Ok(rusqlite::types::ValueRef::Text(b)) => String::from_utf8_lossy(b).into_owned(),
            Ok(rusqlite::types::ValueRef::Integer(n)) => n.to_string(),
            Ok(rusqlite::types::ValueRef::Real(f)) => f.to_string(),
            _ => continue,
        };
        if !value.trim().is_empty() {
            cards.entry(card).or_default().insert(name, value);
        }
    }

    let mut out = Vec::new();
    let mut card_keys: Vec<String> = cards.keys().cloned().collect();
    card_keys.sort();

    for card_id in card_keys {
        let props = &cards[&card_id];

        // Thunderbird 102+ stores authoritative card data in `properties.name = '_vCard'`
        // (see comm-central `mailnews/addrbook/modules/SQLiteDirectory.sys.mjs`,
        // `AddrBookCard.sys.mjs`, and `VCardProperties.sys.mjs`), where phones, notes, job
        // titles, and 3rd+ emails may reside exclusively without mirrored legacy EAV rows.
        let vcard_contacts = props
            .get("_vCard")
            .map(|raw| parse_vcard(raw.as_bytes()))
            .unwrap_or_default();

        let mut emails: Vec<String> = Vec::new();
        let mut seen_emails: HashSet<String> = HashSet::new();
        for key in ["PrimaryEmail", "SecondEmail"] {
            if let Some(raw) = props.get(key) {
                let norm = raw.trim().to_ascii_lowercase();
                if norm.contains('@')
                    && !norm.contains(char::is_whitespace)
                    && seen_emails.insert(norm.clone())
                {
                    emails.push(norm);
                }
            }
        }
        for vc in &vcard_contacts {
            let norm = vc.email.trim().to_ascii_lowercase();
            if norm.contains('@')
                && !norm.contains(char::is_whitespace)
                && seen_emails.insert(norm.clone())
            {
                emails.push(norm);
            }
        }
        if emails.is_empty() {
            continue;
        }

        let display_name = props
            .get("DisplayName")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let first = props.get("FirstName").map(|s| s.trim()).unwrap_or("");
                let last = props.get("LastName").map(|s| s.trim()).unwrap_or("");
                let joined = match (first.is_empty(), last.is_empty()) {
                    (false, false) => format!("{first} {last}"),
                    (false, true) => first.to_string(),
                    (true, false) => last.to_string(),
                    (true, true) => String::new(),
                };
                (!joined.is_empty()).then_some(joined)
            })
            .or_else(|| {
                props
                    .get("NickName")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                vcard_contacts
                    .iter()
                    .find_map(|vc| (!vc.display_name.trim().is_empty()).then(|| vc.display_name.trim().to_string()))
            })
            .unwrap_or_default();

        let mut note_parts: Vec<String> = Vec::new();
        let mut seen_notes: HashSet<String> = HashSet::new();
        let mut push_note = |part: String| {
            let trimmed = part.trim();
            if !trimmed.is_empty() && seen_notes.insert(trimmed.to_ascii_lowercase()) {
                note_parts.push(trimmed.to_string());
            }
        };

        for (label, key) in [
            ("Company", "Company"),
            ("Department", "Department"),
            ("Title", "JobTitle"),
            ("Phone", "WorkPhone"),
            ("Mobile", "CellularNumber"),
        ] {
            if let Some(val) = props.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                push_note(format!("{label}: {val}"));
            }
        }
        if let Some(notes) = props.get("Notes").map(|s| s.trim()).filter(|s| !s.is_empty()) {
            push_note(notes.to_string());
        }
        if let Some(vc_first) = vcard_contacts.first() {
            for seg in vc_first.notes.split(" | ") {
                push_note(seg.to_string());
            }
        }
        let combined_notes = note_parts.join(" | ");

        for email in emails {
            out.push(ParsedVcardContact {
                display_name: display_name.clone(),
                email,
                group_name: group_name.to_string(),
                notes: combined_notes.clone(),
            });
        }
    }

    Ok(out)
}
