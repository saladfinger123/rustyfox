use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use rustyfox_core::{
    model::AccountKind,
    presets::lookup_preset_by_email,
    vcard::ParsedVcardContact,
};
use serde::{Deserialize, Serialize};

use crate::{
    EmlStore, StorageError, StorageStore,
    eml_store::hex_sha256,
    mbox::{
        DedupScope, FailedFolderImport, FailedMessageItem, FolderImportTarget, ImportOptions,
        classify_fatal_storage_error, import_folder_targets_controlled, is_symlink_or_reparse,
    },
};

pub mod mozilla;

#[cfg(test)]
mod tests;

/// Maximum bytes allowed when reading non-mbox config/metadata files from external client profiles.
pub(crate) const MAX_INI_BYTES: u64 = 2 * 1024 * 1024;
pub(crate) const MAX_PREFS_JS_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_FOLDER_CACHE_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_MSF_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const MAX_SIGNATURE_FILE_BYTES: u64 = 256 * 1024;
pub(crate) const MAX_ADDRESS_BOOK_SQLITE_BYTES: u64 = 64 * 1024 * 1024;

/// Safety margin added on top of estimated source bytes when verifying destination disk space:
/// 1.0x for `.eml` copies + 0.25x for SQLite WAL & FTS5 trigram index + 32 MiB floor cushion.
pub const DISK_INDEX_OVERHEAD_NUMERATOR: u64 = 125;
pub const DISK_INDEX_OVERHEAD_DENOMINATOR: u64 = 100;
pub const DISK_MIN_CUSHION_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Thunderbird,
    Betterbird,
    SeaMonkey,
}

