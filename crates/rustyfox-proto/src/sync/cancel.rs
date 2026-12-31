use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex},
};

use tokio::sync::watch;

use crate::imap::ImapError;

/// Sender side of a per-operation / per-account cooperative cancellation signal.
/// Uses `tokio::sync::watch` (already in the workspace) so cancellation wakes async
/// I/O futures inside both normal Tokio tasks and `Handle::block_on` threads immediately.
#[derive(Clone, Debug)]
pub struct SyncCancelHandle {
    tx: Arc<watch::Sender<bool>>,
}

impl SyncCancelHandle {
    pub fn new() -> (Self, SyncCancelReceiver) {
        let (tx, rx) = watch::channel(false);
        (
            Self { tx: Arc::new(tx) },
            SyncCancelReceiver { rx: Some(rx) },
        )
    }

    pub fn cancel(&self) {
        let _ = self.tx.send(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    pub fn subscribe(&self) -> SyncCancelReceiver {
        SyncCancelReceiver {
            rx: Some(self.tx.subscribe()),
        }
    }
}

/// Receiver side of a cooperative cancellation signal passed through IMAP/sync routines.
/// A default (`never()`) receiver adds zero allocation and never fires.
#[derive(Clone, Debug, Default)]
pub struct SyncCancelReceiver {
    rx: Option<watch::Receiver<bool>>,
}

impl SyncCancelReceiver {
    pub fn never() -> Self {
        Self { rx: None }
    }

    pub fn cancelled_now() -> Self {
        let (_tx, rx) = watch::channel(true);
        Self { rx: Some(rx) }
    }

    pub fn is_cancelled(&self) -> bool {
        self.rx.as_ref().is_some_and(|rx| *rx.borrow())
    }

    /// Resolves immediately once cancellation has been signaled; pends forever for `never()`.
    pub async fn cancelled(&mut self) {
        let Some(rx) = self.rx.as_mut() else {
            std::future::pending::<()>().await;
            return;
        };
        if *rx.borrow_and_update() {
            return;
        }
        loop {
            match rx.changed().await {
                Ok(()) => {
                    if *rx.borrow_and_update() {
                        return;
                    }
                }
                Err(_) => {
                    if *rx.borrow() {
                        return;
                    }
                    std::future::pending::<()>().await;
                    return;
                }
            }
        }
    }

    /// Run an async fallible IMAP future, aborting promptly with `ImapError::Cancelled`
    /// if cancellation is already set or fires while awaiting.
    pub async fn run<T, F>(&mut self, fut: F) -> Result<T, ImapError>
    where
        F: Future<Output = Result<T, ImapError>>,
    {
        if self.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let fut = std::pin::pin!(fut);
        if self.rx.is_none() {
            return fut.await;
        }
        tokio::select! {
            biased;
            _ = self.cancelled() => Err(ImapError::Cancelled),
            res = fut => res,
        }
    }
}

#[derive(Debug)]
struct AccountCancelEntry {
    deleting: bool,
    handle: SyncCancelHandle,
}

/// Shared per-account cancellation & deletion-in-progress registry.
/// Shared between desktop `AppState` and embedded `McpContext` alongside `SyncLockMap`
/// so deleting an account cancels all active syncs/writebacks for that account only.
#[derive(Clone, Default, Debug)]
pub struct SyncCancelRegistry {
    inner: Arc<Mutex<HashMap<String, AccountCancelEntry>>>,
}

impl SyncCancelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribe to the current cancellation signal for `account_id`.
    /// If the account is currently being deleted, returns an already-cancelled receiver.
    pub fn subscribe(&self, account_id: &str) -> SyncCancelReceiver {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(account_id.to_string())
            .or_insert_with(|| AccountCancelEntry {
                deleting: false,
                handle: SyncCancelHandle::new().0,
            });
        entry.handle.subscribe()
    }

    pub fn is_deleting(&self, account_id: &str) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(account_id).is_some_and(|e| e.deleting)
    }

    /// Mark `account_id` as deleting and immediately cancel any in-flight sync/IMAP operations
    /// for that account. Returns an RAII guard that rolls back `deleting` and installs a fresh
    /// un-cancelled handle on drop unless [`AccountDeleteGuard::commit_deleted`] is called.
    pub fn begin_delete(&self, account_id: &str) -> Result<AccountDeleteGuard, String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(account_id.to_string())
            .or_insert_with(|| AccountCancelEntry {
                deleting: false,
                handle: SyncCancelHandle::new().0,
            });
        if entry.deleting {
            return Err("Account deletion is already in progress".to_string());
        }
        entry.deleting = true;
        entry.handle.cancel();
        Ok(AccountDeleteGuard {
            registry: self.clone(),
            account_id: account_id.to_string(),
            committed: false,
        })
    }
}

/// RAII guard for an in-progress account deletion.
/// Automatically restores normal sync eligibility on failure/drop unless `commit_deleted()` is called.
pub struct AccountDeleteGuard {
    registry: SyncCancelRegistry,
    account_id: String,
    committed: bool,
}

impl AccountDeleteGuard {
    /// Finalize a successful deletion: removes the registry entry while leaving previously
    /// issued receivers in their cancelled (`true`) state.
    pub fn commit_deleted(mut self) {
        self.committed = true;
        let mut guard = self
            .registry
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.account_id);
    }
}

impl Drop for AccountDeleteGuard {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let mut guard = self
            .registry
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get_mut(&self.account_id) {
            entry.deleting = false;
            entry.handle = SyncCancelHandle::new().0;
        }
    }
}
