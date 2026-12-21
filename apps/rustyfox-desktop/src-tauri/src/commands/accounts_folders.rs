use std::collections::HashMap;

use rustyfox_core::{
    mime::encode_mutf7_folder,
    model::{Account, AccountKind, Folder, FolderRole, TlsMode},
    presets::{PROVIDER_PRESETS, ProviderPreset, lookup_preset_by_email},
};
use rustyfox_proto::imap::{
    imap_create_folder, imap_delete_folder, imap_delete_permanently, imap_move_messages,
    imap_rename_folder, imap_set_flags, probe_imap_tls,
};
use rustyfox_storage::{SecretStore, WindowsCredentialStore};
use tauri::State;
use uuid::Uuid;

use crate::state::{
    AddImapAccountInput, AppState, ImapConnectionTestResult, TestImapConnectionInput,
    UpdateImapAccountInput,
};

#[tauri::command]
pub(crate) fn list_presets() -> Vec<ProviderPreset> {
    PROVIDER_PRESETS.to_vec()
}

#[tauri::command]
pub(crate) fn lookup_preset(email: String) -> Option<ProviderPreset> {
    lookup_preset_by_email(&email).cloned()
}

#[tauri::command]
pub(crate) fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    let store = state.open_store()?;
    store.list_accounts().map_err(|e| e.to_string())
}

fn parse_tls_mode_opt(raw: Option<&str>, fallback: TlsMode) -> Result<TlsMode, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(fallback),
        Some(v) if v.eq_ignore_ascii_case("start_tls") || v.eq_ignore_ascii_case("starttls") => {
            Ok(TlsMode::StartTls)
        }
        Some(v) if v.eq_ignore_ascii_case("implicit_tls") || v.eq_ignore_ascii_case("ssl") => {
            Ok(TlsMode::ImplicitTls)
        }
        Some(other) => Err(format!("不支持的 TLS 模式: {other}")),
    }
}

pub(crate) fn validate_folder_leaf_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("文件夹名称不能为空".into());
    }
    if trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        return Err("文件夹名称不能包含 ..".into());
    }
    if trimmed.contains(['/', '\\', '*', '%']) || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("文件夹名称不能包含路径分隔符、通配符或控制字符".into());
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
pub(crate) async fn test_imap_connection(
    state: State<'_, AppState>,
    input: TestImapConnectionInput,
) -> Result<ImapConnectionTestResult, String> {
    let email = input.email.trim().to_string();
    if !email.contains('@') {
        return Err("请输入有效的邮箱地址".into());
    }
    let preset = lookup_preset_by_email(&email);
    let imap_host = input
        .imap_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.imap_host.to_string()))
        .ok_or_else(|| "请填写 IMAP 服务器地址".to_string())?;
    let imap_port = input
        .imap_port
        .or_else(|| preset.map(|p| p.imap_port))
        .unwrap_or(993);
    let imap_tls = parse_tls_mode_opt(
        input.imap_tls.as_deref(),
        preset.map(|p| p.imap_tls).unwrap_or(TlsMode::ImplicitTls),
    )?;
    let send_imap_id = input
        .send_imap_id
        .or_else(|| preset.map(|p| p.send_imap_id))
        .unwrap_or(false);

    if state.demo_mode {
        return Ok(ImapConnectionTestResult {
            ok: true,
            idle_supported: true,
            id_handshake_sent: send_imap_id,
            folder_count: 5,
            capabilities: vec!["IMAP4rev1".into(), "IDLE".into(), "ID".into(), "MOVE".into()],
            sample_folders: vec![
                "收件箱".into(),
                "已发送".into(),
                "草稿箱".into(),
                "归档".into(),
                "已删除".into(),
            ],
        });
    }

    let password = match input.password.filter(|p| !p.trim().is_empty()) {
        Some(p) => p,
        None => {
            if let Some(ref aid) = input.account_id {
                WindowsCredentialStore
                    .get(&format!("account:{aid}"))
                    .map_err(|_| "请填写客户端授权码 / 应用密码".to_string())?
            } else {
                return Err("请填写客户端授权码 / 应用密码".into());
            }
        }
    };

    let temp_acct = Account {
        id: input
            .account_id
            .unwrap_or_else(|| format!("probe_{}", Uuid::new_v4().simple())),
        kind: AccountKind::Imap,
        email: email.clone(),
        display_name: email.clone(),
        imap_host,
        imap_port,
        imap_tls,
        smtp_host: String::new(),
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        username: email,
        send_imap_id,
        auto_append_sent: true,
    };

    let report = probe_imap_tls(&temp_acct, &password)
        .await
        .map_err(|e| format!("IMAP 连接测试失败: {e}"))?;
    let sample_folders = report
        .folders
        .iter()
        .take(8)
        .map(|f| f.display_name.clone())
        .collect();
    Ok(ImapConnectionTestResult {
        ok: true,
        idle_supported: report.idle_supported,
        id_handshake_sent: report.id_handshake_sent,
        folder_count: report.folders.len(),
        capabilities: report.capabilities,
        sample_folders,
    })
}

