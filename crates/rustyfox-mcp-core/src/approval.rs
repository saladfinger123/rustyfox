//! Interactive desktop approval broker for high-risk MCP write operations (`ask` mode).
//!
//! Security invariants:
//! - Every pending request binds an exact SHA-256 `content_hash` over canonical payload fields.
//! - At most `MAX_PENDING_APPROVALS` (3) concurrent requests may wait at once; duplicates of an
//!   already-pending `content_hash` are rejected immediately.
//! - One approval authorizes at most one request (entry is removed atomically on resolution).
//! - Dropping the waiting future (e.g. client disconnect, cancellation, or timeout) immediately
//!   invalidates and removes the pending entry via an RAII drop guard.
//! - Never exposes any MCP tool to approve requests; resolution happens exclusively via desktop IPC.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use chrono::Utc;
use rustyfox_core::sender_warnings::OutgoingWarning;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const MAX_PENDING_APPROVALS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    SendEmail,
    DeleteMessage,
    DeleteMessagePermanently,
    ResolveSyncDivergence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ApprovalRequestPayload {
    pub request_id: String,
    pub kind: ApprovalKind,
    pub tool_name: String,
    pub content_hash: String,
    pub account_id: String,
    pub account_email: String,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub timeout_secs: u32,
    pub from_addr: Option<String>,
    pub to_addrs: Vec<String>,
    pub cc_addrs: Vec<String>,
    pub bcc_addrs: Vec<String>,
    pub subject: String,
    pub text_body: Option<String>,
    pub html_body: Option<String>,
    pub attachments: Vec<String>,
    pub outgoing_warnings: Vec<OutgoingWarning>,
    pub message_id: Option<String>,
    pub folder_name: Option<String>,
    pub permanent: bool,
}

#[derive(Debug, Clone)]
pub enum ApprovalBrokerEvent {
    Requested(Box<ApprovalRequestPayload>),
    Resolved { request_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approved,
    Rejected,
    TimedOut,
    Cancelled,
    QueueFull,
    DuplicatePending,
}

struct PendingApproval {
    payload: ApprovalRequestPayload,
    expires_at: Instant,
    tx: oneshot::Sender<bool>,
}

#[derive(Default)]
struct BrokerInner {
    pending: HashMap<String, PendingApproval>,
    listener: Option<Arc<dyn Fn(ApprovalBrokerEvent) + Send + Sync>>,
}

impl BrokerInner {
    fn prune_expired(&mut self, now: Instant) -> Vec<String> {
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, entry)| now >= entry.expires_at)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &expired {
            self.pending.remove(id);
        }
        expired
    }
}

/// Shared, thread-safe broker injected into `McpContext` by the desktop host.
#[derive(Clone, Default)]
pub struct McpApprovalBroker {
    inner: Arc<Mutex<BrokerInner>>,
}

