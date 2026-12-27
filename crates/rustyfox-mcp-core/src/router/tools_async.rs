use chrono::Utc;
use rustyfox_proto::{
    imap::imap_append_message_dedup,
    outbox::{
        OutboxError, PreparedOutboxSend, enqueue_outgoing_to_outbox, finalize_outbox_append,
        finalize_outbox_smtp_outcome, prepare_outbox_append, prepare_outbox_send,
        submit_prepared_outbox_smtp,
    },
    smtp::{OutgoingEmail, build_mime_message},
    sync::sync_account_imap,
};
use rustyfox_storage::{McpAuditRecord, SendSlotReservation, eml_store::hex_sha256};
use serde_json::{Value, json};

use crate::events::MailboxChangeEvent;

use super::{
    McpContext,
    authz::AuthzError,
    schema::{ForwardEmailInput, ReplyEmailInput, SendEmailInput, SendEmailResultOutput, SyncNowInput},
};

pub(super) async fn handle_sync_now(
    ctx: &McpContext,
    args: &Value,
    include_structured: bool,
) -> Result<Value, (i32, String)> {
    let (account_id, max_per_folder_raw) = match serde_json::from_value::<SyncNowInput>(args.clone()) {
        Ok(v) => (v.account_id, v.max_per_folder),
        Err(_) => (
            args.get("account_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            args.get("max_per_folder")
                .and_then(Value::as_u64)
                .unwrap_or(200),
        ),
    };
    let max_per_folder = max_per_folder_raw.clamp(1, 5000) as usize;

    let ctx_a = ctx.clone();
    let args_a = args.clone();
    let aid_a = account_id.clone();
    let pre = tokio::task::spawn_blocking(move || -> Result<Result<(rustyfox_core::model::Account, String), Value>, (i32, String)> {
        let policy = ctx_a.load_policy();
        let (store, _) = ctx_a.open_stores().map_err(|e| (-32000, e))?;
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

    let _global_guard = ctx.global_storage_lock.read().await;
    let _sync_guard = ctx.account_sync_lock(&acct.id).lock_owned().await;
    let ctx_sync = ctx.clone();
    let acct_clone = acct.clone();
    let res = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let (store, eml_store) = ctx_sync.open_stores()?;
        rt.block_on(sync_account_imap(
            &store,
            &eml_store,
            &acct_clone,
            &secret,
            max_per_folder,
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
            Ok(summary) => {
                super::audit(&store, &ctx_c, "sync_now", Some(&account_id), &args_c, true, "ok", "")?;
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
) -> Result<Value, (i32, String)> {
    // Phase A (atomic SQLite quota reservation + MIME build inside spawn_blocking)
    let ctx_a = ctx.clone();
    let tool_a = tool_name.to_string();
    let args_a = args.clone();
    let prep = tokio::task::spawn_blocking(move || -> Result<Result<PreparedSend, Value>, (i32, String)> {
        let policy = ctx_a.load_policy();
        let (store, eml_store) = ctx_a.open_stores().map_err(|e| (-32000, e))?;
        if !policy.permissions.allow_send {
            super::audit(&store, &ctx_a, &tool_a, None, &args_a, false, "denied", "allow_send=false")?;
            return Ok(Err(super::tool_err(
                "Policy denied: allow_send is false. Use create_draft instead, or enable allow_send in RustyFox Settings.",
            )));
        }

        let (account_id, to, cc, subject, text_body, html_body, in_reply_to, references) = match tool_a.as_str() {
            "send_email" => {
                let input: SendEmailInput = match serde_json::from_value(args_a.clone()) {
                    Ok(v) => v,
                    Err(e) => return Err((-32602, format!("invalid send_email params: {e}"))),
                };
                if let Err(msg) = super::authz::authorize_account(&policy, &input.account_id) {
                    super::audit(&store, &ctx_a, &tool_a, Some(&input.account_id), &args_a, false, "denied", "account not allowed")?;
                    return Ok(Err(super::tool_err(msg)));
                }
                (
                    input.account_id,
                    input.to,
                    input.cc,
                    input.subject,
                    input.text_body,
                    input.html_body,
                    None,
                    Vec::new(),
                )
            }
            "reply_email" => {
                if !policy.permissions.allow_read {
                    super::audit(&store, &ctx_a, &tool_a, None, &args_a, false, "denied", "allow_read=false")?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: allow_read is false; enable allow_read before replying to existing messages.",
                    )));
                }
                let input: ReplyEmailInput = match serde_json::from_value(args_a.clone()) {
                    Ok(v) => v,
                    Err(e) => return Err((-32602, format!("invalid reply_email params: {e}"))),
                };
                let orig = match super::authz::authorize_message(&store, &policy, &input.message_id) {
                    Ok(d) => d,
                    Err(AuthzError::NotFound(_)) => {
                        return Ok(Err(super::tool_err(format!("Original message not found: {}", input.message_id))));
                    }
                    Err(AuthzError::Denied { account_id, message }) => {
                        super::audit(&store, &ctx_a, &tool_a, Some(&account_id), &args_a, false, "denied", "account not allowed")?;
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
                let subj = if clean_orig_subj.to_lowercase().starts_with("re:")
                    || clean_orig_subj.starts_with("回复:")
                    || clean_orig_subj.starts_with("回复：")
                {
                    clean_orig_subj
                } else {
                    format!("Re: {clean_orig_subj}")
                };
                let mut refs = orig.header.references.clone();
                if let Some(ref rfc_id) = orig.header.rfc_message_id
                    && !refs.contains(rfc_id)
                {
                    refs.push(rfc_id.clone());
                }
                (
                    orig.header.account_id,
                    vec![orig.header.from_addr],
                    vec![],
                    subj,
                    input.text_body,
                    input.html_body,
                    orig.header.rfc_message_id,
                    refs,
                )
            }
            _ => {
                if !policy.permissions.allow_read {
                    super::audit(&store, &ctx_a, &tool_a, None, &args_a, false, "denied", "allow_read=false")?;
                    return Ok(Err(super::tool_err(
                        "Policy denied: allow_read is false; enable allow_read before forwarding existing messages.",
                    )));
                }
                let input: ForwardEmailInput = match serde_json::from_value(args_a.clone()) {
                    Ok(v) => v,
                    Err(e) => return Err((-32602, format!("invalid forward_email params: {e}"))),
                };
                let orig = match super::authz::authorize_message(&store, &policy, &input.message_id) {
                    Ok(d) => d,
                    Err(AuthzError::NotFound(_)) => {
                        return Ok(Err(super::tool_err(format!("Original message not found: {}", input.message_id))));
                    }
                    Err(AuthzError::Denied { account_id, message }) => {
                        super::audit(&store, &ctx_a, &tool_a, Some(&account_id), &args_a, false, "denied", "account not allowed")?;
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
                    input.to,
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
            super::audit(&store, &ctx_a, &tool_a, Some(&account_id), &args_a, false, "denied", "empty_recipients")?;
            return Ok(Err(super::tool_err("At least one recipient in `to` is required")));
        }

        let total_recipients = to.len().saturating_add(cc.len());
        if total_recipients > policy.limits.max_recipients_per_send as usize {
            super::audit(&store, &ctx_a, &tool_a, Some(&account_id), &args_a, false, "denied", "max_recipients_per_send")?;
            return Ok(Err(super::tool_err(format!(
                "Recipient count ({total_recipients}) exceeds max_recipients_per_send ({})",
                policy.limits.max_recipients_per_send
            ))));
        }

        for addr in to.iter().chain(cc.iter()) {
            match policy.is_recipient_domain_allowed(addr) {
                Ok(true) => {}
                Ok(false) => {
                    super::audit(&store, &ctx_a, &tool_a, Some(&account_id), &args_a, false, "denied", "recipient_domain_not_allowed")?;
                    return Ok(Err(super::tool_err(format!(
                        "Policy denied: recipient domain is not in allowed_recipient_domains ({addr})"
                    ))));
                }
                Err(reason) => {
                    super::audit(&store, &ctx_a, &tool_a, Some(&account_id), &args_a, false, "denied", "invalid_recipient")?;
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
            super::audit(&store, &ctx_a, &tool_a, Some(&acct.id), &args_a, false, "denied", "local_archive_cannot_send")?;
            return Ok(Err(super::tool_err("Cannot send email from a LocalArchive (offline) account")));
        }

        let from_header = rustyfox_proto::smtp::format_from_header(&acct.display_name, &acct.email);
        let outgoing = OutgoingEmail {
            from: from_header,
            to,
            cc,
            subject,
            text_body,
            html_body,
            in_reply_to,
            references,
            ..OutgoingEmail::default()
        };
        let built_mime = match build_mime_message(&outgoing) {
            Ok(msg) => msg,
            Err(e) => {
                super::audit(&store, &ctx_a, &tool_a, Some(&acct.id), &args_a, false, "mime_error", &e.to_string())?;
                return Ok(Err(super::tool_err(format!("Invalid email payload: {e}"))));
            }
        };
        for env_rcpt in built_mime.envelope().to() {
            if !policy.is_domain_allowed(env_rcpt.domain()) {
                super::audit(&store, &ctx_a, &tool_a, Some(&acct.id), &args_a, false, "denied", "recipient_domain_not_allowed")?;
                return Ok(Err(super::tool_err(format!(
                    "Policy denied: recipient domain is not in allowed_recipient_domains ({})",
                    env_rcpt
                ))));
            }
        }

        let args_digest = hex_sha256(args_a.to_string().as_bytes());
        let now_ts = Utc::now().timestamp();
        let reservation = store
            .reserve_mcp_send_slot(
                now_ts - 3600,
                policy.limits.max_sends_per_hour,
                &McpAuditRecord {
                    ts: now_ts,
                    transport: &ctx_a.transport_name,
                    tool_name: &tool_a,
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

        let secret = ctx_a.secret_for_account(&acct.id);
        Ok(Ok(PreparedSend {
            acct,
            prepared,
            audit_id,
            secret,
        }))
    })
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
                not_before: 0,
                draft_id: None,
                sent_message_id: None,
                sent_folder_imap: None,
                append_claimed_by: None,
                append_claimed_at: None,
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
}