#[tauri::command]
pub(crate) fn add_imap_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: AddImapAccountInput,
) -> Result<Account, String> {
    let email = input.email.trim().to_string();
    if !email.contains('@') {
        return Err("请输入有效的邮箱地址".into());
    }
    let preset = lookup_preset_by_email(&email);
    let imap_host = input
        .imap_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.imap_host.to_string()))
        .ok_or_else(|| "请填写 IMAP 服务器地址".to_string())?;
    let smtp_host = input
        .smtp_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.smtp_host.to_string()))
        .ok_or_else(|| "请填写 SMTP 服务器地址".to_string())?;
    let imap_port = input
        .imap_port
        .or_else(|| preset.map(|p| p.imap_port))
        .unwrap_or(993);
    let smtp_port = input
        .smtp_port
        .or_else(|| preset.map(|p| p.smtp_port))
        .unwrap_or(465);
    let imap_tls = parse_tls_mode_opt(
        input.imap_tls.as_deref(),
        preset.map(|p| p.imap_tls).unwrap_or(TlsMode::ImplicitTls),
    )?;
    let smtp_tls = parse_tls_mode_opt(
        input.smtp_tls.as_deref(),
        preset.map(|p| p.smtp_tls).unwrap_or(TlsMode::ImplicitTls),
    )?;

    let account = Account {
        id: format!("acc_{}", Uuid::new_v4().simple()),
        kind: AccountKind::Imap,
        email: email.clone(),
        display_name: if input.display_name.trim().is_empty() {
            email.clone()
        } else {
            input.display_name.trim().to_string()
        },
        imap_host,
        imap_port,
        imap_tls,
        smtp_host,
        smtp_port,
        smtp_tls,
        username: email,
        send_imap_id: input
            .send_imap_id
            .or_else(|| preset.map(|p| p.send_imap_id))
            .unwrap_or(false),
        auto_append_sent: input
            .auto_append_sent
            .or_else(|| preset.map(|p| p.auto_append_sent))
            .unwrap_or(true),
    };

    let store = state.open_store()?;
    store.upsert_account(&account).map_err(|e| e.to_string())?;
    for (imap_name, display_name, role) in [
        ("INBOX", "收件箱", FolderRole::Inbox),
        ("Sent", "已发送", FolderRole::Sent),
        ("Drafts", "草稿箱", FolderRole::Drafts),
        ("Archive", "归档", FolderRole::Archive),
        ("Trash", "已删除", FolderRole::Trash),
    ] {
        let mut fld = store
            .get_or_create_folder(&account.id, imap_name, role)
            .map_err(|e| e.to_string())?;
        fld.display_name = display_name.to_string();
        store.upsert_folder(&fld).map_err(|e| e.to_string())?;
    }

    if !input.password.is_empty() {
        WindowsCredentialStore
            .set(&format!("account:{}", account.id), &input.password)
            .map_err(|e| format!("无法保存授权码到 Windows 凭据管理器: {e}"))?;
        if !state.demo_mode {
            crate::tray_idle::spawn_idle_for_account(
                app,
                state.data_dir.clone(),
                &state.idle_handles,
                account.clone(),
            );
        }
    }

    Ok(account)
}