impl McpApprovalBroker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_listener(&self, listener: Arc<dyn Fn(ApprovalBrokerEvent) + Send + Sync>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.listener = Some(listener);
    }

    fn emit(&self, event: ApprovalBrokerEvent) {
        let listener = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.listener.clone()
        };
        if let Some(cb) = listener {
            cb(event);
        }
    }

    /// List currently active (non-expired) approval requests ordered by creation time.
    pub fn list_pending(&self) -> Vec<ApprovalRequestPayload> {
        let now = Instant::now();
        let (expired, mut list) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let expired = guard.prune_expired(now);
            let list: Vec<ApprovalRequestPayload> = guard
                .pending
                .values()
                .map(|e| e.payload.clone())
                .collect();
            (expired, list)
        };
        for id in expired {
            self.emit(ApprovalBrokerEvent::Resolved { request_id: id });
        }
        list.sort_by_key(|p| p.created_at_ms);
        list
    }

    pub fn pending_count(&self) -> usize {
        self.list_pending().len()
    }

    /// Submit a request and asynchronously wait until approved, rejected, timed out, or cancelled.
    ///
    /// Dropping the returned future immediately cancels and removes the pending request.
    pub async fn submit_and_wait(
        &self,
        mut payload: ApprovalRequestPayload,
        timeout: Duration,
        cancel: Option<CancellationToken>,
    ) -> ApprovalDecision {
        let now = Instant::now();
        let now_ms = Utc::now().timestamp_millis();
        let timeout_ms = i64::try_from(timeout.as_millis()).unwrap_or(55_000);
        if payload.request_id.trim().is_empty() {
            payload.request_id = Uuid::new_v4().to_string();
        }
        payload.created_at_ms = now_ms;
        payload.expires_at_ms = now_ms.saturating_add(timeout_ms);
        payload.timeout_secs = u32::try_from(timeout.as_secs()).unwrap_or(55);

        let request_id = payload.request_id.clone();
        let (tx, rx) = oneshot::channel::<bool>();

        let (expired_ids, early_decision) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let expired = guard.prune_expired(now);
            if guard
                .pending
                .values()
                .any(|entry| entry.payload.content_hash == payload.content_hash)
            {
                (expired, Some(ApprovalDecision::DuplicatePending))
            } else if guard.pending.len() >= MAX_PENDING_APPROVALS {
                (expired, Some(ApprovalDecision::QueueFull))
            } else {
                guard.pending.insert(
                    request_id.clone(),
                    PendingApproval {
                        payload: payload.clone(),
                        expires_at: now + timeout,
                        tx,
                    },
                );
                (expired, None)
            }
        };

        for id in expired_ids {
            self.emit(ApprovalBrokerEvent::Resolved { request_id: id });
        }
        if let Some(decision) = early_decision {
            return decision;
        }

        // RAII guard ensures disconnect/drop/timeout/cancel ALWAYS removes the pending entry
        // so late UI clicks can never approve an already-terminated request.
        struct CleanupGuard {
            broker: McpApprovalBroker,
            request_id: String,
        }
        impl Drop for CleanupGuard {
            fn drop(&mut self) {
                let removed = {
                    let mut guard = self.broker.inner.lock().unwrap_or_else(|e| e.into_inner());
                    guard.pending.remove(&self.request_id).is_some()
                };
                if removed {
                    self.broker.emit(ApprovalBrokerEvent::Resolved {
                        request_id: self.request_id.clone(),
                    });
                }
            }
        }
        let _guard = CleanupGuard {
            broker: self.clone(),
            request_id: request_id.clone(),
        };

        self.emit(ApprovalBrokerEvent::Requested(Box::new(payload)));

        let sleep = tokio::time::sleep(timeout);
        tokio::pin!(sleep);

        match cancel {
            Some(tok) => {
                tokio::select! {
                    res = rx => match res {
                        Ok(true) => ApprovalDecision::Approved,
                        Ok(false) | Err(_) => ApprovalDecision::Rejected,
                    },
                    () = &mut sleep => ApprovalDecision::TimedOut,
                    () = tok.cancelled() => ApprovalDecision::Cancelled,
                }
            }
            None => {
                tokio::select! {
                    res = rx => match res {
                        Ok(true) => ApprovalDecision::Approved,
                        Ok(false) | Err(_) => ApprovalDecision::Rejected,
                    },
                    () = &mut sleep => ApprovalDecision::TimedOut,
                }
            }
        }
    }

    /// Resolve a pending request from desktop UI IPC.
    ///
    /// Requires both matching `request_id` and exact `content_hash`, and rejects expired or
    /// already-resolved entries.
    pub fn resolve(
        &self,
        request_id: &str,
        content_hash: &str,
        approved: bool,
    ) -> Result<(), String> {
        let now = Instant::now();
        let (expired_ids, outcome) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let expired = guard.prune_expired(now);
            let Some(existing) = guard.pending.get(request_id) else {
                return Err("Approval request not found, expired, or already resolved".to_string());
            };
            if existing.payload.content_hash != content_hash {
                return Err("Approval content hash mismatch".to_string());
            }
            let entry = guard
                .pending
                .remove(request_id)
                .expect("just verified present");
            (expired, entry)
        };
        for id in expired_ids {
            self.emit(ApprovalBrokerEvent::Resolved { request_id: id });
        }
        let _ = outcome.tx.send(approved);
        self.emit(ApprovalBrokerEvent::Resolved {
            request_id: request_id.to_string(),
        });
        Ok(())
    }
}