impl ClientKind {
    pub fn stable_key(self) -> &'static str {
        match self {
            Self::Thunderbird => "thunderbird",
            Self::Betterbird => "betterbird",
            Self::SeaMonkey => "seamonkey",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Thunderbird => "Thunderbird",
            Self::Betterbird => "Betterbird",
            Self::SeaMonkey => "SeaMonkey",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SourceAccountKind {
    LocalFolders,
    Pop3,
    Imap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum StorageFormatKind {
    Mbox,
    Maildir,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveredSecurityMode {
    ImplicitTls,
    StartTls,
    Plaintext,
    TryStartTls,
}

impl DiscoveredSecurityMode {
    pub fn needs_tls_choice(self) -> bool {
        matches!(self, Self::Plaintext | Self::TryStartTls)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DiscoveredImapSettings {
    pub email: String,
    pub display_name: String,
    pub username: String,
    pub smtp_username: Option<String>,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_security: DiscoveredSecurityMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: DiscoveredSecurityMode,
    pub imap_auth_oauth: bool,
    pub smtp_auth_oauth: bool,
    pub requires_oauth_unsupported: bool,
    pub needs_tls_choice: bool,
    pub signature_text: String,
    pub signature_html: Option<String>,
    pub external_signature_skipped: bool,
    pub already_in_rustyfox: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DiscoveredAccountSummary {
    pub id: String,
    pub source_kind: SourceAccountKind,
    pub display_name: String,
    pub email: Option<String>,
    pub storage_format: StorageFormatKind,
    pub unsupported_format_label: Option<String>,
    pub folder_count: usize,
    pub estimated_bytes: u64,
    pub has_local_mail: bool,
    pub default_import_mail: bool,
    pub external_storage_required: bool,
    pub external_storage_authorized: bool,
    pub imap_settings: Option<DiscoveredImapSettings>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DiscoveredProfileSummary {
    pub id: String,
    pub client_kind: ClientKind,
    pub profile_name: String,
    pub is_default: bool,
    pub is_manual: bool,
    pub client_running: bool,
    pub running_reason: Option<String>,
    pub accounts: Vec<DiscoveredAccountSummary>,
    pub contacts_count: usize,
    pub has_unsupported_legacy_contacts: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DiskSpaceCheck {
    pub estimated_source_bytes: u64,
    pub required_bytes: u64,
    pub available_bytes: u64,
    pub sufficient: bool,
    pub shortfall_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ClientImportSelection {
    pub profile_id: String,
    pub import_mail_account_ids: Vec<String>,
    pub import_contacts: bool,
    pub extract_imap_account_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ClientImportProgress {
    pub phase: String,
    pub current_account: String,
    pub current_folder: String,
    pub folders_touched: usize,
    pub imported_messages: usize,
    pub skipped_duplicates: usize,
    pub skipped_expunged: usize,
    pub failed_folders: usize,
    pub failed_messages: usize,
    pub contacts_added: usize,
    pub contacts_merged: usize,
    pub done: bool,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PendingAccountSetup {
    pub source_client: ClientKind,
    pub email: String,
    pub display_name: String,
    pub username: String,
    pub smtp_username: Option<String>,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_security: DiscoveredSecurityMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: DiscoveredSecurityMode,
    pub imap_auth_oauth: bool,
    pub smtp_auth_oauth: bool,
    pub requires_oauth_unsupported: bool,
    pub needs_tls_choice: bool,
    pub signature_text: String,
    pub signature_html: Option<String>,
    pub external_signature_skipped: bool,
    pub already_in_rustyfox: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ImportedArchiveResult {
    pub archive_account_id: String,
    pub archive_name: String,
    pub folders_touched: usize,
    pub imported: usize,
    pub skipped_duplicates: usize,
    pub skipped_expunged: usize,
    pub failed_messages_count: usize,
    pub failed_messages: Vec<FailedMessageItem>,
    pub failed_folders: Vec<FailedFolderImport>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ClientImportResult {
    pub cancelled: bool,
    pub fatal_error: Option<String>,
    pub imported_messages: usize,
    pub skipped_duplicates: usize,
    pub skipped_expunged: usize,
    pub folders_touched: usize,
    pub failed_folders: Vec<FailedFolderImport>,
    pub failed_messages: Vec<FailedMessageItem>,
    pub failed_messages_count: usize,
    pub archives: Vec<ImportedArchiveResult>,
    pub contacts_added: usize,
    pub contacts_merged: usize,
    pub contacts_skipped: usize,
    pub pending_accounts: Vec<PendingAccountSetup>,
    pub already_added_emails: Vec<String>,
    pub unsupported_oauth_emails: Vec<String>,
}

/// Internal representation holding backend-only filesystem paths. Never serialized to frontend.
#[derive(Debug, Clone)]
pub struct DiscoveredAccountInternal {
    pub summary: DiscoveredAccountSummary,
    pub stable_key: String,
    pub store_contract: String,
    pub folder_targets: Vec<FolderImportTarget>,
}

#[derive(Debug, Clone)]
pub struct DiscoveredAddressBookInternal {
    pub path: PathBuf,
    pub group_name: String,
}

#[derive(Debug, Clone)]
pub struct DiscoveredProfileInternal {
    pub summary: DiscoveredProfileSummary,
    pub profile_dir: PathBuf,
    pub profile_identity: String,
    pub accounts: Vec<DiscoveredAccountInternal>,
    pub address_books: Vec<DiscoveredAddressBookInternal>,
    pub parsed_contacts: Vec<ParsedVcardContact>,
}

/// Injectable environment for client discovery and disk-space probing.
///
/// Production code calls [`DiscoveryEnvironment::from_system`], which respects the local process
/// environment variable `RUSTYFOX_IMPORT_SCAN_ROOT` (never controllable by web content or IPC
/// arguments) so manual QA and automated tests stay strictly isolated from real user profiles.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryEnvironment {
    pub appdata_roaming: Option<PathBuf>,
    pub running_processes_override: Option<Vec<String>>,
    pub available_disk_bytes_override: Option<u64>,
}

impl DiscoveryEnvironment {
    pub fn from_system() -> Self {
        let appdata_roaming = match std::env::var("RUSTYFOX_IMPORT_SCAN_ROOT") {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty()
                    || trimmed.eq_ignore_ascii_case("none")
                    || trimmed == "0"
                {
                    None
                } else {
                    Some(PathBuf::from(trimmed))
                }
            }
            Err(_) => std::env::var_os("APPDATA").map(PathBuf::from),
        };

        let running_processes_override =
            std::env::var("RUSTYFOX_IMPORT_PROCESS_OVERRIDE").ok().map(|raw| {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                    Vec::new()
                } else {
                    trimmed
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect()
                }
            });

        Self {
            appdata_roaming,
            running_processes_override,
            available_disk_bytes_override: None,
        }
    }

    pub fn with_roots(appdata_roaming: PathBuf) -> Self {
        Self {
            appdata_roaming: Some(appdata_roaming),
            running_processes_override: Some(Vec::new()),
            available_disk_bytes_override: None,
        }
    }

    pub fn with_running_processes(mut self, procs: Vec<String>) -> Self {
        self.running_processes_override =
            Some(procs.into_iter().map(|p| p.to_ascii_lowercase()).collect());
        self
    }

    pub fn with_available_disk_bytes(mut self, bytes: u64) -> Self {
        self.available_disk_bytes_override = Some(bytes);
        self
    }

    pub fn query_running_processes(&self) -> Vec<String> {
        if let Some(ref injected) = self.running_processes_override {
            return injected.clone();
        }
        detect_running_windows_processes()
    }

    pub fn query_available_disk_bytes(&self, target_dir: &Path) -> Result<u64, StorageError> {
        if let Some(injected) = self.available_disk_bytes_override {
            return Ok(injected);
        }
        available_space_for_path(target_dir)
    }
}

/// Source-family abstraction so additional open-source clients (e.g. Claws Mail, Sylpheed) can be
/// added cleanly alongside Mozilla-family clients without changing orchestration or UI contracts.
pub trait ClientImportSource: Send + Sync {
    fn source_id(&self) -> &'static str;

    fn discover_profiles(
        &self,
        env: &DiscoveryEnvironment,
        existing_imap_emails: &HashSet<String>,
    ) -> Vec<DiscoveredProfileInternal>;

    fn inspect_directory(
        &self,
        dir: &Path,
        env: &DiscoveryEnvironment,
        existing_imap_emails: &HashSet<String>,
    ) -> Vec<DiscoveredProfileInternal>;
}

pub fn builtin_sources() -> Vec<Box<dyn ClientImportSource>> {
    vec![Box::new(mozilla::MozillaImportSource)]
}

pub fn discover_clients(
    env: &DiscoveryEnvironment,
    existing_imap_emails: &HashSet<String>,
) -> Vec<DiscoveredProfileInternal> {
    let mut out = Vec::new();
    let mut seen_identities = HashSet::new();
    for source in builtin_sources() {
        for prof in source.discover_profiles(env, existing_imap_emails) {
            if seen_identities.insert(prof.profile_identity.clone()) {
                out.push(prof);
            }
        }
    }
    out
}

pub fn inspect_manual_profile_dir(
    dir: &Path,
    env: &DiscoveryEnvironment,
    existing_imap_emails: &HashSet<String>,
) -> Vec<DiscoveredProfileInternal> {
    let mut out = Vec::new();
    let mut seen_identities = HashSet::new();
    for source in builtin_sources() {
        for prof in source.inspect_directory(dir, env, existing_imap_emails) {
            if seen_identities.insert(prof.profile_identity.clone()) {
                out.push(prof);
            }
        }
    }
    out
}

pub fn collect_existing_imap_emails(store: &StorageStore) -> Result<HashSet<String>, StorageError> {
    let accounts = store.list_accounts()?;
    Ok(accounts
        .into_iter()
        .filter(|a| a.kind == AccountKind::Imap)
        .map(|a| a.email.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect())
}

pub fn estimate_required_disk_bytes(estimated_source_bytes: u64) -> u64 {
    if estimated_source_bytes == 0 {
        return 0;
    }
    let scaled = estimated_source_bytes
        .saturating_mul(DISK_INDEX_OVERHEAD_NUMERATOR)
        / DISK_INDEX_OVERHEAD_DENOMINATOR;
    scaled.saturating_add(DISK_MIN_CUSHION_BYTES)
}

pub fn check_disk_space_for_selection(
    profile: &DiscoveredProfileInternal,
    selected_mail_account_ids: &[String],
    data_dir: &Path,
    env: &DiscoveryEnvironment,
) -> Result<DiskSpaceCheck, StorageError> {
    let selected_set: HashSet<&str> = selected_mail_account_ids.iter().map(String::as_str).collect();
    let mut estimated_source_bytes = 0u64;
    for acct in &profile.accounts {
        if selected_set.contains(acct.summary.id.as_str())
            && acct.summary.storage_format != StorageFormatKind::Unsupported
        {
            estimated_source_bytes =
                estimated_source_bytes.saturating_add(acct.summary.estimated_bytes);
        }
    }
    let required_bytes = estimate_required_disk_bytes(estimated_source_bytes);
    let available_bytes = env.query_available_disk_bytes(data_dir)?;
    let sufficient = available_bytes >= required_bytes;
    let shortfall_bytes = required_bytes.saturating_sub(available_bytes);
    Ok(DiskSpaceCheck {
        estimated_source_bytes,
        required_bytes,
        available_bytes,
        sufficient,
        shortfall_bytes,
    })
}

/// Stable, display-name-independent archive account ID derived solely from client kind,
/// profile identity, and the account's immutable stable key (e.g. `server1`).
/// Renaming the account in the source client or switching RustyFox's UI language will never
/// change this ID, so repeat imports always land in the same local archive.
pub fn stable_archive_account_id(
    client_kind: ClientKind,
    profile_identity: &str,
    account_stable_key: &str,
) -> String {
    let material = format!(
        "{}\0{}\0{}",
        client_kind.stable_key(),
        profile_identity,
        account_stable_key
    );
    let hash = hex_sha256(material.as_bytes());
    format!("archive_imp_{}", &hash[..16])
}

/// Authorize a user-selected external directory (chosen via OS folder picker) for a single
/// account whose mail storage resides outside the profile directory. Rejects symlinks/junctions
/// and updates only that account's folder targets and size estimate.
pub fn authorize_external_account_dir(
    profile: &mut DiscoveredProfileInternal,
    account_id: &str,
    approved_dir: &Path,
) -> Result<DiscoveredProfileSummary, StorageError> {
    let safe_dir = verify_user_selected_profile_dir(approved_dir)
        .map_err(|reason| StorageError::InvalidInput(format!("unsafe_external_dir:{reason}")))?;

    let acct_idx = profile
        .accounts
        .iter()
        .position(|a| a.summary.id == account_id)
        .ok_or_else(|| StorageError::InvalidInput(format!("unknown account id: {account_id}")))?;

    let store_contract = profile.accounts[acct_idx].store_contract.clone();
    let (fmt, targets, estimated_bytes, unsupported_label) =
        mozilla::scan_authorized_external_account_dir(&profile.profile_dir, &safe_dir, &store_contract);

    let acct = &mut profile.accounts[acct_idx];
    let has_local_mail = !targets.is_empty();
    acct.folder_targets = targets;
    acct.summary.storage_format = fmt;
    acct.summary.unsupported_format_label = unsupported_label;
    acct.summary.folder_count = acct.folder_targets.len();
    acct.summary.estimated_bytes = estimated_bytes;
    acct.summary.has_local_mail = has_local_mail;
    acct.summary.external_storage_authorized = true;
    acct.summary.default_import_mail = matches!(
        acct.summary.source_kind,
        SourceAccountKind::LocalFolders | SourceAccountKind::Pop3
    ) && has_local_mail
        && fmt != StorageFormatKind::Unsupported;

    profile.summary.accounts = profile.accounts.iter().map(|a| a.summary.clone()).collect();
    Ok(profile.summary.clone())
}

#[allow(clippy::too_many_arguments)]
pub fn execute_client_import<F: FnMut(&ClientImportProgress)>(
    store: &StorageStore,
    eml_store: &EmlStore,
    profile: &DiscoveredProfileInternal,
    selection: &ClientImportSelection,
    env: &DiscoveryEnvironment,
    locale_is_zh: bool,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<ClientImportResult, StorageError> {
    if profile.summary.client_running {
        return Err(StorageError::InvalidInput(format!(
            "source_client_running:{}",
            profile.summary.client_kind.display_label()
        )));
    }

    // Validate all requested opaque account IDs belong to this discovered profile.
    let valid_ids: HashSet<&str> = profile
        .accounts
        .iter()
        .map(|a| a.summary.id.as_str())
        .collect();
    for id in &selection.import_mail_account_ids {
        if !valid_ids.contains(id.as_str()) {
            return Err(StorageError::InvalidInput(format!(
                "unknown import mail account id: {id}"
            )));
        }
    }
    for id in &selection.extract_imap_account_ids {
        if !valid_ids.contains(id.as_str()) {
            return Err(StorageError::InvalidInput(format!(
                "unknown import imap account id: {id}"
            )));
        }
    }

    let disk = check_disk_space_for_selection(
        profile,
        &selection.import_mail_account_ids,
        eml_store.data_root(),
        env,
    )?;
    if !disk.sufficient {
        return Err(StorageError::InvalidInput(format!(
            "insufficient_disk_space:{}:{}:{}",
            disk.available_bytes, disk.required_bytes, disk.shortfall_bytes
        )));
    }

    let mut progress = ClientImportProgress {
        phase: "preparing".to_string(),
        ..ClientImportProgress::default()
    };
    on_progress(&progress);

    let mut result = ClientImportResult::default();
    let import_mail_set: HashSet<&str> = selection
        .import_mail_account_ids
        .iter()
        .map(String::as_str)
        .collect();

    for acct in &profile.accounts {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            result.cancelled = true;
            break;
        }
        if !import_mail_set.contains(acct.summary.id.as_str()) {
            continue;
        }
        if acct.summary.storage_format == StorageFormatKind::Unsupported
            || acct.folder_targets.is_empty()
        {
            continue;
        }

        let archive_id = stable_archive_account_id(
            profile.summary.client_kind,
            &profile.profile_identity,
            &acct.stable_key,
        );
        let archive_name = format_archive_display_name(
            profile.summary.client_kind,
            &profile.summary.profile_name,
            &acct.summary.display_name,
            acct.summary.source_kind == SourceAccountKind::Imap,
            locale_is_zh,
        );

        let opts = ImportOptions {
            merge_account_id: None,
            archive_account_id: Some(archive_id.clone()),
            archive_name: archive_name.clone(),
            dedup_scope: DedupScope::Folder,
            continue_on_folder_error: true,
            batch_size: 500,
            ..ImportOptions::default()
        };

        let base_imported = result.imported_messages;
        let base_dups = result.skipped_duplicates;
        let base_expunged = result.skipped_expunged;
        let base_folders = result.folders_touched;
        let base_failed_folders = result.failed_folders.len();
        let base_failed_messages = result.failed_messages_count;
        let acct_label = acct.summary.display_name.clone();

        let outcome = match import_folder_targets_controlled(
            store,
            eml_store,
            &acct.folder_targets,
            &opts,
            cancel,
            |sub| {
                progress.phase = "mail".to_string();
                progress.current_account = acct_label.clone();
                progress.current_folder = sub.current_folder.clone();
                progress.folders_touched = base_folders + sub.folders_touched;
                progress.imported_messages = base_imported + sub.imported;
                progress.skipped_duplicates = base_dups + sub.skipped_duplicates;
                progress.skipped_expunged = base_expunged + sub.skipped_expunged;
                progress.failed_folders = base_failed_folders + sub.failed_folders;
                progress.failed_messages = base_failed_messages + sub.failed_messages;
                on_progress(&progress);
            },
        ) {
            Ok(outcome) => outcome,
            Err(err) => {
                // Fatal failure before entering folder loop (e.g. creating archive account on a
                // full disk): preserve everything committed so far and transition to result view.
                result.fatal_error = Some(classify_fatal_storage_error(&err));
                break;
            }
        };

        result.imported_messages += outcome.stats.imported;
        result.skipped_duplicates += outcome.stats.skipped_duplicates;
        result.skipped_expunged += outcome.stats.skipped_expunged;
        result.folders_touched += outcome.stats.folders_touched;
        result.failed_messages_count += outcome.failed_messages_count;
        for f in &outcome.failed_folders {
            result.failed_folders.push(f.clone());
        }
        for fm in &outcome.failed_messages {
            result.failed_messages.push(fm.clone());
        }
        result.archives.push(ImportedArchiveResult {
            archive_account_id: outcome.stats.account_id,
            archive_name,
            folders_touched: outcome.stats.folders_touched,
            imported: outcome.stats.imported,
            skipped_duplicates: outcome.stats.skipped_duplicates,
            skipped_expunged: outcome.stats.skipped_expunged,
            failed_messages_count: outcome.failed_messages_count,
            failed_messages: outcome.failed_messages,
            failed_folders: outcome.failed_folders,
        });

        if let Some(fatal) = outcome.fatal_error {
            result.fatal_error = Some(fatal);
            break;
        }
        if outcome.cancelled {
            result.cancelled = true;
            break;
        }
    }

    if !result.cancelled
        && result.fatal_error.is_none()
        && selection.import_contacts
        && !profile.parsed_contacts.is_empty()
    {
        progress.phase = "contacts".to_string();
        progress.current_account.clear();
        progress.current_folder.clear();
        on_progress(&progress);

        match store.merge_imported_contacts(&profile.parsed_contacts) {
            Ok(cstats) => {
                result.contacts_added = cstats.added;
                result.contacts_merged = cstats.merged;
                result.contacts_skipped = cstats.skipped;
                progress.contacts_added = cstats.added;
                progress.contacts_merged = cstats.merged;
            }
            Err(err) => {
                result.fatal_error = Some(classify_fatal_storage_error(&err));
            }
        }
    }

    // Extract IMAP settings into pending accounts (in-memory only; never written to `accounts` DB
    // until the user verifies and saves each account in AccountFormPanel). Still populated even
    // if mail/contact import stopped early on a fatal storage error so the user does not lose
    // their discovered account setups.
    let existing_emails = collect_existing_imap_emails(store).unwrap_or_default();
    let extract_set: HashSet<&str> = selection
        .extract_imap_account_ids
        .iter()
        .map(String::as_str)
        .collect();
    let mut seen_pending_emails = HashSet::new();
    for acct in &profile.accounts {
        if !extract_set.contains(acct.summary.id.as_str()) {
            continue;
        }
        let Some(ref imap) = acct.summary.imap_settings else {
            continue;
        };
        let norm_email = imap.email.trim().to_ascii_lowercase();
        if norm_email.is_empty() {
            continue;
        }
        if imap.requires_oauth_unsupported {
            if !result
                .unsupported_oauth_emails
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&norm_email))
            {
                result.unsupported_oauth_emails.push(imap.email.clone());
            }
            continue;
        }
        if existing_emails.contains(&norm_email) {
            if !result
                .already_added_emails
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&norm_email))
            {
                result.already_added_emails.push(imap.email.clone());
            }
            continue;
        }
        if !seen_pending_emails.insert(norm_email) {
            continue;
        }
        result.pending_accounts.push(PendingAccountSetup {
            source_client: profile.summary.client_kind,
            email: imap.email.clone(),
            display_name: imap.display_name.clone(),
            username: imap.username.clone(),
            smtp_username: imap.smtp_username.clone(),
            imap_host: imap.imap_host.clone(),
            imap_port: imap.imap_port,
            imap_security: imap.imap_security,
            smtp_host: imap.smtp_host.clone(),
            smtp_port: imap.smtp_port,
            smtp_security: imap.smtp_security,
            imap_auth_oauth: imap.imap_auth_oauth,
            smtp_auth_oauth: imap.smtp_auth_oauth,
            requires_oauth_unsupported: false,
            needs_tls_choice: imap.needs_tls_choice,
            signature_text: imap.signature_text.clone(),
            signature_html: imap.signature_html.clone(),
            external_signature_skipped: imap.external_signature_skipped,
            already_in_rustyfox: false,
        });
    }

    progress.phase = "done".to_string();
    progress.done = true;
    progress.cancelled = result.cancelled;
    progress.imported_messages = result.imported_messages;
    progress.skipped_duplicates = result.skipped_duplicates;
    progress.skipped_expunged = result.skipped_expunged;
    progress.folders_touched = result.folders_touched;
    progress.failed_folders = result.failed_folders.len();
    progress.failed_messages = result.failed_messages_count;
    on_progress(&progress);

    Ok(result)
}

fn format_archive_display_name(
    client_kind: ClientKind,
    profile_name: &str,
    account_name: &str,
    is_imap_offline_copy: bool,
    locale_is_zh: bool,
) -> String {
    let client = client_kind.display_label();
    let acct = account_name.trim();
    let prof = profile_name.trim();
    let suffix = if is_imap_offline_copy {
        if locale_is_zh {
            " (离线归档)"
        } else {
            " (Offline Archive)"
        }
    } else {
        ""
    };
    if prof.is_empty()
        || prof.eq_ignore_ascii_case("default")
        || prof.eq_ignore_ascii_case("default-release")
    {
        format!("{client} · {acct}{suffix}")
    } else {
        format!("{client} ({prof}) · {acct}{suffix}")
    }
}

pub(crate) fn is_microsoft_oauth_account(email: &str, imap_host: &str, smtp_host: &str) -> bool {
    if let Some(preset) = lookup_preset_by_email(email)
        && preset.requires_oauth
    {
        return true;
    }
    let hosts = [
        imap_host.trim().to_ascii_lowercase(),
        smtp_host.trim().to_ascii_lowercase(),
    ];
    hosts.iter().any(|h| {
        h == "outlook.office365.com"
            || h == "imap-mail.outlook.com"
            || h == "smtp.office365.com"
            || h == "smtp-mail.outlook.com"
            || h.ends_with(".outlook.com")
            || h.ends_with(".office365.com")
    })
}

pub(crate) fn is_forbidden_credential_file(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "logins.json"
            | "logins-backup.json"
            | "key4.db"
            | "key3.db"
            | "signons.sqlite"
            | "cert9.db"
            | "cert8.db"
            | "pkcs11.txt"
            | "secmod.db"
    )
}

/// Returns `true` for Windows device namespace paths (`\\.\...`, `\\?\GlobalRoot\...`,
/// `\\?\PIPE\...`, or raw non-disk/non-UNC verbatim device prefixes).
pub(crate) fn is_windows_device_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let norm = raw.replace('/', "\\").to_ascii_lowercase();
    if norm.starts_with(r"\\.\")
        || norm.starts_with(r"\\?\globalroot")
        || norm.starts_with(r"\\?\pipe")
    {
        return true;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if let Some(Component::Prefix(p)) = path.components().next()
            && matches!(p.kind(), Prefix::DeviceNS(_) | Prefix::Verbatim(_))
        {
            return true;
        }
    }
    false
}

/// Returns `true` for UNC network paths (`\\server\share`, `\\?\UNC\...`, `//server/share`),
/// Windows device paths (`\\.\...`, `\\?\GlobalRoot\...`), or raw verbatim `\\?\...` paths
/// that must never be accepted from untrusted configuration files.
pub(crate) fn is_unc_or_device_path(path: &Path) -> bool {
    if is_windows_device_path(path) {
        return true;
    }
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return true;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if let Some(Component::Prefix(p)) = path.components().next()
            && matches!(
                p.kind(),
                Prefix::UNC(..)
                    | Prefix::VerbatimUNC(..)
                    | Prefix::DeviceNS(_)
                    | Prefix::Verbatim(_)
                    | Prefix::VerbatimDisk(_)
            )
        {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathAnchor {
    Disk(u8),
    Unc(String, String),
    #[cfg(not(windows))]
    UnixRoot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TargetLexicalKind {
    Relative,
    Anchored(PathAnchor),
}

fn parse_unc_server_share_and_rest(rest: &str) -> Result<(String, String, &str), String> {
    let mut parts = rest.splitn(3, '\\');
    let server = parts.next().unwrap_or("");
    let share = parts.next().unwrap_or("");
    let tail = parts.next().unwrap_or("");
    if server.is_empty()
        || share.is_empty()
        || matches!(server, "." | ".." | "?")
        || matches!(share, "." | "..")
    {
        return Err("refusing UNC path outside profile boundary".to_string());
    }
    Ok((server.to_ascii_lowercase(), share.to_ascii_lowercase(), tail))
}

fn validate_path_segments_after_prefix(remainder: &str) -> Result<(), String> {
    for seg in remainder.split('\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err("path escapes root".to_string());
        }
        if seg.contains(':') {
            return Err("refusing NTFS stream or colon in path outside profile boundary".to_string());
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(
                "refusing trailing dot or space in path outside profile boundary".to_string(),
            );
        }
    }
    Ok(())
}

/// Strictly inspect `target` purely lexically BEFORE touching the filesystem so UNC shares,
/// `\\?\UNC\...`, Windows device paths, `file:` URIs, `..` traversal (including inside verbatim
/// `\\?\` paths), `/` after `\\?\`, colons / NTFS Alternate Data Streams after the drive prefix,
/// trailing dots/spaces in any segment, drive-relative paths, and root-relative paths are rejected
/// without issuing any filesystem or network I/O.
fn parse_target_lexical_kind(target: &Path) -> Result<TargetLexicalKind, String> {
    if target.as_os_str().is_empty() {
        return Err("empty path outside profile boundary".to_string());
    }
    let raw = target.to_string_lossy();
    if raw.contains('\0') {
        return Err("refusing NUL path outside profile boundary".to_string());
    }
    let trimmed_start = raw.trim_start();
    if trimmed_start.len() >= 5 && trimmed_start.as_bytes()[..5].eq_ignore_ascii_case(b"file:") {
        return Err("refusing file URI outside profile boundary".to_string());
    }
    if is_windows_device_path(target) {
        return Err("refusing Windows device path outside profile boundary".to_string());
    }

    // Reject any `/` after a `\\?\` verbatim prefix before normalizing separators.
    if let Some(after_verbatim) = raw.strip_prefix(r"\\?\")
        && after_verbatim.contains('/')
    {
        return Err("refusing forward slash after verbatim prefix outside profile boundary".to_string());
    }

    let bs = raw.replace('/', "\\");
    let lower = bs.to_ascii_lowercase();

    // Reject parent traversal everywhere, including verbatim `\\?\` paths where `std::path`
    // parses `..` as `Component::Normal("..")`.
    if target
        .components()
        .any(|c| matches!(c, Component::ParentDir) || matches!(c, Component::Normal(s) if s == ".."))
        || Path::new(&bs)
            .components()
            .any(|c| matches!(c, Component::ParentDir) || matches!(c, Component::Normal(s) if s == ".."))
        || bs.split('\\').any(|seg| seg == "..")
    {
        return Err("path escapes root".to_string());
    }

    #[cfg(windows)]
    {
        if lower.starts_with(r"\\.\") {
            return Err("refusing Windows device path outside profile boundary".to_string());
        }
        if let Some(rest_lower) = lower.strip_prefix(r"\\?\") {
            // Only accept backslash-prefixed Win32 verbatim syntax (`\\?\`), never `//?/`.
            let Some(rest) = bs.strip_prefix(r"\\?\") else {
                return Err("refusing Windows device path outside profile boundary".to_string());
            };
            if !raw.starts_with(r"\\?\") {
                return Err("refusing Windows device path outside profile boundary".to_string());
            }
            if rest_lower.starts_with(r"unc\") {
                let (server, share, tail) = parse_unc_server_share_and_rest(&rest[4..])?;
                validate_path_segments_after_prefix(tail)?;
                return Ok(TargetLexicalKind::Anchored(PathAnchor::Unc(server, share)));
            }
            let rb = rest.as_bytes();
            if rb.len() >= 3 && rb[0].is_ascii_alphabetic() && rb[1] == b':' && rb[2] == b'\\' {
                validate_path_segments_after_prefix(&rest[3..])?;
                return Ok(TargetLexicalKind::Anchored(PathAnchor::Disk(
                    rb[0].to_ascii_uppercase(),
                )));
            }
            return Err("refusing Windows device path outside profile boundary".to_string());
        }
        if let Some(unc_rest) = bs.strip_prefix(r"\\") {
            let (server, share, tail) = parse_unc_server_share_and_rest(unc_rest)?;
            validate_path_segments_after_prefix(tail)?;
            return Ok(TargetLexicalKind::Anchored(PathAnchor::Unc(server, share)));
        }
        let bb = bs.as_bytes();
        if bb.len() >= 2 && bb[0].is_ascii_alphabetic() && bb[1] == b':' {
            if bb.len() >= 3 && bb[2] == b'\\' {
                validate_path_segments_after_prefix(&bs[3..])?;
                return Ok(TargetLexicalKind::Anchored(PathAnchor::Disk(
                    bb[0].to_ascii_uppercase(),
                )));
            }
            return Err("refusing drive-relative path outside profile boundary".to_string());
        }
        if bs.starts_with('\\') {
            return Err("refusing root-relative path outside profile boundary".to_string());
        }
        if target
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        {
            return Err("disallowed path prefix outside profile boundary".to_string());
        }
        validate_path_segments_after_prefix(&bs)?;
        Ok(TargetLexicalKind::Relative)
    }

    #[cfg(not(windows))]
    {
        if lower.starts_with(r"\\.\") || lower.starts_with(r"\\?\") {
            return Err("refusing Windows device path outside profile boundary".to_string());
        }
        if bs.starts_with(r"\\") {
            return Err("refusing UNC path outside profile boundary".to_string());
        }
        validate_path_segments_after_prefix(&bs)?;
        if target.is_absolute() {
            Ok(TargetLexicalKind::Anchored(PathAnchor::UnixRoot))
        } else {
            Ok(TargetLexicalKind::Relative)
        }
    }
}

fn canonical_anchor(canon_path: &Path) -> Result<PathAnchor, String> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        match canon_path.components().next() {
            Some(Component::Prefix(p)) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    Ok(PathAnchor::Disk(d.to_ascii_uppercase()))
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => Ok(
                    PathAnchor::Unc(
                        server.to_string_lossy().to_ascii_lowercase(),
                        share.to_string_lossy().to_ascii_lowercase(),
                    ),
                ),
                _ => Err("unsupported canonical root prefix".to_string()),
            },
            _ => Err("missing canonical root prefix".to_string()),
        }
    }

    #[cfg(not(windows))]
    {
        let _ = canon_path;
        Ok(PathAnchor::UnixRoot)
    }
}

fn split_prefix_and_normal_segments(
    path: &Path,
) -> Result<(PathBuf, Vec<std::ffi::OsString>), String> {
    let mut base = PathBuf::new();
    let mut segments = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => base.push(p.as_os_str()),
            Component::RootDir => base.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => return Err("path escapes root".to_string()),
            Component::Normal(seg) => {
                if seg == "." {
                    continue;
                }
                if seg == ".." {
                    return Err("path escapes root".to_string());
                }
                segments.push(seg.to_os_string());
            }
        }
    }
    Ok((base, segments))
}

fn segment_exact_or_ascii_ci_eq(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if a == b {
        return true;
    }
    #[cfg(windows)]
    {
        if let (Some(sa), Some(sb)) = (a.to_str(), b.to_str()) {
            return sa.eq_ignore_ascii_case(sb);
        }
    }
    false
}

#[derive(Debug, PartialEq, Eq)]
enum ExactComponent {
    Anchor(PathAnchor),
    RootDir,
    Normal(std::ffi::OsString),
}

fn exact_path_components(path: &Path) -> Option<Vec<ExactComponent>> {
    let mut out = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(_p) => {
                #[cfg(windows)]
                {
                    use std::path::Prefix;
                    let anchor = match _p.kind() {
                        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                            PathAnchor::Disk(d.to_ascii_uppercase())
                        }
                        Prefix::UNC(s, sh) | Prefix::VerbatimUNC(s, sh) => PathAnchor::Unc(
                            s.to_string_lossy().to_ascii_lowercase(),
                            sh.to_string_lossy().to_ascii_lowercase(),
                        ),
                        _ => return None,
                    };
                    out.push(ExactComponent::Anchor(anchor));
                }
            }
            Component::RootDir => out.push(ExactComponent::RootDir),
            Component::CurDir => {}
            Component::ParentDir => return None,
            Component::Normal(seg) => {
                if seg == ".." {
                    return None;
                }
                out.push(ExactComponent::Normal(seg.to_os_string()));
            }
        }
    }
    Some(out)
}

fn path_starts_with_exact_components(candidate: &Path, root: &Path) -> bool {
    let Some(root_comps) = exact_path_components(root) else {
        return false;
    };
    let Some(cand_comps) = exact_path_components(candidate) else {
        return false;
    };
    cand_comps.len() >= root_comps.len() && cand_comps[..root_comps.len()] == root_comps[..]
}

fn paths_equal_exact_components(a: &Path, b: &Path) -> bool {
    let Some(ac) = exact_path_components(a) else {
        return false;
    };
    let Some(bc) = exact_path_components(b) else {
        return false;
    };
    ac == bc
}

/// Verify that `target` does not traverse symlinks/NTFS junctions and remains strictly within
/// `jail_root`.
pub(crate) fn resolve_jailed_path(jail_root: &Path, target: &Path) -> Result<PathBuf, String> {
    // 1. Pre-FS lexical check on `target` before any filesystem access.
    let target_kind = parse_target_lexical_kind(target)?;

    if is_windows_device_path(jail_root) {
        return Err("refusing Windows device path outside profile boundary".to_string());
    }
    let root_meta =
        std::fs::symlink_metadata(jail_root).map_err(|_| "jail root unavailable".to_string())?;
    if is_symlink_or_reparse(&root_meta) || !root_meta.is_dir() {
        return Err("jail root is symlink or not a directory".to_string());
    }
    let canon_root =
        std::fs::canonicalize(jail_root).map_err(|_| "cannot canonicalize jail root".to_string())?;
    let root_anchor = canonical_anchor(&canon_root)?;
    let (canon_base, canon_root_segments) = split_prefix_and_normal_segments(&canon_root)?;

    // Optional lexical spelling of `jail_root` (only when anchored on the same anchor and at the
    // exact same segment depth as `canon_root`).
    let jail_root_segments = if parse_target_lexical_kind(jail_root)
        .ok()
        .is_some_and(|k| k == TargetLexicalKind::Anchored(root_anchor.clone()))
    {
        split_prefix_and_normal_segments(jail_root)
            .ok()
            .map(|(_, segs)| segs)
            .filter(|segs| segs.len() == canon_root_segments.len())
    } else {
        None
    };

    // 2. Determine the remaining path segments inside `canon_root` using strict top-down
    //    prefix alignment. Never touch `target` before prefix alignment succeeds.
    let remaining_segments: Vec<std::ffi::OsString> = match target_kind {
        TargetLexicalKind::Relative => split_prefix_and_normal_segments(target)?.1,
        TargetLexicalKind::Anchored(target_anchor) => {
            if target_anchor != root_anchor {
                return match target_anchor {
                    PathAnchor::Unc(..) => {
                        Err("refusing UNC path outside profile boundary".to_string())
                    }
                    PathAnchor::Disk(..) => Err("path drive outside profile boundary".to_string()),
                    #[cfg(not(windows))]
                    PathAnchor::UnixRoot => Err("path outside profile boundary".to_string()),
                };
            }

            let (_, target_segments) = split_prefix_and_normal_segments(target)?;
            if target_segments.len() < canon_root_segments.len() {
                return Err("path outside profile boundary".to_string());
            }

            let mut aligned_prefix = canon_base;
            for (i, root_seg) in canon_root_segments.iter().enumerate() {
                let cand_seg = &target_segments[i];
                let expected_canon_prefix = aligned_prefix.join(root_seg);

                let matched_lexically = segment_exact_or_ascii_ci_eq(cand_seg, root_seg)
                    || jail_root_segments
                        .as_ref()
                        .is_some_and(|js| segment_exact_or_ascii_ci_eq(cand_seg, &js[i]));

                if matched_lexically {
                    aligned_prefix = expected_canon_prefix;
                    continue;
                }

                #[cfg(windows)]
                if cand_seg.to_string_lossy().contains('~') {
                    // Only probe a single 8.3 short-name candidate directly under the already-
                    // aligned canonical parent directory.
                    let probe = aligned_prefix.join(cand_seg);
                    let meta = std::fs::symlink_metadata(&probe)
                        .map_err(|_| "path outside profile boundary".to_string())?;
                    if is_symlink_or_reparse(&meta) {
                        return Err("refusing symlink or junction".to_string());
                    }
                    let probe_canon = std::fs::canonicalize(&probe)
                        .map_err(|_| "path outside profile boundary".to_string())?;
                    if !paths_equal_exact_components(&probe_canon, &expected_canon_prefix) {
                        return Err("path outside profile boundary".to_string());
                    }
                    aligned_prefix = expected_canon_prefix;
                    continue;
                }

                return Err("path outside profile boundary".to_string());
            }

            target_segments[canon_root_segments.len()..].to_vec()
        }
    };

    // 3. Walk strictly top-down from `canon_root` (never using caller's prefix), refusing any
    //    symlink/junction BEFORE traversing into its children.
    let mut cur = canon_root.clone();
    for seg in &remaining_segments {
        cur.push(seg);
        let meta = match std::fs::symlink_metadata(&cur) {
            Ok(m) => m,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err("path component missing".to_string());
            }
            Err(_) => {
                return Err("path component unavailable".to_string());
            }
        };
        if is_symlink_or_reparse(&meta) {
            return Err("refusing symlink or junction".to_string());
        }
    }

    let canon_target =
        std::fs::canonicalize(&cur).map_err(|_| "cannot canonicalize target path".to_string())?;
    if !path_starts_with_exact_components(&canon_target, &canon_root) {
        return Err("canonical path outside profile boundary".to_string());
    }
    Ok(canon_target)
}

fn verify_profile_dir_not_symlink_inner(dir: &Path) -> Result<PathBuf, String> {
    if dir.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("profile path contains parent traversal".to_string());
    }
    let meta =
        std::fs::symlink_metadata(dir).map_err(|_| "profile directory unavailable".to_string())?;
    if is_symlink_or_reparse(&meta) || !meta.is_dir() {
        return Err("refusing symlink or non-directory profile".to_string());
    }
    // Also inspect immediate ancestors up to drive/share root for reparse points where readable.
    let mut cur = dir.parent();
    while let Some(parent) = cur {
        if parent.as_os_str().is_empty() {
            break;
        }
        // Stop at drive/share root (e.g. `C:\` or `\\server\share\`)
        if parent.parent().is_none() {
            break;
        }
        if let Ok(pmeta) = std::fs::symlink_metadata(parent)
            && is_symlink_or_reparse(&pmeta)
        {
            return Err("profile ancestor is symlink or junction".to_string());
        }
        cur = parent.parent();
    }
    std::fs::canonicalize(dir).map_err(|_| "cannot canonicalize profile directory".to_string())
}

