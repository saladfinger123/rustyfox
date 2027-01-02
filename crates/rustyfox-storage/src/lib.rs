#![forbid(unsafe_code)]

pub mod client_import;
pub mod data_dir;
pub mod db;
pub mod eml_store;
pub mod mbox;
pub mod pool;
pub mod secrets;

pub use client_import::{
    ClientImportProgress, ClientImportResult, ClientImportSelection, ClientImportSource,
    ClientKind, DiscoveredAccountInternal, DiscoveredAccountSummary, DiscoveredAddressBookInternal,
    DiscoveredImapSettings, DiscoveredProfileInternal, DiscoveredProfileSummary,
    DiscoveredSecurityMode, DiscoveryEnvironment, DiskSpaceCheck, ImportedArchiveResult,
    PendingAccountSetup, SourceAccountKind, StorageFormatKind, authorize_external_account_dir,
    builtin_sources, check_disk_space_for_selection, collect_existing_imap_emails,
    discover_clients, estimate_required_disk_bytes, execute_client_import,
    inspect_manual_profile_dir, stable_archive_account_id,
};

pub use data_dir::{
    DATA_DIR_SELECTION_FILENAME, DataDirConflict, DataDirProbe, DataDirResolution, DataDirSource,
    LEGACY_DATA_DIR_NAME, NEW_DATA_DIR_NAME, SelectedDataDirKind, probe_data_dir,
    resolve_and_persist_data_dir_with, resolve_and_persist_default_data_dir,
    resolve_data_dir_with, resolve_default_data_dir,
};

pub use db::{
    AuditLogEntry, ContactMergeStats, DIVERGENCE_MASS_MISSING_MIN_COUNT,
    DIVERGENCE_MASS_MISSING_MIN_PERCENT, DIVERGENCE_SERVER_EMPTY_MIN_LOCAL,
    DivergenceUploadCandidate, ExpungedClassification, FilterMatchPreview, FilterRunReport,
    FolderIdRedirect, FolderStats, FolderSyncSnapshot, FollowupReconcileReport, FollowupReminder,
    FollowupStatus, FollowupTargetLocation, GhostFolderMergeItem, GhostFolderReconcileReport,
    ListedServerFolder, MISSED_SCHEDULE_GRACE_SECS, McpAuditRecord, NewOutboxMessage,
    OutboxMessage, OutboxScheduleKind, OutboxStatus, PRESERVED_LOCAL_ARCHIVE_ACCOUNT_ID,
    PendingEmlMove, PendingImapOp, ResolvedRoleFolder, RolledBackMoveOp, SendSlotReservation,
    StorageError, StorageStore, UpsertFollowupInput, evaluate_mass_disappearance_trigger,
};
pub use eml_store::EmlStore;
pub use mbox::{
    ControlledImportOutcome, DedupScope, FailedFolderImport, FailedMessageItem, FolderImportTarget,
    ImportOptions, ImportProgress, ImportStats, export_mbox_folder, import_eml_dir,
    import_eml_dir_with_progress, import_folder_targets_controlled, import_mbox_path,
    import_mbox_path_with_progress, rebuild_index,
};
pub use pool::{PooledStorage, StoragePool};
pub use secrets::WindowsCredentialStore;
