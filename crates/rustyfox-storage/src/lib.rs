#![forbid(unsafe_code)]

pub mod db;
pub mod eml_store;
pub mod mbox;
pub mod secrets;

pub use db::{
    AuditLogEntry, FilterMatchPreview, FilterRunReport, McpAuditRecord, PendingImapOp,
    SendSlotReservation, StorageError, StorageStore,
};
pub use eml_store::EmlStore;
pub use mbox::{ImportOptions, ImportStats, export_mbox_folder, import_eml_dir, import_mbox_path, rebuild_index};
pub use secrets::{MemorySecretStore, SecretStore, WindowsCredentialStore};
