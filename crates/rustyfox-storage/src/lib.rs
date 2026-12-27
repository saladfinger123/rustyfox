#![forbid(unsafe_code)]

pub mod db;
pub mod eml_store;
pub mod mbox;
pub mod pool;
pub mod secrets;

pub use db::{
    AuditLogEntry, FilterMatchPreview, FilterRunReport, FolderStats, FolderSyncSnapshot,
    McpAuditRecord, NewOutboxMessage, OutboxMessage, OutboxStatus, PendingEmlMove, PendingImapOp,
    SendSlotReservation, StorageError, StorageStore,
};
pub use eml_store::EmlStore;
pub use mbox::{
    ImportOptions, ImportProgress, ImportStats, export_mbox_folder, import_eml_dir,
    import_eml_dir_with_progress, import_mbox_path, import_mbox_path_with_progress, rebuild_index,
};
pub use pool::{PooledStorage, StoragePool};
pub use secrets::{SecretStore, WindowsCredentialStore};