/// Check that a profile directory from untrusted configuration (such as `profiles.ini`
/// `IsRelative=0`) is a local regular directory with no UNC/device prefix and no symlink/junction
/// components.
pub(crate) fn verify_profile_dir_not_symlink(dir: &Path) -> Result<PathBuf, String> {
    if is_unc_or_device_path(dir) {
        return Err("refusing UNC or device path".to_string());
    }
    verify_profile_dir_not_symlink_inner(dir)
}

/// Check a directory explicitly selected by the user through the OS folder picker. Rejects
/// Windows device paths, parent traversal, and symlinks/junctions while preserving compatibility
/// with user-selected SMB/UNC network shares.
pub(crate) fn verify_user_selected_profile_dir(dir: &Path) -> Result<PathBuf, String> {
    if is_windows_device_path(dir) {
        return Err("refusing Windows device path".to_string());
    }
    verify_profile_dir_not_symlink_inner(dir)
}

fn is_forbidden_credential_filename_raw(name: &str) -> bool {
    if is_forbidden_credential_file(name) {
        return true;
    }
    let base = name.split(':').next().unwrap_or(name);
    let stripped = base.trim_end_matches(['.', ' ']);
    !stripped.is_empty() && is_forbidden_credential_file(stripped)
}

pub(crate) fn read_bounded_jailed_file(
    jail_root: &Path,
    path: &Path,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && is_forbidden_credential_filename_raw(name)
    {
        return Err("credential files are never read".to_string());
    }
    let safe_path = resolve_jailed_path(jail_root, path)?;
    if let Some(canon_name) = safe_path.file_name().and_then(|n| n.to_str())
        && is_forbidden_credential_file(canon_name)
    {
        return Err("credential files are never read".to_string());
    }
    let meta =
        std::fs::symlink_metadata(&safe_path).map_err(|_| "file unavailable".to_string())?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err("not a regular file".to_string());
    }
    if meta.len() > max_bytes {
        return Err("file exceeds safety size limit".to_string());
    }
    std::fs::read(&safe_path).map_err(|_| "failed to read file".to_string())
}

fn available_space_for_path(target_dir: &Path) -> Result<u64, StorageError> {
    let mut probe = target_dir.to_path_buf();
    while !probe.exists() {
        match probe.parent() {
            Some(p) if !p.as_os_str().is_empty() => probe = p.to_path_buf(),
            _ => break,
        }
    }
    fs4::available_space(&probe).map_err(StorageError::Io)
}

#[cfg(windows)]
fn detect_running_windows_processes() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(output) = std::process::Command::new("tasklist.exe")
        .args(["/NH", "/FO", "CSV"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('"')
            && let Some(end) = rest.find('"')
        {
            let name = rest[..end].trim().to_ascii_lowercase();
            if !name.is_empty() {
                out.push(name);
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn detect_running_windows_processes() -> Vec<String> {
    Vec::new()
}
