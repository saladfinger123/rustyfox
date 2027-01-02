use std::time::Duration;

use chrono::Utc;
use rustyfox_core::{
    model::{DivergenceResolutionAction, FolderRole, QUARANTINE_RETENTION_DAYS},
    sender_warnings::evaluate_outgoing_warnings,
};
use rustyfox_proto::{
    imap::{imap_append_message_dedup, merge_upload_divergence_cancellable},
    outbox::{
        OutboxError, PreparedOutboxSend, enqueue_outgoing_to_outbox, finalize_outbox_append,
        finalize_outbox_smtp_outcome, prepare_outbox_append, prepare_outbox_send,
        submit_prepared_outbox_smtp,
    },
    smtp::{OutgoingEmail, build_mime_message},
    sync::{SyncMode, sync_account_imap_with_cancel},
};
use rustyfox_storage::{McpAuditRecord, SendSlotReservation, eml_store::hex_sha256};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    approval::{
        ApprovalDecision, ApprovalKind, ApprovalRequestPayload, compute_delete_approval_hash,
        compute_divergence_approval_hash, compute_send_approval_hash,
    },
    events::MailboxChangeEvent,
};

use super::{
    McpContext, StoreOpenError, parse_tool_input, require_non_empty_param,
    authz::AuthzError,
    schema::{
        DeleteMessageInput, DeleteMessageOutput, ForwardEmailInput, MoveMessageInput,
        MoveMessageOutput, ReplyEmailInput, ResolveSyncDivergenceInput, SendEmailInput,
        SendEmailResultOutput, SyncNowInput,
    },
};

fn to_tool_payload<T: serde::Serialize>(val: T) -> Result<Value, (i32, String)> {
    serde_json::to_value(val).map_err(|e| (-32000, format!("JSON serialization error: {e}")))
}