#[tauri::command]
pub(crate) fn update_imap_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: UpdateImapAccountInput,
) -> Result<Account, String> {
    let store = state.open_store()?;
    let mut acct = store
        .get_account(&input.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("账户不存在: {}", input.id))?;

    let display = input.display_name.trim();
    if !display.is_empty() {
        acct.display_name = display.to_string();
    }

    if acct.kind == AccountKind::Imap {
        if let Some(ref host) = input.imap_host
            && !host.trim().is_empty()
        {
            acct.imap_host = host.trim().to_string();
        }
        if let Some(port) = input.imap_port {
            acct.imap_port = port;
        }
        acct.imap_tls = parse_tls_mode_opt(input.imap_tls.as_deref(), acct.imap_tls)?;

        if let Some(ref host) = input.smtp_host
            && !host.trim().is_empty()
        {
            acct.smtp_host = host.trim().to_string();
        }
        if let Some(port) = input.smtp_port {
            acct.smtp_port = port;
        }
        acct.smtp_tls = parse_tls_mode_opt(input.smtp_tls.as_deref(), acct.smtp_tls)?;

        if let Some(v) = input.send_imap_id {
            acct.send_imap_id = v;
        }
        if let Some(v) = input.auto_append_sent {
            acct.auto_append_sent = v;
        }
    }

    if let Some(ref pw) = input.password
        && !pw.trim().is_empty()
    {
        WindowsCredentialStore
            .set(&format!("account:{}", acct.id), pw.trim())
            .map_err(|e| format!("无法保存授权码到 Windows 凭据管理器: {e}"))?;
    }

    store.upsert_account(&acct).map_err(|e| e.to_string())?;
    if !state.demo_mode && acct.kind == AccountKind::Imap {
        crate::tray_idle::spawn_idle_for_account(
            app,
            state.data_dir.clone(),
            &state.idle_handles,
            acct.clone(),
        );
    }
    Ok(acct)
}

