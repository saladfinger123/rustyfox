use std::{
    ops::Deref,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{StorageError, StorageStore};

const DEFAULT_MAX_IDLE_CONNS: usize = 6;

struct StoragePoolInner {
    db_path: PathBuf,
    max_idle: usize,
    idle: Mutex<Vec<StorageStore>>,
}

/// Lightweight, lock-scoped SQLite connection pool for WAL-mode `StorageStore`.
///
/// Reuses already-initialized connections (WAL, `busy_timeout`, `cache_size`, `mmap_size`,
/// `temp_store`, and schema version already verified) across high-frequency Tauri IPC
/// commands and MCP tool calls without adding external pooling crates.
#[derive(Clone)]
pub struct StoragePool {
    inner: Arc<StoragePoolInner>,
}

impl std::fmt::Debug for StoragePool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoragePool")
            .field("db_path", &self.inner.db_path)
            .field("max_idle", &self.inner.max_idle)
            .field("idle_count", &self.idle_count())
            .finish()
    }
}

impl StoragePool {
    pub fn new(db_path: impl Into<PathBuf>, max_idle: usize) -> Self {
        let cap = max_idle.max(1);
        Self {
            inner: Arc::new(StoragePoolInner {
                db_path: db_path.into(),
                max_idle: cap,
                idle: Mutex::new(Vec::with_capacity(cap)),
            }),
        }
    }

    pub fn for_data_dir(data_dir: &Path) -> Self {
        Self::new(data_dir.join("rustyfox.db"), DEFAULT_MAX_IDLE_CONNS)
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.db_path
    }

    /// Checkout a warm pooled `StorageStore` (or open a new one if none are idle).
    /// Do NOT hold the returned `PooledStorage` across `.await` points.
    pub fn get(&self) -> Result<PooledStorage, StorageError> {
        let reused = self
            .inner
            .idle
            .lock()
            .ok()
            .and_then(|mut guard| guard.pop());
        let store = match reused {
            Some(s) => s,
            None => StorageStore::open_file(&self.inner.db_path)?,
        };
        Ok(PooledStorage {
            store: Some(store),
            pool: Arc::clone(&self.inner),
        })
    }

    pub fn idle_count(&self) -> usize {
        self.inner.idle.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn clear_idle(&self) {
        if let Ok(mut guard) = self.inner.idle.lock() {
            guard.clear();
        }
    }
}

/// RAII handle wrapping a checked-out `StorageStore`; returns the connection to the pool on drop.
pub struct PooledStorage {
    store: Option<StorageStore>,
    pool: Arc<StoragePoolInner>,
}

impl Deref for PooledStorage {
    type Target = StorageStore;

    fn deref(&self) -> &Self::Target {
        self.store
            .as_ref()
            .expect("PooledStorage accessed after drop")
    }
}

impl Drop for PooledStorage {
    fn drop(&mut self) {
        if let Some(store) = self.store.take() {
            if !store.is_autocommit() {
                let _ = store.rollback_tx();
            }
            // Never return a connection with an active transaction to the idle pool.
            if !store.is_autocommit() {
                return;
            }
            if let Ok(mut guard) = self.pool.idle.lock()
                && guard.len() < self.pool.max_idle
            {
                guard.push(store);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_warm_connections_and_respects_max_idle_cap() {
        let dir = std::env::temp_dir().join(format!("rustyfox_pool_{}", uuid::Uuid::new_v4()));
        let pool = StoragePool::new(dir.join("rustyfox.db"), 2);
        assert_eq!(pool.idle_count(), 0);

        {
            let dirty = pool.get().unwrap();
            dirty.begin_tx().unwrap();
            assert!(!dirty.is_autocommit());
        }
        // Dropping a connection mid-transaction must roll back so subsequent checkouts succeed cleanly
        {
            let clean = pool.get().unwrap();
            assert!(clean.is_autocommit());
            clean.begin_tx().unwrap();
            clean.commit_tx().unwrap();
        }
        pool.clear_idle();

        {
            let c1 = pool.get().unwrap();
            assert!(c1.list_accounts().unwrap().is_empty());
            assert_eq!(pool.idle_count(), 0);
        }
        assert_eq!(pool.idle_count(), 1);

        // Concurrent checkout opens 3 connections; returning all 3 caps idle at max_idle = 2
        let c1 = pool.get().unwrap();
        let c2 = pool.get().unwrap();
        let c3 = pool.get().unwrap();
        assert_eq!(pool.idle_count(), 0);
        drop(c1);
        drop(c2);
        drop(c3);
        assert_eq!(pool.idle_count(), 2);

        pool.clear_idle();
        assert_eq!(pool.idle_count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