#[allow(clippy::too_many_arguments)]
async fn await_approval_or_audit(
    ctx: &McpContext,
    tool_name: &str,
    account_id: Option<&str>,
    args: &Value,
    payload: ApprovalRequestPayload,
    timeout_secs: u32,
    cancel: Option<CancellationToken>,
    suggest_create_draft: bool,
) -> Result<Result<(), Value>, (i32, String)> {
    let Some(ref broker) = ctx.approval_broker else {
        let ctx_a = ctx.clone();
        let tool_a = tool_name.to_string();
        let aid_a = account_id.map(ToString::to_string);
        let args_a = args.clone();
        tokio::task::spawn_blocking(move || -> Result<(), (i32, String)> {
            let (store, _) = ctx_a.open_stores().map_err(|e| (-32000, e))?;
            super::audit(
                &store,
                &ctx_a,
                &tool_a,
                aid_a.as_deref(),
                &args_a,
                false,
                "approval_unavailable",
                "desktop_not_running",
            )
        })
        .await
        .map_err(|e| (-32000, e.to_string()))??;

        let msg = if suggest_create_draft {
            "approval_unavailable: This action requires interactive desktop approval, but RustyFox desktop is not running. Use create_draft instead."
        } else {
            "approval_unavailable: This action requires interactive desktop approval, but RustyFox desktop is not running."
        };
        return Ok(Err(super::tool_err(msg)));
    };

    let decision = broker
        .submit_and_wait(payload, Duration::from_secs(u64::from(timeout_secs)), cancel)
        .await;
    if decision == ApprovalDecision::Approved {
        return Ok(Ok(()));
    }

    let (outcome, detail, user_msg) = match decision {
        ApprovalDecision::Rejected => (
            "approval_rejected",
            "rejected_by_user",
            "Approval denied: the user rejected this action in RustyFox.",
        ),
        ApprovalDecision::TimedOut => (
            "approval_timed_out",
            "approval_timeout",
            "Approval timed out before confirmation in RustyFox.",
        ),
        ApprovalDecision::Cancelled => (
            "approval_cancelled",
            "request_cancelled",
            "Approval request was cancelled.",
        ),
        ApprovalDecision::QueueFull => (
            "approval_queue_full",
            "max_pending_approvals",
            "Too many pending approval requests (max 3). Wait for the user to respond and retry.",
        ),
        ApprovalDecision::DuplicatePending => (
            "approval_duplicate",
            "duplicate_pending_hash",
            "An identical approval request is already awaiting user confirmation.",
        ),
        ApprovalDecision::Approved => unreachable!(),
    };

    let ctx_a = ctx.clone();
    let tool_a = tool_name.to_string();
    let aid_a = account_id.map(ToString::to_string);
    let args_a = args.clone();
    tokio::task::spawn_blocking(move || -> Result<(), (i32, String)> {
        let (store, _) = ctx_a.open_stores().map_err(|e| (-32000, e))?;
        super::audit(
            &store,
            &ctx_a,
            &tool_a,
            aid_a.as_deref(),
            &args_a,
            false,
            outcome,
            detail,
        )
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    Ok(Err(super::tool_err(user_msg)))
}

pub(super) async fn handle_sync_now(
    ctx: &McpContext,
    args: &Value,
    include_structured: bool,
) -> Result<Value, (i32, String)> {
    const HINT: &str = "Expected `{ \"account_id\": \"<id>\", \"max_per_folder\": 200 }` (`account_id` must be non-empty; `max_per_folder` 1..=5000).";
    let input: SyncNowInput = parse_tool_input("sync_now", args, HINT)?;
    let account_id = require_non_empty_param("sync_now", "account_id", &input.account_id, HINT)?.to_string();
    let max_per_folder = input.max_per_folder.clamp(1, 5000) as usize;

    let ctx_a = ctx.clone();
    let args_a = args.clone();
    let aid_a = account_id.clone();
    let pre = tokio::task::spawn_blocking(move || -> Result<Result<(rustyfox_core::model::Account, String), Value>, (i32, String)> {
        let policy = ctx_a.load_policy();
        let (store, _) = match ctx_a.open_stores_checked() {
            Ok(pair) => pair,
            Err(StoreOpenError::MissingDataDir(msg)) => return Ok(Err(super::tool_err(msg))),
            Err(StoreOpenError::Other(msg)) => return Err((-32000, msg)),
        };
        if !policy.permissions.allow_read {
            super::audit(&store, &ctx_a, "sync_now", None, &args_a, false, "denied", "allow_read=false")?;
            return Ok(Err(super::tool_err("Policy denied: allow_read is disabled")));
        }
        if let Err(msg) = super::authz::authorize_account(&policy, &aid_a) {
            super::audit(&store, &ctx_a, "sync_now", Some(&aid_a), &args_a, false, "denied", "account not allowed")?;
            return Ok(Err(super::tool_err(msg)));
        }
        let Some(acct) = store
            .get_account(&aid_a)
            .map_err(|e| (-32000, e.to_string()))?
        else {
            return Ok(Err(super::tool_err(format!("Account not found: {aid_a}"))));
        };
        let secret = ctx_a.secret_for_account(&acct.id);
        Ok(Ok((acct, secret)))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let (acct, secret) = match pre {
        Ok(v) => v,
        Err(err_val) => return Ok(err_val),
    };

    let cancel_rx = ctx.sync_cancels.subscribe(&acct.id);
    if cancel_rx.is_cancelled() {
        return Ok(super::tool_err("IMAP sync cancelled because account is being deleted"));
    }

    let _global_guard = ctx.global_storage_lock.read().await;
    let _sync_guard = ctx.account_sync_lock(&acct.id).lock_owned().await;
    if cancel_rx.is_cancelled() {
        return Ok(super::tool_err("IMAP sync cancelled because account is being deleted"));
    }
    let ctx_sync = ctx.clone();
    let acct_clone = acct.clone();
    let res = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let (store, eml_store) = ctx_sync.open_stores()?;
        if store
            .get_account(&acct_clone.id)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err(format!("Account not found: {}", acct_clone.id));
        }
        rt.block_on(sync_account_imap_with_cancel(
            &store,
            &eml_store,
            &acct_clone,
            &secret,
            max_per_folder,
            SyncMode::Full,
            cancel_rx,
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| (-32000, e.to_string()))?;

    let mut change_evt: Option<MailboxChangeEvent> = None;
    let ctx_c = ctx.clone();
    let args_c = args.clone();
    let out = tokio::task::spawn_blocking(move || {
        let (store, _) = ctx_c.open_stores().map_err(|e| (-32000, e))?;
        match res {
            Ok(mut summary) => {
                let policy = ctx_c.load_policy();
                let maybe_evt = if summary.messages_fetched > 0
                    || !summary.newly_fetched_inbox_ids.is_empty()
                {
                    Some(MailboxChangeEvent {
                        account_id: summary.account_id.clone(),
                        newly_fetched_inbox_ids: summary.newly_fetched_inbox_ids.clone(),
                        messages_fetched: summary.messages_fetched,
                    })
                } else {
                    None
                };
                if let Some(cutoff) = super::authz::auth_hide_cutoff_ts(&policy) {
                    summary.newly_fetched_inbox_ids.retain(|mid| {
                        !store
                            .is_message_hidden_auth(mid, cutoff)
                            .unwrap_or(true)
                    });
                }
                super::audit(&store, &ctx_c, "sync_now", Some(&account_id), &args_c, true, "ok", "")?;
                Ok((super::tool_ok(json!(summary), include_structured), maybe_evt))
            }
            Err(e) => {
                super::audit(&store, &ctx_c, "sync_now", Some(&account_id), &args_c, true, "error", &e)?;
                Ok((super::tool_err(format!("IMAP sync failed: {e}")), None))
            }
        }
    })
    .await
    .map_err(|e| (-32000, e.to_string()))?;

    let (val, maybe_evt) = out?;
    change_evt = change_evt.or(maybe_evt);
    if let Some(evt) = change_evt {
        ctx.event_bus.publish(evt);
    }
    Ok(val)
}

struct ValidatedSend {
    acct: rustyfox_core::model::Account,
    outgoing: OutgoingEmail,
    content_hash: String,
    approval_payload: ApprovalRequestPayload,
    needs_approval: bool,
    approval_timeout_secs: u32,
}

struct PreparedSend {
    acct: rustyfox_core::model::Account,
    prepared: PreparedOutboxSend,
    audit_id: i64,
    secret: String,
}

pub(super) async fn handle_send_family(
    ctx: &McpContext,
    tool_name: &str,
    args: &Value,
    include_structured: bool,
    cancel: Option<CancellationToken>,
) -> Result<Value, (i32, String)> {
    // Phase A1: validate policy, account, recipients, MIME, outgoing warnings & canonical hash
    // without reserving send quota or holding a DB connection across approval wait.
    let ctx_a1 = ctx.clone();
    let tool_a1 = tool_name.to_string();
    let args_a1 = args.clone();
    let validated_res = tokio::task::spawn_blocking(
        move || -> Result<Result<ValidatedSend, Value>, (i32, String)> {
            let policy = ctx_a1.load_policy();
            let (store, eml_store) = match ctx_a1.open_stores_checked() {
                Ok(pair) => pair,
                Err(StoreOpenError::MissingDataDir(msg)) => return Ok(Err(super::tool_err(msg))),
                Err(StoreOpenError::Other(msg)) => return Err((-32000, msg)),
            };
            if policy.permissions.allow_send.is_denied() {
                super::audit(&store, &ctx_a1, &tool_a1, None, &args_a1, false, "denied", "allow_send=false")?;
                return Ok(Err(super::tool_err(
                    "Policy denied: allow_send is false. Use create_draft instead, or set allow_send=\"ask\" or true in RustyFox Settings.",
                )));
            }

            let (account_id, to, cc, subject, text_body, html_body, in_reply_to, references) = match tool_a1.as_str() {
                "send_email" => {
                    const HINT: &str = "Expected `{ \"account_id\": \"<id>\", \"to\": [\"a@example.test\"], \"cc\": [...], \"subject\": \"...\", \"text_body\": \"...\", \"html_body\": \"...\" }`.";
                    let input: SendEmailInput = parse_tool_input("send_email", &args_a1, HINT)?;
                    let account_id = require_non_empty_param("send_email", "account_id", &input.account_id, HINT)?.to_string();
                    if let Err(msg) = super::authz::authorize_account(&policy, &account_id) {
                        super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", "account not allowed")?;
                        return Ok(Err(super::tool_err(msg)));
                    }
                    (
                        account_id,
                        input.to.into_vec(),
                        input.cc.into_vec(),
                        input.subject,
                        input.text_body,
                        input.html_body,
                        None,
                        Vec::new(),
                    )
                }
                "reply_email" => {
                    if !policy.permissions.allow_read {
                        super::audit(&store, &ctx_a1, &tool_a1, None, &args_a1, false, "denied", "allow_read=false")?;
                        return Ok(Err(super::tool_err(
                            "Policy denied: allow_read is false; enable allow_read before replying to existing messages.",
                        )));
                    }
                    const HINT: &str = "Expected `{ \"message_id\": \"<id>\", \"text_body\": \"...\", \"html_body\": \"...\", \"reply_all\": false, \"cc\": [...] }`.";
                    let input: ReplyEmailInput = parse_tool_input("reply_email", &args_a1, HINT)?;
                    let mid = require_non_empty_param("reply_email", "message_id", &input.message_id, HINT)?;
                    let orig = match super::authz::authorize_message(&store, &policy, mid) {
                        Ok(d) => d,
                        Err(AuthzError::NotFound(_)) => {
                            return Ok(Err(super::tool_err(format!("Original message not found: {mid}"))));
                        }
                        Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                            super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", audit_detail)?;
                            return Ok(Err(super::tool_err(message)));
                        }
                        Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
                    };
                    let own_email = store
                        .get_account(&orig.header.account_id)
                        .map_err(|e| (-32000, e.to_string()))?
                        .map(|a| a.email)
                        .unwrap_or_default();
                    let extra_cc = input.cc.into_vec();
                    let reply = super::authz::compute_reply_targets(
                        &orig,
                        &eml_store,
                        &own_email,
                        input.reply_all,
                        &extra_cc,
                    );
                    (
                        orig.header.account_id,
                        reply.to,
                        reply.cc,
                        reply.subject,
                        input.text_body,
                        input.html_body,
                        reply.in_reply_to,
                        reply.references,
                    )
                }
                _ => {
                    if !policy.permissions.allow_read {
                        super::audit(&store, &ctx_a1, &tool_a1, None, &args_a1, false, "denied", "allow_read=false")?;
                        return Ok(Err(super::tool_err(
                            "Policy denied: allow_read is false; enable allow_read before forwarding existing messages.",
                        )));
                    }
                    const HINT: &str = "Expected `{ \"message_id\": \"<id>\", \"to\": [\"a@example.test\"], \"note\": \"...\" }`.";
                    let input: ForwardEmailInput = parse_tool_input("forward_email", &args_a1, HINT)?;
                    let mid = require_non_empty_param("forward_email", "message_id", &input.message_id, HINT)?;
                    let orig = match super::authz::authorize_message(&store, &policy, mid) {
                        Ok(d) => d,
                        Err(AuthzError::NotFound(_)) => {
                            return Ok(Err(super::tool_err(format!("Original message not found: {mid}"))));
                        }
                        Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                            super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", audit_detail)?;
                            return Ok(Err(super::tool_err(message)));
                        }
                        Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
                    };
                    let clean_orig_subj: String = orig
                        .header
                        .subject
                        .chars()
                        .filter(|c| !c.is_control())
                        .collect();
                    let note = input.note.unwrap_or_default();
                    let displayed_orig = rustyfox_core::display::display_text(&orig);
                    let body = format!(
                        "{note}\n\n------------------ Original ------------------\nFrom: {}\nSubject: {}\n\n{}",
                        orig.header.from_addr, clean_orig_subj, displayed_orig.text
                    );
                    (
                        orig.header.account_id,
                        input.to.into_vec(),
                        vec![],
                        format!("Fwd: {clean_orig_subj}"),
                        body,
                        None,
                        None,
                        Vec::new(),
                    )
                }
            };

            if to.is_empty() {
                super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", "empty_recipients")?;
                return Ok(Err(super::tool_err("At least one recipient in `to` is required")));
            }

            let total_recipients = to.len().saturating_add(cc.len());
            if total_recipients > policy.limits.max_recipients_per_send as usize {
                super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", "max_recipients_per_send")?;
                return Ok(Err(super::tool_err(format!(
                    "Recipient count ({total_recipients}) exceeds max_recipients_per_send ({})",
                    policy.limits.max_recipients_per_send
                ))));
            }

            for addr in to.iter().chain(cc.iter()) {
                match policy.is_recipient_domain_allowed(addr) {
                    Ok(true) => {}
                    Ok(false) => {
                        super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", "recipient_domain_not_allowed")?;
                        return Ok(Err(super::tool_err(format!(
                            "Policy denied: recipient domain is not in allowed_recipient_domains ({addr})"
                        ))));
                    }
                    Err(reason) => {
                        super::audit(&store, &ctx_a1, &tool_a1, Some(&account_id), &args_a1, false, "denied", "invalid_recipient")?;
                        return Ok(Err(super::tool_err(reason)));
                    }
                }
            }

            let Some(acct) = store
                .get_account(&account_id)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(Err(super::tool_err(format!("Account not found: {account_id}"))));
            };
            if acct.kind == rustyfox_core::model::AccountKind::LocalArchive {
                super::audit(&store, &ctx_a1, &tool_a1, Some(&acct.id), &args_a1, false, "denied", "local_archive_cannot_send")?;
                return Ok(Err(super::tool_err("Cannot send email from a LocalArchive (offline) account")));
            }

            let from_header = rustyfox_proto::smtp::format_from_header(&acct.display_name, &acct.email);
            let outgoing = OutgoingEmail {
                from: from_header.clone(),
                to: to.clone(),
                cc: cc.clone(),
                subject: subject.clone(),
                text_body: text_body.clone(),
                html_body: html_body.clone(),
                in_reply_to: in_reply_to.clone(),
                references: references.clone(),
                ..OutgoingEmail::default()
            };
            let built_mime = match build_mime_message(&outgoing) {
                Ok(msg) => msg,
                Err(e) => {
                    super::audit(&store, &ctx_a1, &tool_a1, Some(&acct.id), &args_a1, false, "mime_error", &e.to_string())?;
                    return Ok(Err(super::tool_err(format!("Invalid email payload: {e}"))));
                }
            };
            for env_rcpt in built_mime.envelope().to() {
                if !policy.is_domain_allowed(env_rcpt.domain()) {
                    super::audit(&store, &ctx_a1, &tool_a1, Some(&acct.id), &args_a1, false, "denied", "recipient_domain_not_allowed")?;
                    return Ok(Err(super::tool_err(format!(
                        "Policy denied: recipient domain is not in allowed_recipient_domains ({})",
                        env_rcpt
                    ))));
                }
            }

            let known_contacts: Vec<String> = store
                .list_contacts(None, None)
                .unwrap_or_default()
                .into_iter()
                .map(|c| c.email)
                .collect();
            let own_accounts: Vec<String> = store
                .list_accounts()
                .unwrap_or_default()
                .into_iter()
                .map(|a| a.email)
                .collect();
            let orig_visible = match in_reply_to.as_deref() {
                Some(mid) => store
                    .find_visible_participants_by_rfc_message_id(&acct.id, mid)
                    .unwrap_or_default(),
                None => Vec::new(),
            };
            let outgoing_warnings = evaluate_outgoing_warnings(
                &outgoing.to,
                &outgoing.cc,
                &outgoing.bcc,
                &known_contacts,
                &own_accounts,
                &orig_visible,
            );

            let att_hash_refs: Vec<(&str, &[u8])> = outgoing
                .attachments
                .iter()
                .map(|a| (a.filename.as_str(), a.bytes.as_slice()))
                .collect();
            let content_hash = compute_send_approval_hash(
                &acct.id,
                &outgoing.from,
                &outgoing.to,
                &outgoing.cc,
                &outgoing.bcc,
                &outgoing.subject,
                &outgoing.text_body,
                outgoing.html_body.as_deref(),
                outgoing.in_reply_to.as_deref(),
                &outgoing.references,
                &att_hash_refs,
            );
            let att_labels: Vec<String> = outgoing
                .attachments
                .iter()
                .map(|a| format!("{} ({} B)", a.filename, a.bytes.len()))
                .collect();
            let approval_payload = ApprovalRequestPayload {
                request_id: uuid::Uuid::new_v4().to_string(),
                kind: ApprovalKind::SendEmail,
                tool_name: tool_a1.clone(),
                content_hash: content_hash.clone(),
                account_id: acct.id.clone(),
                account_email: acct.email.clone(),
                created_at_ms: 0,
                expires_at_ms: 0,
                timeout_secs: policy.limits.approval_timeout_secs,
                from_addr: Some(from_header),
                to_addrs: outgoing.to.clone(),
                cc_addrs: outgoing.cc.clone(),
                bcc_addrs: outgoing.bcc.clone(),
                subject: outgoing.subject.clone(),
                text_body: Some(outgoing.text_body.clone()),
                html_body: outgoing.html_body.clone(),
                attachments: att_labels,
                outgoing_warnings,
                message_id: None,
                folder_name: None,
                permanent: false,
            };

            Ok(Ok(ValidatedSend {
                acct,
                outgoing,
                content_hash,
                approval_payload,
                needs_approval: policy.permissions.allow_send.is_ask(),
                approval_timeout_secs: policy.limits.approval_timeout_secs,
            }))
        },
    )
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let validated = match validated_res {
        Ok(v) => v,
        Err(err_val) => return Ok(err_val),
    };

    // Optional interactive desktop approval wait (zero DB connections / locks held).
    if validated.needs_approval
        && let Err(err_val) = await_approval_or_audit(
            ctx,
            tool_name,
            Some(&validated.acct.id),
            args,
            validated.approval_payload,
            validated.approval_timeout_secs,
            cancel,
            true,
        )
        .await?
    {
        return Ok(err_val);
    }

    // Phase A2: re-check live policy/account/limits/hash after approval, reserve rolling quota,
    // enqueue to persistent outbox, and claim `sending`.
    let ctx_a2 = ctx.clone();
    let tool_a2 = tool_name.to_string();
    let args_a2 = args.clone();
    let needs_recheck = validated.needs_approval;
    let expected_hash = validated.content_hash;
    let outgoing = validated.outgoing;
    let acct_id = validated.acct.id;
    let prep = tokio::task::spawn_blocking(
        move || -> Result<Result<PreparedSend, Value>, (i32, String)> {
            let policy = ctx_a2.load_policy();
            let (store, eml_store) = ctx_a2.open_stores().map_err(|e| (-32000, e))?;

            if needs_recheck {
                if policy.permissions.allow_send.is_denied() {
                    super::audit(&store, &ctx_a2, &tool_a2, Some(&acct_id), &args_a2, false, "denied", "policy_changed_during_approval")?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: allow_send was disabled before approval completed.",
                    )));
                }
                if let Err(msg) = super::authz::authorize_account(&policy, &acct_id) {
                    super::audit(&store, &ctx_a2, &tool_a2, Some(&acct_id), &args_a2, false, "denied", "account_disallowed_during_approval")?;
                    return Ok(Err(super::tool_err(msg)));
                }
                let total_rcpts = outgoing.to.len().saturating_add(outgoing.cc.len()).saturating_add(outgoing.bcc.len());
                if total_rcpts > policy.limits.max_recipients_per_send as usize {
                    super::audit(&store, &ctx_a2, &tool_a2, Some(&acct_id), &args_a2, false, "denied", "max_recipients_changed")?;
                    return Ok(Err(super::tool_err("Recipient count exceeds updated max_recipients_per_send")));
                }
                for addr in outgoing.to.iter().chain(outgoing.cc.iter()).chain(outgoing.bcc.iter()) {
                    if !matches!(policy.is_recipient_domain_allowed(addr), Ok(true)) {
                        super::audit(&store, &ctx_a2, &tool_a2, Some(&acct_id), &args_a2, false, "denied", "domain_disallowed_during_approval")?;
                        return Ok(Err(super::tool_err(format!(
                            "Policy denied: recipient domain is no longer allowed ({addr})"
                        ))));
                    }
                }
                let att_refs: Vec<(&str, &[u8])> = outgoing
                    .attachments
                    .iter()
                    .map(|a| (a.filename.as_str(), a.bytes.as_slice()))
                    .collect();
                let recomputed = compute_send_approval_hash(
                    &acct_id,
                    &outgoing.from,
                    &outgoing.to,
                    &outgoing.cc,
                    &outgoing.bcc,
                    &outgoing.subject,
                    &outgoing.text_body,
                    outgoing.html_body.as_deref(),
                    outgoing.in_reply_to.as_deref(),
                    &outgoing.references,
                    &att_refs,
                );
                if recomputed != expected_hash {
                    super::audit(&store, &ctx_a2, &tool_a2, Some(&acct_id), &args_a2, false, "denied", "approval_hash_mismatch")?;
                    return Ok(Err(super::tool_err("Approval hash verification failed")));
                }
            }

            let Some(acct) = store
                .get_account(&acct_id)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(Err(super::tool_err(format!("Account not found: {acct_id}"))));
            };
            if acct.kind == rustyfox_core::model::AccountKind::LocalArchive {
                super::audit(&store, &ctx_a2, &tool_a2, Some(&acct.id), &args_a2, false, "denied", "local_archive_cannot_send")?;
                return Ok(Err(super::tool_err("Cannot send email from a LocalArchive (offline) account")));
            }

            let args_digest = hex_sha256(args_a2.to_string().as_bytes());
            let now_ts = Utc::now().timestamp();
            let reservation = store
                .reserve_mcp_send_slot(
                    now_ts - 3600,
                    policy.limits.max_sends_per_hour,
                    &McpAuditRecord {
                        ts: now_ts,
                        transport: &ctx_a2.transport_name,
                        tool_name: &tool_a2,
                        account_id: Some(&acct.id),
                        args_digest: &args_digest[..16],
                        allowed: true,
                        outcome: "pending",
                        detail: "sending",
                    },
                )
                .map_err(|e| (-32000, format!("Audit quota reservation failed: {e}")))?;

            let audit_id = match reservation {
                SendSlotReservation::Reserved { audit_id } => audit_id,
                SendSlotReservation::RateLimited { recent_sends } => {
                    return Ok(Err(super::tool_err(format!(
                        "Rate limit exceeded: {recent_sends}/{} sends in the past hour",
                        policy.limits.max_sends_per_hour
                    ))));
                }
            };

            let outbox = match enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing, None, 0, false) {
                Ok(row) => row,
                Err(e) => {
                    let _ = store.update_mcp_audit_outcome(audit_id, false, "outbox_error", &e.to_string());
                    return Ok(Err(super::tool_err(format!("Outbox prepare failed: {e}"))));
                }
            };
            let prepared = match prepare_outbox_send(&store, &eml_store, &outbox.id) {
                Ok(p) => p,
                Err(e) => {
                    let err_msg = e.to_string();
                    if !matches!(e, OutboxError::NotScheduled(_)) {
                        let _ = store.mark_scheduled_outbox_failed(&outbox.id, &err_msg);
                    }
                    let _ = store.update_mcp_audit_outcome(audit_id, false, "outbox_error", &err_msg);
                    return Ok(Err(super::tool_err(format!("Outbox claim failed: {err_msg}"))));
                }
            };

            let secret = ctx_a2.secret_for_account(&acct.id);
            Ok(Ok(PreparedSend {
                acct,
                prepared,
                audit_id,
                secret,
            }))
        },
    )
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let PreparedSend {
        acct,
        prepared,
        audit_id,
        secret,
    } = match prep {
        Ok(p) => p,
        Err(err_val) => return Ok(err_val),
    };

    // Phase B (network await with zero SQLite connection held)
    let (mode, smtp_outcome) =
        submit_prepared_outbox_smtp(&acct, &secret, &prepared, false).await;
    let smtp_accepted = matches!(smtp_outcome, rustyfox_proto::smtp::SmtpDeliveryOutcome::Accepted);
    let fallback_outbox_id = prepared.outbox.id.clone();
    let fallback_rfc_mid = prepared.outbox.rfc_message_id.clone();

    // Phase C (re-open store inside spawn_blocking to persist outbox state + SSOT Sent copy + audit).
    // Once SMTP accepted, NEVER return an error or JSON-RPC failure (would cause agent duplicate resend).
    let ctx_c = ctx.clone();
    let acct_for_append = acct.clone();
    let has_secret = !secret.trim().is_empty();
    let phase_c_join = tokio::task::spawn_blocking(
        move || -> Result<PhaseCOutcome, (i32, String)> {
            finalize_mcp_send_phase_c(
                || ctx_c.open_stores(),
                &acct,
                &prepared,
                audit_id,
                mode,
                smtp_outcome,
                has_secret,
                include_structured,
            )
        },
    )
    .await;

    let phase_c = match phase_c_join {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(err)) if !smtp_accepted => return Err(err),
        Ok(Err((_, err_msg))) => {
            eprintln!("[mcp-outbox] SMTP accepted {fallback_outbox_id}, post-accept error suppressed: {err_msg}");
            let payload = serde_json::to_value(SendEmailResultOutput {
                status: "sent".to_string(),
                message_id: fallback_rfc_mid,
                eml_rel_path: String::new(),
            })
            .map_err(|e| (-32000, format!("JSON serialization error: {e}")))?;
            Ok((super::tool_ok(payload, include_structured), fallback_outbox_id, false))
        }
        Err(join_err) if !smtp_accepted => return Err((-32000, join_err.to_string())),
        Err(join_err) => {
            eprintln!("[mcp-outbox] SMTP accepted {fallback_outbox_id}, finalize task error suppressed: {join_err}");
            let payload = serde_json::to_value(SendEmailResultOutput {
                status: "sent".to_string(),
                message_id: fallback_rfc_mid,
                eml_rel_path: String::new(),
            })
            .map_err(|e| (-32000, format!("JSON serialization error: {e}")))?;
            Ok((super::tool_ok(payload, include_structured), fallback_outbox_id, false))
        }
    };

    let (ok_val, outbox_id, needs_append) = match phase_c {
        Ok(v) => v,
        Err(err_val) => return Ok(err_val),
    };

    // Phase D: claim append lease -> Message-ID dedup IMAP APPEND -> mark sent_copy_saved
    // (on transient error, lease is released so next sync finishes uploading Sent copy).
    // When running inside the long-lived desktop HTTP server, spawn Phase D in the background so
    // HTTP/stdio clients receive the send confirmation immediately after SMTP acceptance and
    // local Sent persistence without risking a proxy timeout & duplicate agent retry.
    if needs_append {
        let ctx_d = ctx.clone();
        let acct_d = acct_for_append.clone();
        let secret_d = secret;
        let oid_d = outbox_id.clone();
        let append_fut = async move {
            let ctx_d1 = ctx_d.clone();
            let acct_d1 = acct_d.clone();
            let oid_d1 = oid_d.clone();
            let prep_append = tokio::task::spawn_blocking(move || {
                let (store, eml_store) = ctx_d1.open_stores().ok()?;
                prepare_outbox_append(&store, &eml_store, &acct_d1, &oid_d1, false).ok().flatten()
            })
            .await
            .ok()
            .flatten();
            if let Some(pa) = prep_append {
                let append_res = imap_append_message_dedup(
                    &acct_d,
                    &secret_d,
                    &pa.target_folder,
                    &pa.rfc_message_id,
                    &pa.raw_eml,
                    true,
                )
                .await;
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok((store, eml_store)) = ctx_d.open_stores() {
                        let _ = finalize_outbox_append(&store, &eml_store, &pa, append_res);
                    }
                })
                .await;
            }
        };
        if ctx.transport_name == "http" {
            tokio::spawn(append_fut);
        } else {
            append_fut.await;
        }
    }

    Ok(ok_val)
}