#[tauri::command]
pub(crate) async fn delete_account(
    state: State<'_, AppState>,
    account_id: String,
    delete_local_emls: Option<bool>,
) -> Result<bool, String> {
    if let Ok(mut guard) = state.idle_handles.lock()
        && let Some(tx) = guard.remove(&account_id)
    {
        let _ = tx.send(true);
    }
    let pool = state.db_pool.clone();
    let delete_emls = delete_local_emls.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        let _ = WindowsCredentialStore.delete(&format!("account:{account_id}"));
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .delete_account(&account_id, delete_emls)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn list_folders(state: State<'_, AppState>, account_id: String) -> Result<Vec<Folder>, String> {
    let store = state.open_store()?;
    store.list_folders(&account_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn create_folder(
    state: State<'_, AppState>,
    account_id: String,
    name: String,
    parent_folder_id: Option<String>,
) -> Result<Folder, String> {
    let leaf = validate_folder_leaf_name(&name)?;
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let aid = account_id.clone();
    let parent_id = parent_folder_id.clone();

    let (acct, display_name, imap_name) =
        tokio::task::spawn_blocking(move || -> Result<(Account, String, String), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let acct = store
                .get_account(&aid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {aid}"))?;
            let encoded_leaf = encode_mutf7_folder(&leaf);
            let (disp, imap) = if let Some(pid) = parent_id.as_deref().filter(|s| !s.is_empty()) {
                let parent = store
                    .get_folder(pid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("父文件夹不存在: {pid}"))?;
                if parent.account_id != acct.id {
                    return Err("父文件夹不属于当前账户".into());
                }
                (
                    format!("{}/{leaf}", parent.display_name),
                    format!("{}/{}", parent.imap_name, encoded_leaf),
                )
            } else {
                if leaf.eq_ignore_ascii_case("INBOX") {
                    return Err("INBOX 为系统保留目录名称".into());
                }
                (leaf.clone(), encoded_leaf)
            };
            let existing = store.list_folders(&acct.id).map_err(|e| e.to_string())?;
            if existing.iter().any(|f| {
                f.imap_name.eq_ignore_ascii_case(&imap) || f.display_name.eq_ignore_ascii_case(&disp)
            }) {
                return Err(format!("同名文件夹已存在：{disp}"));
            }
            Ok((acct, disp, imap))
        })
        .await
        .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            imap_create_folder(&acct, &pw, &imap_name)
                .await
                .map_err(|e| format!("远端创建文件夹失败: {e}"))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || -> Result<Folder, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut fld = store
            .get_or_create_folder(&acct.id, &imap_name, FolderRole::Custom)
            .map_err(|e| e.to_string())?;
        fld.display_name = display_name;
        fld.role = FolderRole::Custom;
        store.upsert_folder(&fld).map_err(|e| e.to_string())?;
        Ok(fld)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn rename_folder(
    state: State<'_, AppState>,
    folder_id: String,
    new_name: String,
) -> Result<Folder, String> {
    let leaf = validate_folder_leaf_name(&new_name)?;
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (acct, old_folder, new_imap, new_display) =
        tokio::task::spawn_blocking(move || -> Result<(Account, Folder, String, String), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
            if folder.role != FolderRole::Custom {
                return Err("系统内置文件夹不允许重命名".into());
            }
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;

            let encoded_leaf = encode_mutf7_folder(&leaf);
            let new_disp = match folder.display_name.rsplit_once('/') {
                Some((prefix, _)) if !prefix.is_empty() => format!("{prefix}/{leaf}"),
                _ => leaf.clone(),
            };
            let new_imap = match folder.imap_name.rsplit_once('/') {
                Some((prefix, _)) if !prefix.is_empty() => format!("{prefix}/{encoded_leaf}"),
                _ => {
                    if leaf.eq_ignore_ascii_case("INBOX") {
                        return Err("INBOX 为系统保留目录名称".into());
                    }
                    encoded_leaf
                }
            };
            let existing = store.list_folders(&acct.id).map_err(|e| e.to_string())?;
            if existing.iter().any(|f| {
                f.id != folder.id
                    && (f.imap_name.eq_ignore_ascii_case(&new_imap)
                        || f.display_name.eq_ignore_ascii_case(&new_disp))
            }) {
                return Err(format!("目标名称的文件夹已存在：{new_disp}"));
            }
            Ok((acct, folder, new_imap, new_disp))
        })
        .await
        .map_err(|e| e.to_string())??;

    if old_folder.imap_name == new_imap && old_folder.display_name == new_display {
        return Ok(old_folder);
    }

    if !demo_mode && acct.kind == AccountKind::Imap && old_folder.imap_name != new_imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            imap_rename_folder(&acct, &pw, &old_folder.imap_name, &new_imap)
                .await
                .map_err(|e| format!("远端重命名文件夹失败: {e}"))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .rename_folder(&folder_id, &new_imap, &new_display)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_folder(state: State<'_, AppState>, folder_id: String) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (acct, folder) = tokio::task::spawn_blocking(move || -> Result<(Account, Folder), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let folder = store
            .get_folder(&fid)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
        if folder.role != FolderRole::Custom {
            return Err("系统内置文件夹不允许删除".into());
        }
        let acct = store
            .get_account(&folder.account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;
        Ok((acct, folder))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            imap_delete_folder(&acct, &pw, &folder.imap_name)
                .await
                .map_err(|e| format!("远端删除文件夹失败: {e}"))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_folder(&folder_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn mark_folder_all_read(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (updated, acct, folder_imap, uids) = tokio::task::spawn_blocking(
        move || -> Result<(usize, Account, String, Vec<u32>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;
            let (updated, uids) = store
                .mark_folder_all_read(&fid)
                .map_err(|e| e.to_string())?;
            Ok((updated, acct, folder.imap_name, uids))
        },
    )
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty()
            && let Err(err) =
                imap_set_flags(&acct, &pw, &folder_imap, &uids, Some(true), None).await
        {
            let pool = state.db_pool.clone();
            let err_str = err.to_string();
            let payload = serde_json::json!({ "is_read": true, "is_starred": null }).to_string();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(store) = pool.get() {
                    for uid in uids {
                        let _ = store.enqueue_imap_op(
                            &acct.id,
                            "set_flags",
                            &folder_imap,
                            None,
                            uid,
                            &payload,
                            &err_str,
                        );
                    }
                }
            })
            .await;
        }
    }

    Ok(updated)
}

#[tauri::command]
pub(crate) async fn empty_trash_folder(state: State<'_, AppState>, folder_id: String) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (deleted, acct, folder_imap, uids) = tokio::task::spawn_blocking(
        move || -> Result<(usize, Account, String, Vec<u32>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("文件夹不存在: {fid}"))?;
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("账户不存在: {}", folder.account_id))?;
            let (deleted, uids) = store
                .empty_trash_folder(&fid)
                .map_err(|e| e.to_string())?;
            Ok((deleted, acct, folder.imap_name, uids))
        },
    )
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty()
            && let Err(err) = imap_delete_permanently(&acct, &pw, &folder_imap, &uids).await
        {
            let pool = state.db_pool.clone();
            let err_str = err.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(store) = pool.get() {
                    for uid in uids {
                        let _ = store.enqueue_imap_op(
                            &acct.id,
                            "delete_permanent",
                            &folder_imap,
                            None,
                            uid,
                            "{}",
                            &err_str,
                        );
                    }
                }
            })
            .await;
        }
    }

    Ok(deleted)
}

