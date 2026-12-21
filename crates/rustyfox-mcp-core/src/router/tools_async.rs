use chrono::Utc;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    model::{AccountKind, FolderRole},
};
use rustyfox_proto::{
    imap::imap_append_message,
    smtp::{OutgoingEmail, build_mime_message, send_email},
    sync::sync_account_imap,
};
use rustyfox_storage::{McpAuditRecord, SendSlotReservation, eml_store::hex_sha256};
use serde_json::{Value, json};
use uuid::Uuid;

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
    outgoing: OutgoingEmail,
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
        let (store, _) = ctx_a.open_stores().map_err(|e| (-32000, e))?;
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
                let body = format!(
                    "{note}\n\n------------------ Original ------------------\nFrom: {}\nSubject: {}\n\n{}",
                    orig.header.from_addr, clean_orig_subj, orig.text_body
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

        let secret = ctx_a.secret_for_account(&acct.id);
        Ok(Ok(PreparedSend {
            acct,
            outgoing,
            audit_id,
            secret,
        }))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let PreparedSend {
        acct,
        outgoing,
        audit_id,
        secret,
    } = match prep {
        Ok(p) => p,
        Err(err_val) => return Ok(err_val),
    };

    // Phase B (network await with zero SQLite connection held)
    let send_res = send_email(&acct, &secret, &outgoing).await;

    // Phase C (re-open store inside spawn_blocking to persist SSOT .eml + Sent index + audit outcome)
    type PhaseCSuccess = (Value, String, Vec<u8>);
    let ctx_c = ctx.clone();
    let acct_for_append = acct.clone();
    let phase_c = tokio::task::spawn_blocking(move || -> Result<Result<PhaseCSuccess, Value>, (i32, String)> {
        let (store, eml_store) = ctx_c.open_stores().map_err(|e| (-32000, e))?;
        let raw_mime = match send_res {
            Ok(bytes) => bytes,
            Err(e) => {
                let err_text = e.to_string();
                store
                    .update_mcp_audit_outcome(audit_id, false, "smtp_error", &err_text)
                    .map_err(|db_err| (-32000, format!("Audit outcome update failed: {db_err}")))?;
                return Ok(Err(super::tool_err(format!("SMTP send failed: {err_text}"))));
            }
        };

        let sent_folder = match store
            .find_folder_by_role(&acct.id, FolderRole::Sent)
            .map_err(|e| (-32000, e.to_string()))?
        {
            Some(f) => f,
            None => store
                .get_or_create_folder(&acct.id, "Sent", FolderRole::Sent)
                .map_err(|e| (-32000, e.to_string()))?,
        };
        let msg_id = format!("msg_{}", Uuid::new_v4().simple());
        let now_ts = Utc::now().timestamp();
        let sent_folder_seg = if !sent_folder.display_name.trim().is_empty() {
            sent_folder.display_name.as_str()
        } else {
            sent_folder.imap_name.as_str()
        };
        let (eml_rel_path, content_sha256) = eml_store
            .write_eml(&acct.id, sent_folder_seg, now_ts, &msg_id, &raw_mime)
            .map_err(|e| (-32000, e.to_string()))?;
        let mut detail = parse_eml_bytes(
            &raw_mime,
            ParseEmlParams {
                id: msg_id.clone(),
                account_id: &acct.id,
                folder_id: &sent_folder.id,
                imap_uid: None,
                eml_rel_path,
                content_sha256,
                is_read: true,
                is_starred: false,
            },
        );
        if detail.header.date_ts == 0 {
            detail.header.date_ts = now_ts;
        }
        store
            .insert_message(&detail)
            .map_err(|e| (-32000, e.to_string()))?;

        store
            .update_mcp_audit_outcome(audit_id, true, "sent", &detail.header.id)
            .map_err(|e| (-32000, format!("Audit outcome update failed: {e}")))?;
        let payload = serde_json::to_value(SendEmailResultOutput {
            status: "sent".to_string(),
            message_id: detail.header.id,
            eml_rel_path: detail.header.eml_rel_path,
        })
        .map_err(|e| (-32000, format!("JSON serialization error: {e}")))?;
        Ok(Ok((
            super::tool_ok(payload, include_structured),
            sent_folder.imap_name,
            raw_mime,
        )))
    })
    .await
    .map_err(|e| (-32000, e.to_string()))??;

    let (ok_val, sent_imap_name, raw_mime) = match phase_c {
        Ok(v) => v,
        Err(err_val) => return Ok(err_val),
    };

    if acct_for_append.kind == AccountKind::Imap
        && acct_for_append.auto_append_sent
        && std::env::var("SMTP_HOST").is_err()
    {
        let _ = imap_append_message(&acct_for_append, &secret, &sent_imap_name, &raw_mime, true).await;
    }

    Ok(ok_val)
}
