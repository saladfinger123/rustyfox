#![forbid(unsafe_code)]

pub mod data_dir;
pub mod db;
pub mod eml_store;
pub mod mbox;
pub mod pool;
pub mod secrets;

pub use data_dir::{
    DATA_DIR_SELECTION_FILENAME, DataDirConflict, DataDirProbe, DataDirResolution, DataDirSource,
    LEGACY_DATA_DIR_NAME, NEW_DATA_DIR_NAME, SelectedDataDirKind, probe_data_dir,
    resolve_and_persist_data_dir_with, resolve_and_persist_default_data_dir,
    resolve_data_dir_with, resolve_default_data_dir,
};

pub use db::{
    AuditLogEntry, DIVERGENCE_MASS_MISSING_MIN_COUNT, DIVERGENCE_MASS_MISSING_MIN_PERCENT,
    DIVERGENCE_SERVER_EMPTY_MIN_LOCAL, DivergenceUploadCandidate, ExpungedClassification,
    FilterMatchPreview, FilterRunReport, FolderIdRedirect, FolderStats, FolderSyncSnapshot,
    GhostFolderMergeItem, GhostFolderReconcileReport, ListedServerFolder, McpAuditRecord,
    NewOutboxMessage, OutboxMessage, OutboxStatus, PRESERVED_LOCAL_ARCHIVE_ACCOUNT_ID,
    PendingEmlMove, PendingImapOp, ResolvedRoleFolder, RolledBackMoveOp, SendSlotReservation,
    StorageError, StorageStore, evaluate_mass_disappearance_trigger,
};
pub use eml_store::EmlStore;
pub use mbox::{
    ImportOptions, ImportProgress, ImportStats, export_mbox_folder, import_eml_dir,
    import_eml_dir_with_progress, import_mbox_path, import_mbox_path_with_progress, rebuild_index,
};
pub use pool::{PooledStorage, StoragePool};
pub use secrets::WindowsCredentialStore;
