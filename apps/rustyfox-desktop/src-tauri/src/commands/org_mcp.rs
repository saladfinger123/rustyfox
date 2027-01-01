use std::collections::HashMap;

use chrono::Utc;
use rustyfox_core::{
    filters::FilterRule,
    html::{sanitize_email_html, sanitize_imported_signature_html},
    model::{Contact, ContactSuggestion, Label, LabelWithCounts, Signature},
    vcard::{export_vcard, parse_vcard},
};
use rustyfox_mcp_core::{McpPolicy, policy::load_or_default_policy, policy::save_policy};
use rustyfox_storage::{AuditLogEntry, FilterRunReport};
use tauri::State;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::state::{
    AppState, ContactInput, FilterRuleInput, McpSettingsSnapshot, SignatureInput, VcardImportResult,
};

#[tauri::command]
pub(crate) async fn list_labels(state: State<'_, AppState>) -> Result<Vec<LabelWithCounts>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_labels_with_counts().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn upsert_label(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    color: String,
) -> Result<Label, String> {
    if name.trim().is_empty() {
        return Err(state.tr("标签名称不能为空", "Label name cannot be empty").into());
    }
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .upsert_label(id.as_deref(), &name, &color)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_label(state: State<'_, AppState>, label_id: String) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_label(&label_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn get_labels_for_messages(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<HashMap<String, Vec<Label>>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .get_labels_for_messages(&message_ids)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn set_messages_label(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    label_name: String,
    attach: bool,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .set_messages_label(&message_ids, &label_name, attach)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_filters(state: State<'_, AppState>) -> Result<Vec<FilterRule>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_filters().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn upsert_filter(
    state: State<'_, AppState>,
    input: FilterRuleInput,
) -> Result<FilterRule, String> {
    if input.name.trim().is_empty() {
        return Err(state.tr("规则名称不能为空", "Filter name cannot be empty").into());
    }
    if input.conditions.is_empty() {
        return Err(state.tr("请至少配置一个匹配条件", "Configure at least one condition").into());
    }
    if input.actions.is_empty() {
        return Err(state.tr("请至少配置一个执行动作", "Configure at least one action").into());
    }
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let existing = store.list_filters().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp();
        let id = input
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("flt_{}", Uuid::new_v4().simple()));
        let existing_rule = existing.iter().find(|r| r.id == id);
        let priority = input.priority.unwrap_or_else(|| {
            existing_rule
                .map(|r| r.priority)
                .unwrap_or(((existing.len() + 1) * 10) as i32)
        });
        let rule = FilterRule {
            id,
            name: input.name.trim().to_string(),
            enabled: input.enabled,
            priority,
            match_mode: input.match_mode,
            account_id: input.account_id.filter(|s| !s.trim().is_empty()),
            conditions: input.conditions,
            actions: input.actions,
            stop_processing: input.stop_processing,
            created_at: existing_rule.map(|r| r.created_at).unwrap_or(now),
            updated_at: now,
        };
        store.upsert_filter(&rule).map_err(|e| e.to_string())?;
        Ok(rule)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_filter(state: State<'_, AppState>, filter_id: String) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_filter(&filter_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn reorder_filters(state: State<'_, AppState>, ordered_ids: Vec<String>) -> Result<(), String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .reorder_filters(&ordered_ids)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn run_filters_on_folder(
    state: State<'_, AppState>,
    folder_id: String,
    filter_ids: Option<Vec<String>>,
    dry_run: bool,
) -> Result<FilterRunReport, String> {
    let pool_lookup = state.db_pool.clone();
    let fid_lookup = folder_id.clone();
    let account_id: Option<String> = tokio::task::spawn_blocking(move || {
        pool_lookup
            .get()
            .ok()
            .and_then(|s| s.get_folder(&fid_lookup).ok().flatten())
            .map(|f| f.account_id)
    })
    .await
    .map_err(|e| e.to_string())?;

    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = match account_id {
        Some(ref aid) => Some(state.account_sync_lock(aid).lock_owned().await),
        None => None,
    };

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .run_filters_on_folder(&folder_id, filter_ids.as_deref(), dry_run)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_account_signatures(state: State<'_, AppState>) -> Result<HashMap<String, String>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_account_signatures().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn set_account_signature(
    state: State<'_, AppState>,
    account_id: String,
    signature_text: String,
) -> Result<(), String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .set_account_signature(&account_id, &signature_text)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_signatures(state: State<'_, AppState>) -> Result<Vec<Signature>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_signatures().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn upsert_signature(
    state: State<'_, AppState>,
    input: SignatureInput,
) -> Result<Signature, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let sig = Signature {
            id: input.id.unwrap_or_default(),
            name: input.name,
            account_id: input.account_id.filter(|s| !s.trim().is_empty()),
            html_body: if input.sanitize_strict.unwrap_or(false) {
                sanitize_imported_signature_html(&input.html_body)
            } else {
                sanitize_email_html(&input.html_body)
            },
            text_body: input.text_body,
            is_default_new: input.is_default_new.unwrap_or(false),
            is_default_reply: input.is_default_reply.unwrap_or(false),
            updated_at: Utc::now().timestamp(),
        };
        store.upsert_signature(&sig).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_signature(state: State<'_, AppState>, signature_id: String) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .delete_signature(&signature_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn set_default_signature(
    state: State<'_, AppState>,
    account_id: Option<String>,
    kind: String,
    signature_id: Option<String>,
) -> Result<(), String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .set_default_signature(account_id.as_deref(), &kind, signature_id.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_contacts(
    state: State<'_, AppState>,
    query: Option<String>,
    group_name: Option<String>,
) -> Result<Vec<Contact>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_contacts(query.as_deref(), group_name.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn upsert_contact(state: State<'_, AppState>, input: ContactInput) -> Result<Contact, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let contact = Contact {
            id: input.id.unwrap_or_default(),
            display_name: input.display_name,
            email: input.email,
            group_name: input.group_name.unwrap_or_default(),
            notes: input.notes.unwrap_or_default(),
            frequency: 0,
            last_used_at: 0,
            created_at: Utc::now().timestamp(),
        };
        store.upsert_contact(&contact).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_contact(state: State<'_, AppState>, contact_id: String) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_contact(&contact_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn suggest_contacts(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<ContactSuggestion>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .suggest_contacts(&query, limit.unwrap_or(10))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn import_contacts_vcf(
    state: State<'_, AppState>,
    source_path: String,
) -> Result<VcardImportResult, String> {
    const MAX_VCF_BYTES: u64 = 20 * 1024 * 1024;
    let path = state.take_approved_read_path(&source_path)?;
    let pool = state.db_pool.clone();
    let is_zh = state.is_zh();
    tokio::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&path).map_err(|e| {
            format!(
                "{}: {e}",
                if is_zh { "读取 vCard 文件失败" } else { "Failed to read vCard file" }
            )
        })?;
        if meta.len() > MAX_VCF_BYTES {
            return Err(if is_zh {
                "vCard 文件超过 20 MB 上限"
            } else {
                "vCard file exceeds 20 MB limit"
            }
            .to_string());
        }
        let raw = std::fs::read(&path).map_err(|e| {
            format!(
                "{}: {e}",
                if is_zh { "读取 vCard 文件失败" } else { "Failed to read vCard file" }
            )
        })?;
        let parsed = parse_vcard(&raw);
        if parsed.is_empty() {
            return Err(if is_zh {
                "未在 .vcf 文件中解析到有效邮箱联系人"
            } else {
                "No valid email contacts found in .vcf file"
            }
            .into());
        }
        let store = pool.get().map_err(|e| e.to_string())?;
        let (imported, updated) = store
            .import_contacts_batch(&parsed)
            .map_err(|e| e.to_string())?;
        Ok(VcardImportResult { imported, updated })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn export_contacts_vcf(
    state: State<'_, AppState>,
    dest_path: String,
) -> Result<usize, String> {
    let path = state.take_approved_write_path(&dest_path)?;
    let pool = state.db_pool.clone();
    let is_zh = state.is_zh();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let contacts = store.list_contacts(None, None).map_err(|e| e.to_string())?;
        let vcf = export_vcard(&contacts);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, vcf.as_bytes()).map_err(|e| {
            format!(
                "{}: {e}",
                if is_zh { "写入 vCard 文件失败" } else { "Failed to write vCard file" }
            )
        })?;
        Ok(contacts.len())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn resolve_mcp_stdio_command_from_exe(current_exe: Option<&std::path::Path>) -> String {
    if let Some(dir) = current_exe.and_then(|p| p.parent()) {
        let sibling = dir.join("rustyfox-mcp.exe");
        if sibling.is_file() {
            return sibling.to_string_lossy().to_string();
        }
    }
    "rustyfox-mcp.exe".to_string()
}

#[tauri::command]
pub(crate) async fn get_mcp_settings(state: State<'_, AppState>) -> Result<McpSettingsSnapshot, String> {
    let policy_path = state.policy_path.clone();
    let endpoint = state
        .mcp_endpoint
        .lock()
        .map(|g| g.clone())
        .ok();
    let running = state.mcp_running.lock().map(|g| *g).unwrap_or(false);
    let bearer_token = state.mcp_bearer_token.clone();
    let token_warning = state.mcp_token_warning.clone();
    let data_dir_conflict = state.data_dir_conflict.clone();

    tokio::task::spawn_blocking(move || {
        let policy = load_or_default_policy(&policy_path).map_err(|e| e.to_string())?;
        let endpoint = endpoint.unwrap_or_else(|| policy.server.http_bind.clone());
        let mcp_command = resolve_mcp_stdio_command_from_exe(std::env::current_exe().ok().as_deref());
        let mcp_client_configs = rustyfox_mcp_core::build_mcp_client_config_snippets(&mcp_command);
        let stdio_config_json = mcp_client_configs
            .first()
            .map(|c| c.snippet.clone())
            .unwrap_or_default();
        Ok(McpSettingsSnapshot {
            mode_badge: if !policy.server.http_enabled {
                "OFF".into()
            } else {
                policy.mode_badge().into()
            },
            policy,
            bearer_token,
            token_warning,
            endpoint,
            running,
            policy_path: policy_path.to_string_lossy().to_string(),
            stdio_config_json,
            mcp_client_configs,
            data_dir_conflict,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_skill_targets(
    state: State<'_, AppState>,
) -> Result<Vec<rustyfox_mcp_core::SkillTargetStatus>, String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let env = rustyfox_mcp_core::DetectionEnv::from_system()
            .ok_or_else(|| "Unable to resolve user home directory".to_string())?;
        Ok(rustyfox_mcp_core::list_skill_targets(&data_dir, &env))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn install_skill_targets(
    state: State<'_, AppState>,
    target_ids: Vec<String>,
    force: bool,
) -> Result<Vec<rustyfox_mcp_core::SkillInstallOutcome>, String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let env = rustyfox_mcp_core::DetectionEnv::from_system()
            .ok_or_else(|| "Unable to resolve user home directory".to_string())?;
        rustyfox_mcp_core::install_skill_targets(&data_dir, &env.home_dir, &target_ids, force)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn uninstall_skill_target(
    state: State<'_, AppState>,
    target_id: String,
) -> Result<bool, String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let env = rustyfox_mcp_core::DetectionEnv::from_system()
            .ok_or_else(|| "Unable to resolve user home directory".to_string())?;
        rustyfox_mcp_core::uninstall_skill_target(&data_dir, &env.home_dir, &target_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn export_skill_to_dir(dest_dir: String, force: bool) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let dest = std::path::PathBuf::from(dest_dir.trim());
        let written = rustyfox_mcp_core::export_skill_to_folder(&dest, force)?;
        Ok(written.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn save_mcp_policy_ui(state: State<'_, AppState>, policy: McpPolicy) -> Result<McpPolicy, String> {
    policy.validate()?;
    let policy_path = state.policy_path.clone();
    tokio::task::spawn_blocking(move || {
        save_policy(&policy_path, &policy).map_err(|e| e.to_string())?;
        Ok(policy)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_mcp_approvals(
    state: State<'_, AppState>,
) -> Result<Vec<rustyfox_mcp_core::ApprovalRequestPayload>, String> {
    Ok(state.mcp_approval_broker.list_pending())
}

#[tauri::command]
pub(crate) async fn resolve_mcp_approval(
    state: State<'_, AppState>,
    request_id: String,
    content_hash: String,
    approved: bool,
) -> Result<(), String> {
    state
        .mcp_approval_broker
        .resolve(&request_id, &content_hash, approved)
}

#[tauri::command]
pub(crate) async fn list_mcp_audit_log(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<AuditLogEntry>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_mcp_audit_log(limit.unwrap_or(50).clamp(1, 500))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn validate_external_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = tauri::Url::parse(trimmed)
        .map_err(|e| format!("Blocked malformed external URL '{trimmed}': {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(format!("Blocked unsupported external URL scheme: {trimmed}"));
    }
    Ok(parsed.to_string())
}

#[tauri::command]
pub(crate) fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let safe_url = validate_external_http_url(&url)?;
    app.opener()
        .open_url(&safe_url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn open_data_dir(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    std::fs::create_dir_all(&state.data_dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(state.data_dir.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn open_quarantine_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let qdir = state.data_dir.join("Quarantine");
    std::fs::create_dir_all(&qdir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(qdir.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| e.to_string())
}