#[tauri::command]
pub(crate) async fn move_messages_to_folder(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_folder_id: String,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    type ImapMoveGroup = (Account, String, String, Vec<u32>);
    let (moved, groups) = tokio::task::spawn_blocking(
        move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let target = store
                .get_folder(&target_folder_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("目标文件夹不存在: {target_folder_id}"))?;
            let mut moved = 0usize;
            let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

            for id in &message_ids {
                let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())? else {
                    continue;
                };
                if detail.header.account_id != target.account_id {
                    continue;
                }
                if !demo_mode
                    && let Some(uid) = detail.header.imap_uid
                    && let Some(acct) = store
                        .get_account(&detail.header.account_id)
                        .map_err(|e| e.to_string())?
                    && acct.kind == AccountKind::Imap
                    && let Some(src_fld) = store
                        .get_folder(&detail.header.folder_id)
                        .map_err(|e| e.to_string())?
                    && src_fld.imap_name != target.imap_name
                {
                    let key = (
                        acct.id.clone(),
                        src_fld.imap_name.clone(),
                        target.imap_name.clone(),
                    );
                    grouped
                        .entry(key)
                        .or_insert_with(|| (acct, src_fld.imap_name, target.imap_name.clone(), Vec::new()))
                        .3
                        .push(uid);
                }
                if store
                    .move_message_to_folder(id, &target.id)
                    .map_err(|e| e.to_string())?
                {
                    moved += 1;
                }
            }
            Ok((moved, grouped.into_values().collect()))
        })
        .await
        .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_move_messages(&acct, &pw, &src_imap, &dst_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "move",
                                &src_imap,
                                Some(&dst_imap),
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(moved)
}