pub(super) async fn handle_delete_message(
    ctx: &McpContext,
    args: &Value,
    include_structured: bool,
    cancel: Option<CancellationToken>,
) -> Result<Value, (i32, String)> {
    const HINT: &str = "Expected `{ \"message_id\": \"<id>\", \"permanent\": false }` (`message_id` must be non-empty; `permanent` is boolean).";
    let input: DeleteMessageInput = parse_tool_input("delete_message", args, HINT)?;
    let mid = require_non_empty_param("delete_message", "message_id", &input.message_id, HINT)?.to_string();
    let permanent = input.permanent;

    struct DeletePlan {
        account_id: String,
        delete_hash: String,
        needs_approval: bool,
        approval_timeout_secs: u32,
        approval_payload: ApprovalRequestPayload,
    }

    let ctx_1 = ctx.clone();
    let args_1 = args.clone();
    let mid_1 = mid.clone();
    let plan_res = tokio::task::spawn_blocking(move || -> Result<Result<DeletePlan, Value>, (i32, String)> {
        let policy = ctx_1.load_policy();
        let (store, _) = match ctx_1.open_stores_checked() {
            Ok(pair) => pair,
            Err(StoreOpenError::MissingDataDir(msg)) => return Ok(Err(super::tool_err(msg))),
            Err(StoreOpenError::Other(msg)) => return Err((-32000, msg)),
        };
        if policy.permissions.allow_delete.is_denied() {
            super::audit(&store, &ctx_1, "delete_message", None, &args_1, false, "denied", "allow_delete=false")?;
            return Ok(Err(super::tool_err("Policy denied: delete requires allow_delete=\"ask\" or true in RustyFox Settings")));
        }
        if permanent && policy.permissions.allow_permanent_delete.is_denied() {
            super::audit(&store, &ctx_1, "delete_message", None, &args_1, false, "denied", "allow_permanent_delete=false")?;
            return Ok(Err(super::tool_err("Policy denied: permanent delete requires allow_permanent_delete=\"ask\" or true in RustyFox Settings")));
        }
        let detail = match super::authz::authorize_message(&store, &policy, &mid_1) {
            Ok(d) => d,
            Err(AuthzError::NotFound(msg)) => return Ok(Err(super::tool_err(msg))),
            Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                super::audit(&store, &ctx_1, "delete_message", Some(&account_id), &args_1, false, "denied", audit_detail)?;
                return Ok(Err(super::tool_err(message)));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        let acct_email = store
            .get_account(&detail.header.account_id)
            .ok()
            .flatten()
            .map(|a| a.email)
            .unwrap_or_default();
        let folder_name = store
            .get_folder(&detail.header.folder_id)
            .ok()
            .flatten()
            .map(|f| f.display_name)
            .unwrap_or_else(|| detail.header.folder_id.clone());
        let delete_hash = compute_delete_approval_hash(
            &mid_1,
            &detail.header.content_sha256,
            &detail.header.folder_id,
            permanent,
        );
        let needs_approval = policy.permissions.allow_delete.is_ask()
            || (permanent && policy.permissions.allow_permanent_delete.is_ask());
        let approval_payload = ApprovalRequestPayload {
            request_id: uuid::Uuid::new_v4().to_string(),
            kind: if permanent {
                ApprovalKind::DeleteMessagePermanently
            } else {
                ApprovalKind::DeleteMessage
            },
            tool_name: "delete_message".to_string(),
            content_hash: delete_hash.clone(),
            account_id: detail.header.account_id.clone(),
            account_email: acct_email,
            created_at_ms: 0,
            expires_at_ms: 0,
            timeout_secs: policy.limits.approval_timeout_secs,
            from_addr: Some(detail.header.from_addr.clone()),
            to_addrs: vec![detail.header.to_addrs.clone()],
            cc_addrs: if detail.header.cc_addrs.trim().is_empty() {
                vec![]
            } else {
                vec![detail.header.cc_addrs.clone()]
            },
            bcc_addrs: vec![],
            subject: detail.header.subject.clone(),
            text_body: Some(detail.header.snippet.clone()),
            html_body: None,
            attachments: detail.attachments.iter().map(|a| a.filename.clone()).collect(),
            outgoing_warnings: vec![],
            message_id: Some(mid_1),
            folder_name: Some(folder_name),
            permanent,
        };
        Ok(Ok(DeletePlan {
            account_id: detail.header.account_id,
            delete_hash,
            needs_approval,
            approval_timeout_secs: policy.limits.approval_timeout_secs,
            approval_payload,
        }))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let plan = match plan_res {
        Ok(p) => p,
        Err(err_val) => return Ok(err_val),
    };

    if plan.needs_approval
        && let Err(err_val) = await_approval_or_audit(
            ctx,
            "delete_message",
            Some(&plan.account_id),
            args,
            plan.approval_payload,
            plan.approval_timeout_secs,
            cancel,
            false,
        )
        .await?
    {
        return Ok(err_val);
    }

    let ctx_2 = ctx.clone();
    let args_2 = args.clone();
    let expected_hash = plan.delete_hash;
    let recheck = plan.needs_approval;
    tokio::task::spawn_blocking(move || -> Result<Value, (i32, String)> {
        let policy = ctx_2.load_policy();
        let (store, eml_store) = ctx_2.open_stores().map_err(|e| (-32000, e))?;
        if recheck
            && (policy.permissions.allow_delete.is_denied()
                || (permanent && policy.permissions.allow_permanent_delete.is_denied()))
        {
            super::audit(&store, &ctx_2, "delete_message", Some(&plan.account_id), &args_2, false, "denied", "policy_changed_during_approval")?;
            return Ok(super::tool_err("Policy denied: delete permission was disabled before approval completed."));
        }
        let detail = match super::authz::authorize_message(&store, &policy, &mid) {
            Ok(d) => d,
            Err(AuthzError::NotFound(msg)) => return Ok(super::tool_err(msg)),
            Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                super::audit(&store, &ctx_2, "delete_message", Some(&account_id), &args_2, false, "denied", audit_detail)?;
                return Ok(super::tool_err(message));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        if recheck {
            let current_hash = compute_delete_approval_hash(
                &mid,
                &detail.header.content_sha256,
                &detail.header.folder_id,
                permanent,
            );
            if current_hash != expected_hash {
                super::audit(&store, &ctx_2, "delete_message", Some(&detail.header.account_id), &args_2, false, "stale_target", "message_changed_during_approval")?;
                return Ok(super::tool_err("Approval invalidated: message changed or moved before execution."));
            }
        }
        let src_folder = store
            .get_folder(&detail.header.folder_id)
            .map_err(|e| (-32000, e.to_string()))?;
        let ok = |val: Value| super::tool_ok(val, include_structured);
        if permanent {
            store.begin_tx().map_err(|e| (-32000, e.to_string()))?;
            let tx_res = (|| -> Result<Option<(String, String)>, String> {
                let del = store
                    .delete_message_db_only(&mid)
                    .map_err(|e| e.to_string())?;
                if del.is_some() {
                    super::authz::enqueue_imap_writeback_if_online(
                        &store,
                        &detail.header.account_id,
                        &mid,
                        "delete_permanent",
                        src_folder.as_ref(),
                        None,
                        detail.header.imap_uid,
                        "{}",
                    )?;
                }
                Ok(del)
            })();
            match tx_res {
                Ok(del) => {
                    store.commit_tx().map_err(|e| (-32000, e.to_string()))?;
                    if let Some((folder_id, eml_rel)) = del {
                        if !eml_rel.is_empty() {
                            let _ = eml_store.delete_eml(&eml_rel);
                        }
                        let _ = store.refresh_folder_unread_count(&folder_id);
                    }
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err((-32000, e));
                }
            }
            super::audit(&store, &ctx_2, "delete_message", Some(&detail.header.account_id), &args_2, true, "deleted_permanent", &mid)?;
            Ok(ok(to_tool_payload(DeleteMessageOutput {
                deleted: true,
                permanent: true,
                message_id: Some(mid),
                trash_folder_id: None,
            })?))
        } else {
            let resolved_trash = store
                .resolve_or_create_role_folder(&detail.header.account_id, FolderRole::Trash)
                .map_err(|e| (-32000, e.to_string()))?;
            let trash = resolved_trash.folder;
            let move_payload = if resolved_trash.needs_remote_create {
                r#"{"ensure_target_folder":true}"#
            } else {
                "{}"
            };
            store.begin_tx().map_err(|e| (-32000, e.to_string()))?;
            let tx_res = (|| -> Result<Option<rustyfox_storage::PendingEmlMove>, String> {
                let (moved, mv_plan) = store
                    .move_message_db_only(&mid, &trash.id, true)
                    .map_err(|e| e.to_string())?;
                if moved {
                    super::authz::enqueue_imap_writeback_if_online(
                        &store,
                        &detail.header.account_id,
                        &mid,
                        "move",
                        src_folder.as_ref(),
                        Some(&trash),
                        detail.header.imap_uid,
                        move_payload,
                    )?;
                }
                Ok(mv_plan)
            })();
            match tx_res {
                Ok(mv_plan) => {
                    store.commit_tx().map_err(|e| (-32000, e.to_string()))?;
                    if let Some(mv) = mv_plan {
                        store.apply_pending_eml_moves(&[mv]);
                    }
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err((-32000, e));
                }
            }
            super::audit(&store, &ctx_2, "delete_message", Some(&detail.header.account_id), &args_2, true, "moved_to_trash", &mid)?;
            Ok(ok(to_tool_payload(DeleteMessageOutput {
                deleted: true,
                permanent: false,
                message_id: None,
                trash_folder_id: Some(trash.id),
            })?))
        }
    })
    .await
    .map_err(|e| (-32000, e.to_string()))?
}

pub(super) async fn handle_move_message(
    ctx: &McpContext,
    args: &Value,
    include_structured: bool,
    cancel: Option<CancellationToken>,
) -> Result<Value, (i32, String)> {
    const HINT: &str = "Expected `{ \"message_id\": \"<id>\", \"target_folder_id\": \"<folder_id>\" }` (both non-empty strings).";
    let input: MoveMessageInput = parse_tool_input("move_message", args, HINT)?;
    let _ = require_non_empty_param("move_message", "message_id", &input.message_id, HINT)?;
    let _ = require_non_empty_param("move_message", "target_folder_id", &input.target_folder_id, HINT)?;

    struct MovePlan {
        account_id: String,
        target_is_trash: bool,
        delete_hash: Option<String>,
        needs_approval: bool,
        approval_timeout_secs: u32,
        approval_payload: Option<ApprovalRequestPayload>,
    }

    let ctx_1 = ctx.clone();
    let args_1 = args.clone();
    let input_1 = MoveMessageInput {
        message_id: input.message_id.clone(),
        target_folder_id: input.target_folder_id.clone(),
    };
    let plan_res = tokio::task::spawn_blocking(move || -> Result<Result<MovePlan, Value>, (i32, String)> {
        let policy = ctx_1.load_policy();
        let (store, _) = match ctx_1.open_stores_checked() {
            Ok(pair) => pair,
            Err(StoreOpenError::MissingDataDir(msg)) => return Ok(Err(super::tool_err(msg))),
            Err(StoreOpenError::Other(msg)) => return Err((-32000, msg)),
        };
        if !policy.permissions.allow_move_archive_label {
            super::audit(&store, &ctx_1, "move_message", None, &args_1, false, "denied", "allow_move_archive_label=false")?;
            return Ok(Err(super::tool_err("Policy denied: enable allow_move_archive_label in RustyFox Settings")));
        }
        let detail = match super::authz::authorize_message(&store, &policy, &input_1.message_id) {
            Ok(d) => d,
            Err(AuthzError::NotFound(msg)) => {
                super::audit(&store, &ctx_1, "move_message", None, &args_1, true, "not_found", &input_1.message_id)?;
                return Ok(Err(super::tool_err(msg)));
            }
            Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                super::audit(&store, &ctx_1, "move_message", Some(&account_id), &args_1, false, "denied", audit_detail)?;
                return Ok(Err(super::tool_err(message)));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        let target_folder = match super::authz::authorize_folder(&store, &policy, &input_1.target_folder_id) {
            Ok(f) => f,
            Err(AuthzError::NotFound(msg)) => {
                super::audit(&store, &ctx_1, "move_message", Some(&detail.header.account_id), &args_1, true, "not_found", &input_1.target_folder_id)?;
                return Ok(Err(super::tool_err(msg)));
            }
            Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                super::audit(&store, &ctx_1, "move_message", Some(&account_id), &args_1, false, "denied", audit_detail)?;
                return Ok(Err(super::tool_err(message)));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        if target_folder.account_id != detail.header.account_id {
            super::audit(&store, &ctx_1, "move_message", Some(&detail.header.account_id), &args_1, false, "denied", "cross-account move denied")?;
            return Ok(Err(super::tool_err("Policy denied: target folder belongs to a different account")));
        }
        let target_is_trash = store
            .effective_folder_role(&target_folder)
            .map_err(|e| (-32000, e.to_string()))?
            == FolderRole::Trash;
        if target_is_trash && policy.permissions.allow_delete.is_denied() {
            super::audit(&store, &ctx_1, "move_message", Some(&detail.header.account_id), &args_1, false, "denied", "allow_delete=false for trash move")?;
            return Ok(Err(super::tool_err("Policy denied: moving to Trash requires allow_delete=\"ask\" or true in RustyFox Settings")));
        }
        let needs_approval = target_is_trash && policy.permissions.allow_delete.is_ask();
        let (delete_hash, approval_payload) = if needs_approval {
            let hash = compute_delete_approval_hash(
                &input_1.message_id,
                &detail.header.content_sha256,
                &detail.header.folder_id,
                false,
            );
            let acct_email = store
                .get_account(&detail.header.account_id)
                .ok()
                .flatten()
                .map(|a| a.email)
                .unwrap_or_default();
            let folder_name = store
                .get_folder(&detail.header.folder_id)
                .ok()
                .flatten()
                .map(|f| f.display_name)
                .unwrap_or_else(|| detail.header.folder_id.clone());
            let payload = ApprovalRequestPayload {
                request_id: uuid::Uuid::new_v4().to_string(),
                kind: ApprovalKind::DeleteMessage,
                tool_name: "move_message".to_string(),
                content_hash: hash.clone(),
                account_id: detail.header.account_id.clone(),
                account_email: acct_email,
                created_at_ms: 0,
                expires_at_ms: 0,
                timeout_secs: policy.limits.approval_timeout_secs,
                from_addr: Some(detail.header.from_addr.clone()),
                to_addrs: vec![detail.header.to_addrs.clone()],
                cc_addrs: vec![],
                bcc_addrs: vec![],
                subject: detail.header.subject.clone(),
                text_body: Some(detail.header.snippet.clone()),
                html_body: None,
                attachments: detail.attachments.iter().map(|a| a.filename.clone()).collect(),
                outgoing_warnings: vec![],
                message_id: Some(input_1.message_id),
                folder_name: Some(folder_name),
                permanent: false,
            };
            (Some(hash), Some(payload))
        } else {
            (None, None)
        };
        Ok(Ok(MovePlan {
            account_id: detail.header.account_id,
            target_is_trash,
            delete_hash,
            needs_approval,
            approval_timeout_secs: policy.limits.approval_timeout_secs,
            approval_payload,
        }))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let plan = match plan_res {
        Ok(p) => p,
        Err(err_val) => return Ok(err_val),
    };

    if plan.needs_approval
        && let Some(payload) = plan.approval_payload
        && let Err(err_val) = await_approval_or_audit(
            ctx,
            "move_message",
            Some(&plan.account_id),
            args,
            payload,
            plan.approval_timeout_secs,
            cancel,
            false,
        )
        .await?
    {
        return Ok(err_val);
    }

    let ctx_2 = ctx.clone();
    let args_2 = args.clone();
    tokio::task::spawn_blocking(move || -> Result<Value, (i32, String)> {
        let policy = ctx_2.load_policy();
        let (store, _) = ctx_2.open_stores().map_err(|e| (-32000, e))?;
        if plan.needs_approval
            && (!policy.permissions.allow_move_archive_label
                || (plan.target_is_trash && policy.permissions.allow_delete.is_denied()))
        {
            super::audit(&store, &ctx_2, "move_message", Some(&plan.account_id), &args_2, false, "denied", "policy_changed_during_approval")?;
            return Ok(super::tool_err("Policy denied: permissions changed before approval completed."));
        }
        let detail = match super::authz::authorize_message(&store, &policy, &input.message_id) {
            Ok(d) => d,
            Err(AuthzError::NotFound(msg)) => return Ok(super::tool_err(msg)),
            Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                super::audit(&store, &ctx_2, "move_message", Some(&account_id), &args_2, false, "denied", audit_detail)?;
                return Ok(super::tool_err(message));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        let target_folder = match super::authz::authorize_folder(&store, &policy, &input.target_folder_id) {
            Ok(f) => f,
            Err(AuthzError::NotFound(msg)) => return Ok(super::tool_err(msg)),
            Err(AuthzError::Denied { account_id, message, audit_detail }) => {
                super::audit(&store, &ctx_2, "move_message", Some(&account_id), &args_2, false, "denied", audit_detail)?;
                return Ok(super::tool_err(message));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        if let Some(ref expected) = plan.delete_hash {
            let cur_hash = compute_delete_approval_hash(
                &input.message_id,
                &detail.header.content_sha256,
                &detail.header.folder_id,
                false,
            );
            if &cur_hash != expected {
                super::audit(&store, &ctx_2, "move_message", Some(&detail.header.account_id), &args_2, false, "stale_target", "message_changed_during_approval")?;
                return Ok(super::tool_err("Approval invalidated: message changed or moved before execution."));
            }
        }
        let src_folder = store
            .get_folder(&detail.header.folder_id)
            .map_err(|e| (-32000, e.to_string()))?;
        store.begin_tx().map_err(|e| (-32000, e.to_string()))?;
        let tx_res = (|| -> Result<(bool, Option<rustyfox_storage::PendingEmlMove>), String> {
            let (moved, mv_plan) = store
                .move_message_db_only(&input.message_id, &input.target_folder_id, true)
                .map_err(|e| e.to_string())?;
            if moved {
                let move_payload = if target_folder.uid_validity.is_none()
                    && target_folder.last_uid == 0
                    && !target_folder.imap_name.eq_ignore_ascii_case("INBOX")
                {
                    r#"{"ensure_target_folder":true}"#
                } else {
                    "{}"
                };
                super::authz::enqueue_imap_writeback_if_online(
                    &store,
                    &detail.header.account_id,
                    &input.message_id,
                    "move",
                    src_folder.as_ref(),
                    Some(&target_folder),
                    detail.header.imap_uid,
                    move_payload,
                )?;
            }
            Ok((moved, mv_plan))
        })();
        let moved = match tx_res {
            Ok((m, mv_plan)) => {
                store.commit_tx().map_err(|e| (-32000, e.to_string()))?;
                if let Some(mv) = mv_plan {
                    store.apply_pending_eml_moves(&[mv]);
                }
                m
            }
            Err(e) => {
                let _ = store.rollback_tx();
                return Err((-32000, e));
            }
        };
        super::audit(&store, &ctx_2, "move_message", Some(&detail.header.account_id), &args_2, true, "ok", &input.target_folder_id)?;
        Ok(super::tool_ok(
            to_tool_payload(MoveMessageOutput {
                moved,
                message_id: input.message_id,
                target_folder_id: input.target_folder_id,
            })?,
            include_structured,
        ))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))?
}

type PhaseCOutcome = Result<(Value, String, bool), Value>;

#[allow(clippy::too_many_arguments)]
fn finalize_mcp_send_phase_c<F>(
    mut open_stores_fn: F,
    acct: &rustyfox_core::model::Account,
    prepared: &rustyfox_proto::outbox::PreparedOutboxSend,
    audit_id: i64,
    mode: &'static str,
    smtp_outcome: rustyfox_proto::smtp::SmtpDeliveryOutcome,
    has_secret: bool,
    include_structured: bool,
) -> Result<PhaseCOutcome, (i32, String)>
where
    F: FnMut() -> Result<(rustyfox_storage::PooledStorage, rustyfox_storage::EmlStore), String>,
{
    let smtp_accepted = matches!(smtp_outcome, rustyfox_proto::smtp::SmtpDeliveryOutcome::Accepted);
    let mut last_open_err = None;
    let mut stores_opt = None;
    for attempt in 0..3 {
        match open_stores_fn() {
            Ok(pair) => {
                stores_opt = Some(pair);
                break;
            }
            Err(e) => {
                last_open_err = Some(e);
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
    let (store, eml_store) = match stores_opt {
        Some(pair) => pair,
        None => {
            let err_msg = last_open_err.unwrap_or_else(|| "open_stores failed".to_string());
            if smtp_accepted {
                eprintln!(
                    "[mcp-outbox] SMTP accepted {}, local open_stores failed after retries: {err_msg}",
                    prepared.outbox.id
                );
                let payload = serde_json::to_value(SendEmailResultOutput {
                    status: "sent".to_string(),
                    message_id: prepared.outbox.rfc_message_id.clone(),
                    eml_rel_path: String::new(),
                })
                .map_err(|e| (-32000, format!("JSON serialization error: {e}")))?;
                return Ok(Ok((
                    super::tool_ok(payload, include_structured),
                    prepared.outbox.id.clone(),
                    false,
                )));
            }
            return Err((-32000, err_msg));
        }
    };
    match finalize_outbox_smtp_outcome(
        &store,
        &eml_store,
        acct,
        prepared,
        mode,
        smtp_outcome,
        has_secret,
        false,
        false,
    ) {
        Ok(report) => {
            let mid = report
                .sent_message_id
                .clone()
                .unwrap_or_else(|| report.outbox_id.clone());
            let rel = report.sent_eml_rel_path.clone().unwrap_or_default();
            if let Err(e) = store.update_mcp_audit_outcome(audit_id, true, "sent", &mid) {
                eprintln!(
                    "[mcp-outbox] SMTP accepted {}, audit update deferred: {e}",
                    report.outbox_id
                );
            }
            let payload = serde_json::to_value(SendEmailResultOutput {
                status: "sent".to_string(),
                message_id: mid,
                eml_rel_path: rel,
            })
            .map_err(|e| (-32000, format!("JSON serialization error: {e}")))?;
            Ok(Ok((
                super::tool_ok(payload, include_structured),
                report.outbox_id,
                report.needs_background_append,
            )))
        }
        Err(OutboxError::Unknown(err_text)) => {
            // Keep `allowed = true` so indeterminate sends still consume the rolling hourly send
            // quota and cannot be abused to bypass `max_sends_per_hour`.
            let _ = store.update_mcp_audit_outcome(audit_id, true, "unknown", &err_text);
            Ok(Err(super::tool_err(format!(
                "SMTP delivery outcome unknown (connection interrupted after submission; do not auto-resend): {err_text}"
            ))))
        }
        Err(e) => {
            let err_text = e.to_string();
            let _ = store.update_mcp_audit_outcome(audit_id, false, "smtp_error", &err_text);
            Ok(Err(super::tool_err(format!("SMTP send failed: {err_text}"))))
        }
    }
}

fn divergence_action_str(action: DivergenceResolutionAction) -> &'static str {
    match action {
        DivergenceResolutionAction::AcceptServer => "accept_server",
        DivergenceResolutionAction::KeepLocalArchive => "keep_local_archive",
        DivergenceResolutionAction::MergeUpload => "merge_upload",
    }
}

pub(super) async fn handle_resolve_sync_divergence(
    ctx: &McpContext,
    args: &Value,
    include_structured: bool,
    cancel: Option<CancellationToken>,
) -> Result<Value, (i32, String)> {
    const HINT: &str = "Expected `{ \"folder_id\": \"<id>\", \"action\": \"accept_server\" | \"keep_local_archive\" | \"merge_upload\" }`.";
    let input: ResolveSyncDivergenceInput = parse_tool_input("resolve_sync_divergence", args, HINT)?;
    let folder_id = require_non_empty_param("resolve_sync_divergence", "folder_id", &input.folder_id, HINT)?.to_string();
    let action = input.action;
    let action_str = divergence_action_str(action);

    struct ResolvePlan {
        account_id: String,
        detected_at: i64,
        updated_at: i64,
        missing_count: u32,
        approval_timeout_secs: u32,
        approval_payload: ApprovalRequestPayload,
    }

    let ctx_1 = ctx.clone();
    let args_1 = args.clone();
    let fid_1 = folder_id.clone();
    let plan_res = tokio::task::spawn_blocking(move || -> Result<Result<ResolvePlan, Value>, (i32, String)> {
        let policy = ctx_1.load_policy();
        let (store, _) = match ctx_1.open_stores_checked() {
            Ok(pair) => pair,
            Err(StoreOpenError::MissingDataDir(msg)) => return Ok(Err(super::tool_err(msg))),
            Err(StoreOpenError::Other(msg)) => return Err((-32000, msg)),
        };

        // Policy write-permission gate
        match action {
            DivergenceResolutionAction::AcceptServer => {
                if policy.permissions.allow_delete.is_denied() {
                    super::audit(&store, &ctx_1, "resolve_sync_divergence", None, &args_1, false, "denied", "allow_delete=false")?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: accept_server moves local-only mail to quarantine and requires allow_delete=\"ask\" or true in RustyFox Settings",
                    )));
                }
            }
            DivergenceResolutionAction::KeepLocalArchive | DivergenceResolutionAction::MergeUpload => {
                if !policy.permissions.allow_move_archive_label {
                    super::audit(&store, &ctx_1, "resolve_sync_divergence", None, &args_1, false, "denied", "allow_move_archive_label=false")?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: keep_local_archive and merge_upload require allow_move_archive_label=true in RustyFox Settings",
                    )));
                }
            }
        }

        let folder = match super::authz::authorize_folder(&store, &policy, &fid_1) {
            Ok(f) => f,
            Err(AuthzError::NotFound(msg)) => return Ok(Err(super::tool_err(msg))),
            Err(AuthzError::Denied { account_id, message, .. }) => {
                super::audit(&store, &ctx_1, "resolve_sync_divergence", Some(&account_id), &args_1, false, "denied", "account not allowed")?;
                return Ok(Err(super::tool_err(message)));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };

        let Some(div) = store
            .get_folder_sync_divergence(&fid_1)
            .map_err(|e| (-32000, e.to_string()))?
        else {
            return Ok(Err(super::tool_err(format!(
                "No pending sync divergence found for folder `{fid_1}`."
            ))));
        };

        let acct_email = store
            .get_account(&folder.account_id)
            .ok()
            .flatten()
            .map(|a| a.email)
            .unwrap_or_default();
        let preview = store.preview_divergence_merge(&fid_1).ok();

        let content_hash = compute_divergence_approval_hash(
            &div.folder_id,
            &div.account_id,
            action_str,
            div.missing_count,
            div.detected_at,
            div.updated_at,
        );

        let (subject, detail_body) = match action {
            DivergenceResolutionAction::AcceptServer => {
                let hdr_note = if div.headers_only_count > 0 {
                    format!(
                        "\nWarning: {} message(s) have headers only with no local .eml file and cannot be manually recovered from Quarantine.",
                        div.headers_only_count
                    )
                } else {
                    String::new()
                };
                (
                    format!(
                        "{} ({} messages) -> Use Server (Local Quarantine)",
                        div.folder_display_name, div.missing_count
                    ),
                    format!(
                        "Action: accept_server (Use Server)\n\
                         Folder: {} ({})\n\
                         Missing on server: {} message(s) (local synced: {}, server: {})\n\
                         Effect: Move local-only messages to the local Quarantine folder (kept {QUARANTINE_RETENTION_DAYS} days; .eml files can be manually recovered). No mail on the server will be deleted.{hdr_note}",
                        div.folder_display_name,
                        div.folder_imap_name,
                        div.missing_count,
                        div.local_synced_count,
                        div.server_count,
                    ),
                )
            }
            DivergenceResolutionAction::KeepLocalArchive => (
                format!(
                    "{} ({} messages) -> Keep Local Archive",
                    div.folder_display_name, div.missing_count
                ),
                format!(
                    "Action: keep_local_archive (Keep Local)\n\
                     Folder: {} ({})\n\
                     Missing on server: {} message(s)\n\
                     Effect: Move local-only messages into read-only Local Archive (viewable, searchable, exportable; never synced or uploaded). No mail on the server will be deleted.",
                    div.folder_display_name,
                    div.folder_imap_name,
                    div.missing_count,
                ),
            ),
            DivergenceResolutionAction::MergeUpload => {
                let (up_cnt, up_bytes, hdr_cnt) = preview
                    .as_ref()
                    .map(|p| (p.uploadable_count, p.uploadable_bytes, p.headers_only_count))
                    .unwrap_or((div.missing_count, 0, 0));
                (
                    format!(
                        "{} ({} uploadable / {} missing) -> Merge & Upload",
                        div.folder_display_name, up_cnt, div.missing_count
                    ),
                    format!(
                        "Action: merge_upload (Merge & Upload)\n\
                         Folder: {} ({})\n\
                         Uploadable messages: {} ({} bytes)\n\
                         Header-only (cannot upload, kept locally): {}\n\
                         Effect: Deduplicate by Message-ID and upload missing local messages back to the IMAP server preserving date and flags. No mail on the server will be deleted.",
                        div.folder_display_name,
                        div.folder_imap_name,
                        up_cnt,
                        up_bytes,
                        hdr_cnt,
                    ),
                )
            }
        };

        let approval_payload = ApprovalRequestPayload {
            request_id: uuid::Uuid::new_v4().to_string(),
            kind: ApprovalKind::ResolveSyncDivergence,
            tool_name: "resolve_sync_divergence".to_string(),
            content_hash,
            account_id: folder.account_id.clone(),
            account_email: acct_email,
            created_at_ms: 0,
            expires_at_ms: 0,
            timeout_secs: policy.limits.approval_timeout_secs,
            from_addr: None,
            to_addrs: vec![],
            cc_addrs: vec![],
            bcc_addrs: vec![],
            subject,
            text_body: Some(detail_body),
            html_body: None,
            attachments: vec![],
            outgoing_warnings: vec![],
            message_id: None,
            folder_name: Some(div.folder_display_name),
            permanent: false,
        };

        Ok(Ok(ResolvePlan {
            account_id: folder.account_id,
            detected_at: div.detected_at,
            updated_at: div.updated_at,
            missing_count: div.missing_count,
            approval_timeout_secs: policy.limits.approval_timeout_secs,
            approval_payload,
        }))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let plan = match plan_res {
        Ok(p) => p,
        Err(err_val) => return Ok(err_val),
    };

    // B4 mandatory invariant: AI MUST NEVER auto-choose a sync divergence resolution.
    // Always enforce interactive desktop confirmation via the existing ApprovalBroker.
    if let Err(err_val) = await_approval_or_audit(
        ctx,
        "resolve_sync_divergence",
        Some(&plan.account_id),
        args,
        plan.approval_payload,
        plan.approval_timeout_secs,
        cancel,
        false,
    )
    .await?
    {
        return Ok(err_val);
    }

    // R3: Acquire both global_storage_lock and account_sync_lock for ALL three resolution
    // actions (not only merge_upload) so concurrent sync cannot race with moved/quarantined rows.
    let _global_guard = ctx.global_storage_lock.read().await;
    let _sync_guard = ctx.account_sync_lock(&plan.account_id).lock_owned().await;

    let ctx_2 = ctx.clone();
    let args_2 = args.clone();
    let fid_2 = folder_id.clone();
    let aid_2 = plan.account_id.clone();
    let exp_detected = plan.detected_at;
    let exp_updated = plan.updated_at;
    let exp_missing = plan.missing_count;

    let report_res = tokio::task::spawn_blocking(move || -> Result<Result<rustyfox_core::model::DivergenceResolutionReport, Value>, (i32, String)> {
        let policy = ctx_2.load_policy();
        let (store, eml_store) = ctx_2.open_stores().map_err(|e| (-32000, e))?;

        // Re-verify live policy switches and account/folder authorization after approval returns.
        match action {
            DivergenceResolutionAction::AcceptServer => {
                if policy.permissions.allow_delete.is_denied() {
                    super::audit(
                        &store,
                        &ctx_2,
                        "resolve_sync_divergence",
                        Some(&aid_2),
                        &args_2,
                        false,
                        "denied",
                        "policy_changed_during_approval",
                    )?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: allow_delete was disabled before approval completed.",
                    )));
                }
            }
            DivergenceResolutionAction::KeepLocalArchive
            | DivergenceResolutionAction::MergeUpload => {
                if !policy.permissions.allow_move_archive_label {
                    super::audit(
                        &store,
                        &ctx_2,
                        "resolve_sync_divergence",
                        Some(&aid_2),
                        &args_2,
                        false,
                        "denied",
                        "policy_changed_during_approval",
                    )?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: allow_move_archive_label was disabled before approval completed.",
                    )));
                }
            }
        }
        let folder_recheck = match super::authz::authorize_folder(&store, &policy, &fid_2) {
            Ok(f) => f,
            Err(AuthzError::NotFound(msg)) => {
                super::audit(
                    &store,
                    &ctx_2,
                    "resolve_sync_divergence",
                    Some(&aid_2),
                    &args_2,
                    false,
                    "stale",
                    "folder_not_found_after_approval",
                )?;
                return Ok(Err(super::tool_err(msg)));
            }
            Err(AuthzError::Denied { account_id, message, .. }) => {
                super::audit(
                    &store,
                    &ctx_2,
                    "resolve_sync_divergence",
                    Some(&account_id),
                    &args_2,
                    false,
                    "denied",
                    "account_disallowed_during_approval",
                )?;
                return Ok(Err(super::tool_err(message)));
            }
            Err(AuthzError::Storage(msg)) => return Err((-32000, msg)),
        };
        if folder_recheck.account_id != aid_2 {
            super::audit(
                &store,
                &ctx_2,
                "resolve_sync_divergence",
                Some(&aid_2),
                &args_2,
                false,
                "stale",
                "folder_account_changed_during_approval",
            )?;
            return Ok(Err(super::tool_err(
                "Approval invalidated: folder ownership changed before execution.",
            )));
        }

        let Some(cur_div) = store
            .get_folder_sync_divergence(&fid_2)
            .map_err(|e| (-32000, e.to_string()))?
        else {
            super::audit(&store, &ctx_2, "resolve_sync_divergence", Some(&aid_2), &args_2, false, "stale", "divergence already cleared")?;
            return Ok(Err(super::tool_err("Divergence was already cleared before execution.")));
        };
        if cur_div.detected_at != exp_detected
            || cur_div.updated_at != exp_updated
            || cur_div.missing_count != exp_missing
        {
            super::audit(&store, &ctx_2, "resolve_sync_divergence", Some(&aid_2), &args_2, false, "stale", "divergence changed during approval")?;
            return Ok(Err(super::tool_err(
                "Divergence changed while awaiting approval; call list_sync_divergences again before retrying.",
            )));
        }

        let report = match action {
            DivergenceResolutionAction::AcceptServer => store
                .resolve_divergence_accept_server(&fid_2)
                .map_err(|e| (-32000, e.to_string()))?,
            DivergenceResolutionAction::KeepLocalArchive => store
                .resolve_divergence_keep_local_archive(&fid_2, "Local Preserved Archive")
                .map_err(|e| (-32000, e.to_string()))?,
            DivergenceResolutionAction::MergeUpload => {
                let Some(acct) = store
                    .get_account(&aid_2)
                    .map_err(|e| (-32000, e.to_string()))?
                else {
                    return Ok(Err(super::tool_err(format!("Account not found: {aid_2}"))));
                };
                let secret = ctx_2.secret_for_account(&aid_2);
                let mut cancel_rx = ctx_2.sync_cancels.subscribe(&aid_2);
                let rt = tokio::runtime::Handle::current();
                rt.block_on(merge_upload_divergence_cancellable(
                    &store,
                    &eml_store,
                    &acct,
                    &secret,
                    &fid_2,
                    &mut cancel_rx,
                ))
                .map_err(|e| (-32000, e.to_string()))?
            }
        };

        let outcome = if report.resolved { "ok" } else { "partial" };
        super::audit(&store, &ctx_2, "resolve_sync_divergence", Some(&aid_2), &args_2, true, outcome, action_str)?;
        Ok(Ok(report))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let report = match report_res {
        Ok(r) => r,
        Err(err_val) => return Ok(err_val),
    };

    ctx.event_bus.publish(MailboxChangeEvent {
        account_id: plan.account_id,
        newly_fetched_inbox_ids: vec![],
        messages_fetched: 0,
    });

    Ok(super::tool_ok(to_tool_payload(report)?, include_structured))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::model::{Account, AccountKind, TlsMode};
    use rustyfox_proto::{outbox::PreparedOutboxSend, smtp::SmtpDeliveryOutcome};
    use rustyfox_storage::{OutboxMessage, OutboxStatus};

    #[test]
    fn mcp_phase_c_returns_success_when_open_stores_fails_after_smtp_accept() {
        let acct = Account {
            id: "acc_m1".into(),
            kind: AccountKind::Imap,
            email: "bot@example.com".into(),
            display_name: "Bot".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "bot@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        let prepared = PreparedOutboxSend {
            outbox: OutboxMessage {
                id: "ob_m1".into(),
                account_id: "acc_m1".into(),
                rfc_message_id: "<m1@example.com>".into(),
                subject: "Hello".into(),
                to_addrs: "[\"to@example.com\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: "Outbox/acc_m1/ob_m1.eml".into(),
                content_sha256: "abc".into(),
                status: OutboxStatus::Sending,
                schedule_kind: rustyfox_storage::OutboxScheduleKind::Undo,
                interrupted_reason: String::new(),
                not_before: 0,
                draft_id: None,
                sent_message_id: None,
                sent_folder_imap: None,
                append_claimed_by: None,
                append_claimed_at: None,
                followup_delay_secs: None,
                followup_remind_at: None,
                attempts: 1,
                last_error: String::new(),
                created_at: 0,
                updated_at: 0,
            },
            raw_eml: b"Subject: Hello\r\n\r\nBody".to_vec(),
            all_recipients: vec!["to@example.com".into()],
        };

        let mut attempts = 0usize;
        let res = finalize_mcp_send_phase_c(
            || {
                attempts += 1;
                Err("sqlite disk offline".to_string())
            },
            &acct,
            &prepared,
            99,
            "smtp-live",
            SmtpDeliveryOutcome::Accepted,
            true,
            true,
        )
        .expect("must not return JSON-RPC error after SMTP accepted");

        assert_eq!(attempts, 3, "should retry open_stores 3 times");
        let (tool_val, oid, needs_append) = res.expect("must not return MCP isError after SMTP accepted");
        assert_eq!(oid, "ob_m1");
        assert!(!needs_append);
        assert_ne!(tool_val["isError"], true);
        assert_eq!(tool_val["structuredContent"]["status"], "sent");
        assert_eq!(tool_val["structuredContent"]["message_id"], "<m1@example.com>");

        // By contrast, when SMTP was Rejected and open_stores fails, an error IS returned.
        let rej_res = finalize_mcp_send_phase_c(
            || Err("sqlite disk offline".to_string()),
            &acct,
            &prepared,
            99,
            "smtp-live",
            SmtpDeliveryOutcome::Rejected("550 rejected".into()),
            true,
            true,
        );
        assert!(rej_res.is_err());
    }

    #[tokio::test]
    async fn mcp_standalone_never_sends_or_modifies_user_scheduled_outbox_or_followups() {
        let dir = std::env::temp_dir().join(format!(
            "rf_mcp_sched_guard_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = rustyfox_storage::StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = rustyfox_storage::EmlStore::new(&dir).unwrap();
        let acct = rustyfox_core::model::Account {
            id: "acc_guard".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "user@example.com".into(),
            display_name: "User".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: "user@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let past_due = chrono::Utc::now().timestamp() - 60;
        let sched = rustyfox_proto::outbox::enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            rustyfox_proto::smtp::OutgoingEmail {
                from: "User <user@example.com>".into(),
                to: vec!["partner@example.org".into()],
                subject: "用户定时邮件保护测试".into(),
                text_body: "不得由独立 MCP 误发或修改".into(),
                ..rustyfox_proto::smtp::OutgoingEmail::default()
            },
            None,
            0,
            true,
            &rustyfox_proto::outbox::OutboxEnqueueOptions {
                schedule_kind: rustyfox_storage::OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(past_due),
                followup_delay_secs: Some(3 * 86400),
                followup_remind_at: None,
            },
        )
        .unwrap();
        let flw = store
            .upsert_followup_reminder_at(
                &rustyfox_storage::UpsertFollowupInput {
                    account_id: acct.id.clone(),
                    rfc_message_id: "<guard-sent@example.com>".into(),
                    message_id: None,
                    subject: "跟进保护测试".into(),
                    to_addrs: "partner@example.org".into(),
                    sent_at: past_due - 1000,
                    remind_at: past_due + 86400,
                },
                past_due,
            )
            .unwrap();
        drop(store);

        let policy_path = dir.join("mcp_policy.toml");
        std::fs::write(
            &policy_path,
            "[permissions]\nallow_read = true\nallow_draft = true\n",
        )
        .unwrap();
        let ctx = crate::McpContext::new(dir.clone(), policy_path, "stdio");

        // Run MCP draft & read tool calls in standalone mode.
        let list_res = crate::router::dispatch_tool_call(
            &ctx,
            serde_json::json!({ "name": "list_drafts", "arguments": {} }),
            true,
        )
        .await
        .unwrap();
        assert_ne!(list_res["isError"], true);
        let create_res = crate::router::dispatch_tool_call(
            &ctx,
            serde_json::json!({
                "name": "create_draft",
                "arguments": {
                    "account_id": "acc_guard",
                    "to": "peer@example.com",
                    "subject": "MCP Draft",
                    "text_body": "Hello"
                }
            }),
            true,
        )
        .await
        .unwrap();
        assert_ne!(create_res["isError"], true);

        // Verify user_scheduled outbox row & follow-up reminder remain completely untouched.
        let store2 = rustyfox_storage::StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let sched_after = store2.get_outbox_message(&sched.id).unwrap().unwrap();
        assert_eq!(sched_after.status, rustyfox_storage::OutboxStatus::Scheduled);
        assert_eq!(sched_after.schedule_kind, rustyfox_storage::OutboxScheduleKind::UserScheduled);
        assert_eq!(sched_after.not_before, past_due);
        assert_eq!(sched_after.attempts, 0);
        let flw_after = store2.get_followup_reminder(&flw.id).unwrap().unwrap();
        assert_eq!(flw_after.status, rustyfox_storage::FollowupStatus::Pending);
        assert_eq!(flw_after.remind_at, past_due + 86400);

        drop(store2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