fn update_len_prefixed(hasher: &mut Sha256, tag: &str, bytes: &[u8]) {
    hasher.update(tag.as_bytes());
    hasher.update(b":");
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    hasher.update(b"\n");
}

/// Canonical SHA-256 hash over every material field of an outgoing email approval request.
#[allow(clippy::too_many_arguments)]
pub fn compute_send_approval_hash(
    account_id: &str,
    from: &str,
    to: &[String],
    cc: &[String],
    bcc: &[String],
    subject: &str,
    text_body: &str,
    html_body: Option<&str>,
    in_reply_to: Option<&str>,
    references: &[String],
    attachments: &[(&str, &[u8])],
) -> String {
    let mut h = Sha256::new();
    update_len_prefixed(&mut h, "kind", b"send_v1");
    update_len_prefixed(&mut h, "account_id", account_id.as_bytes());
    update_len_prefixed(&mut h, "from", from.as_bytes());
    for r in to {
        update_len_prefixed(&mut h, "to", r.as_bytes());
    }
    for r in cc {
        update_len_prefixed(&mut h, "cc", r.as_bytes());
    }
    for r in bcc {
        update_len_prefixed(&mut h, "bcc", r.as_bytes());
    }
    update_len_prefixed(&mut h, "subject", subject.as_bytes());
    update_len_prefixed(&mut h, "text_body", text_body.as_bytes());
    update_len_prefixed(&mut h, "html_body", html_body.unwrap_or("").as_bytes());
    update_len_prefixed(&mut h, "in_reply_to", in_reply_to.unwrap_or("").as_bytes());
    for rf in references {
        update_len_prefixed(&mut h, "ref", rf.as_bytes());
    }
    for (name, bytes) in attachments {
        update_len_prefixed(&mut h, "att_name", name.as_bytes());
        update_len_prefixed(&mut h, "att_bytes", bytes);
    }
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Canonical SHA-256 hash binding a delete/trash approval to message identity, content, folder, and mode.
pub fn compute_delete_approval_hash(
    message_id: &str,
    content_sha256: &str,
    folder_id: &str,
    permanent: bool,
) -> String {
    let mut h = Sha256::new();
    update_len_prefixed(&mut h, "kind", b"delete_v1");
    update_len_prefixed(&mut h, "message_id", message_id.as_bytes());
    update_len_prefixed(&mut h, "content_sha256", content_sha256.as_bytes());
    update_len_prefixed(&mut h, "folder_id", folder_id.as_bytes());
    update_len_prefixed(&mut h, "permanent", if permanent { b"1" } else { b"0" });
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Canonical SHA-256 hash binding a folder sync-divergence resolution approval to folder,
/// account, chosen action, missing count, and divergence version timestamps.
pub fn compute_divergence_approval_hash(
    folder_id: &str,
    account_id: &str,
    action: &str,
    missing_count: u32,
    detected_at: i64,
    updated_at: i64,
) -> String {
    let mut h = Sha256::new();
    update_len_prefixed(&mut h, "kind", b"resolve_divergence_v1");
    update_len_prefixed(&mut h, "folder_id", folder_id.as_bytes());
    update_len_prefixed(&mut h, "account_id", account_id.as_bytes());
    update_len_prefixed(&mut h, "action", action.as_bytes());
    update_len_prefixed(&mut h, "missing_count", missing_count.to_string().as_bytes());
    update_len_prefixed(&mut h, "detected_at", detected_at.to_string().as_bytes());
    update_len_prefixed(&mut h, "updated_at", updated_at.to_string().as_bytes());
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload(req_id: &str, hash: &str) -> ApprovalRequestPayload {
        ApprovalRequestPayload {
            request_id: req_id.to_string(),
            kind: ApprovalKind::SendEmail,
            tool_name: "send_email".to_string(),
            content_hash: hash.to_string(),
            account_id: "acc1".to_string(),
            account_email: "me@example.com".to_string(),
            created_at_ms: 0,
            expires_at_ms: 0,
            timeout_secs: 55,
            from_addr: Some("me@example.com".to_string()),
            to_addrs: vec!["bob@example.com".to_string()],
            cc_addrs: vec![],
            bcc_addrs: vec![],
            subject: "Hi".to_string(),
            text_body: Some("Body".to_string()),
            html_body: None,
            attachments: vec![],
            outgoing_warnings: vec![],
            message_id: None,
            folder_name: None,
            permanent: false,
        }
    }

    async fn wait_for_pending(broker: &McpApprovalBroker, expected: usize) -> Vec<ApprovalRequestPayload> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let list = broker.list_pending();
            if list.len() >= expected || Instant::now() >= deadline {
                return list;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn broker_approves_rejects_checks_hash_prevents_double_approve_and_times_out() {
        let broker = McpApprovalBroker::new();

        // 1. Approve with hash verification + reject wrong hash + reject double approve
        let b1 = broker.clone();
        let h1 = compute_send_approval_hash(
            "acc1",
            "me@example.com",
            &["bob@example.com".into()],
            &[],
            &[],
            "Hi",
            "Body",
            None,
            None,
            &[],
            &[],
        );
        let p1 = sample_payload("req_1", &h1);
        let waiter = tokio::spawn(async move {
            b1.submit_and_wait(p1, Duration::from_secs(5), None).await
        });
        assert_eq!(wait_for_pending(&broker, 1).await.len(), 1);
        assert!(broker.resolve("req_1", "wrong_hash", true).is_err());
        assert_eq!(broker.pending_count(), 1);
        broker.resolve("req_1", &h1, true).expect("valid approve");
        assert!(broker.resolve("req_1", &h1, true).is_err(), "double approve must fail");
        assert_eq!(waiter.await.unwrap(), ApprovalDecision::Approved);

        // 2. Reject
        let b2 = broker.clone();
        let p2 = sample_payload("req_2", "hash_2");
        let w2 = tokio::spawn(async move {
            b2.submit_and_wait(p2, Duration::from_secs(5), None).await
        });
        assert_eq!(wait_for_pending(&broker, 1).await.len(), 1);
        broker.resolve("req_2", "hash_2", false).unwrap();
        assert_eq!(w2.await.unwrap(), ApprovalDecision::Rejected);

        // 3. Timeout cleans up entry so late resolve fails
        let d_timeout = broker
            .submit_and_wait(sample_payload("req_to", "hash_to"), Duration::from_millis(40), None)
            .await;
        assert_eq!(d_timeout, ApprovalDecision::TimedOut);
        assert!(broker.resolve("req_to", "hash_to", true).is_err());

        // 4. Cancel cleans up immediately
        let cancel = CancellationToken::new();
        let b4 = broker.clone();
        let c4 = cancel.clone();
        let w4 = tokio::spawn(async move {
            b4.submit_and_wait(sample_payload("req_c", "hash_c"), Duration::from_secs(5), Some(c4))
                .await
        });
        assert_eq!(wait_for_pending(&broker, 1).await.len(), 1);
        cancel.cancel();
        assert_eq!(w4.await.unwrap(), ApprovalDecision::Cancelled);
        assert!(broker.resolve("req_c", "hash_c", true).is_err());
    }

    #[tokio::test]
    async fn broker_enforces_max_3_pending_and_deduplicates_identical_hash() {
        let broker = McpApprovalBroker::new();
        let cancel = CancellationToken::new();
        let mut handles = Vec::new();
        for i in 0..3 {
            let b = broker.clone();
            let c = cancel.clone();
            let p = sample_payload(&format!("q_{i}"), &format!("h_{i}"));
            handles.push(tokio::spawn(async move {
                b.submit_and_wait(p, Duration::from_secs(5), Some(c)).await
            }));
        }
        assert_eq!(wait_for_pending(&broker, 3).await.len(), 3);

        // Duplicate hash rejected immediately
        let dup = broker
            .submit_and_wait(sample_payload("q_dup", "h_0"), Duration::from_secs(5), None)
            .await;
        assert_eq!(dup, ApprovalDecision::DuplicatePending);

        // 4th distinct request rejected with QueueFull
        let full = broker
            .submit_and_wait(sample_payload("q_4", "h_4"), Duration::from_secs(5), None)
            .await;
        assert_eq!(full, ApprovalDecision::QueueFull);

        cancel.cancel();
        for h in handles {
            assert_eq!(h.await.unwrap(), ApprovalDecision::Cancelled);
        }
        assert_eq!(broker.pending_count(), 0);
    }
}
