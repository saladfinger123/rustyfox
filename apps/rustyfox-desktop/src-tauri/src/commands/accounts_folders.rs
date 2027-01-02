use std::{collections::HashMap, time::Duration};

use futures_util::StreamExt;
use rustyfox_core::{
    mime::encode_mutf7_folder,
    model::{
        Account, AccountKind, AccountSyncPolicy, DivergenceMergePreview,
        DivergenceResolutionAction, DivergenceResolutionReport, Folder, FolderRole,
        FolderRoleOverride, FolderSyncDivergence, TlsMode,
    },
    presets::{PROVIDER_PRESETS, ProviderPreset, lookup_preset_by_email},
};
use rustyfox_proto::{
    autoconfig::{
        DiscoveredMailConfig, DiscoverySource, apply_provider_heuristics,
        discover_mail_config as run_mail_discovery, extract_email_domain,
        hosts_require_cross_domain_confirmation,
    },
    idle::is_auth_error_msg,
    imap::{
        MoveAndResolveOutcome, imap_create_folder, imap_delete_folder, imap_delete_permanently,
        imap_move_messages_and_resolve_uids_with_ensure, imap_rename_folder, imap_set_flags,
        merge_upload_divergence_cancellable, probe_imap_tls,
    },
    smtp::probe_smtp_tls,
};
use rustyfox_storage::{EmlStore, FolderIdRedirect, FolderStats, WindowsCredentialStore};
use serde::Serialize;
use tauri::{Emitter, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::state::{
    AddImapAccountInput, AppState, ImapConnectionTestResult, ProbeCacheKey, RestoreFolderItem,
    TestImapConnectionInput, UpdateImapAccountInput,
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
pub(crate) fn check_cross_domain_host_confirmation(
    email: String,
    imap_host: String,
    smtp_host: Option<String>,
) -> bool {
    hosts_require_cross_domain_confirmation(&email, &imap_host, smtp_host.as_deref())
}

fn is_smtp_auth_error(err_msg: &str) -> bool {
    let lower = err_msg.to_ascii_lowercase();
    lower.contains("535")
        || lower.contains("534")
        || lower.contains("530")
        || lower.contains("auth")
        || lower.contains("password")
        || lower.contains("credential")
}

#[tauri::command]
pub(crate) async fn discover_mail_config(
    state: State<'_, AppState>,
    email: String,
) -> Result<DiscoveredMailConfig, String> {
    let clean_email = email.trim().to_string();
    let domain = extract_email_domain(&clean_email).map_err(|_| {
        state
            .tr("请输入有效的邮箱地址", "Please enter a valid email address")
            .to_string()
    })?;

    if state.demo_mode {
        if let Some(preset) = lookup_preset_by_email(&clean_email) {
            return Ok(DiscoveredMailConfig {
                email: clean_email,
                domain,
                source: DiscoverySource::Preset,
                provider_label: Some(preset.label.to_string()),
                imap_host: preset.imap_host.to_string(),
                imap_port: preset.imap_port,
                imap_tls: preset.imap_tls,
                smtp_host: preset.smtp_host.to_string(),
                smtp_port: preset.smtp_port,
                smtp_tls: preset.smtp_tls,
                send_imap_id: preset.send_imap_id,
                auto_append_sent: preset.auto_append_sent,
                requires_oauth: preset.requires_oauth,
                requires_host_confirmation: false,
                auth_hint: Some(preset.auth_hint.to_string()),
            });
        }
        let imap_host = format!("imap.{domain}");
        let (send_imap_id, auto_append_sent) = apply_provider_heuristics(&imap_host);
        return Ok(DiscoveredMailConfig {
            email: clean_email,
            domain: domain.clone(),
            source: DiscoverySource::HostProbe,
            provider_label: None,
            imap_host,
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: format!("smtp.{domain}"),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id,
            auto_append_sent,
            requires_oauth: false,
            requires_host_confirmation: false,
            auth_hint: None,
        });
    }

    // rustls 0.23.49 deprecates ring's default_provider in favor of aws-lc-rs (PQ),
    // but ring compiles cleanly on aarch64-pc-windows-msvc without CMake/Perl/NASM.
    #[allow(deprecated)]
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }

    let client = reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!("RustyFox/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let fetch_https = |url: String| {
        let client = client.clone();
        async move {
            const MAX_FETCH_BYTES: usize = 64 * 1024;
            let resp = client
                .get(&url)
                .header(
                    reqwest::header::ACCEPT,
                    "application/xml, application/dns-json, text/xml;q=0.9",
                )
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let mut stream = resp.bytes_stream();
            let mut buf = Vec::new();
            while let Some(chunk_res) = stream.next().await {
                let chunk = chunk_res.ok()?;
                let remaining = MAX_FETCH_BYTES.saturating_sub(buf.len());
                if remaining == 0 {
                    break;
                }
                if chunk.len() > remaining {
                    buf.extend_from_slice(&chunk[..remaining]);
                    break;
                }
                buf.extend_from_slice(&chunk);
            }
            Some(String::from_utf8_lossy(&buf).into_owned())
        }
    };

    run_mail_discovery(&clean_email, fetch_https)
        .await
        .map_err(|_| {
            state
                .tr(
                    "未能自动识别该域名的 IMAP / SMTP 服务器，请展开手动配置填写",
                    "Could not auto-detect IMAP / SMTP servers for this domain. Please enter server details manually.",
                )
                .to_string()
        })
}

#[tauri::command]
pub(crate) async fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_accounts().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn parse_tls_mode_opt(raw: Option<&str>, fallback: TlsMode, is_zh: bool) -> Result<TlsMode, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(fallback),
        Some(v) if v.eq_ignore_ascii_case("start_tls") || v.eq_ignore_ascii_case("starttls") => {
            Ok(TlsMode::StartTls)
        }
        Some(v) if v.eq_ignore_ascii_case("implicit_tls") || v.eq_ignore_ascii_case("ssl") => {
            Ok(TlsMode::ImplicitTls)
        }
        Some(other) => Err(format!(
            "{}: {other}",
            if is_zh { "不支持的 TLS 模式" } else { "Unsupported TLS mode" }
        )),
    }
}

#[cfg(test)]
pub(crate) fn validate_folder_leaf_name(raw: &str) -> Result<String, String> {
    validate_folder_leaf_name_with_locale(raw, true)
}

pub(crate) fn validate_folder_leaf_name_with_locale(raw: &str, is_zh: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(if is_zh { "文件夹名称不能为空" } else { "Folder name cannot be empty" }.into());
    }
    if trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        return Err(if is_zh { "文件夹名称不能包含 .." } else { "Folder name cannot contain '..'" }.into());
    }
    if trimmed.contains(['/', '\\', '*', '%']) || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(
            if is_zh {
                "文件夹名称不能包含路径分隔符、通配符或控制字符"
            } else {
                "Folder name cannot contain path separators, wildcards, or control characters"
            }
            .into(),
        );
    }
    Ok(trimmed.to_string())
}

pub(crate) fn enforce_cross_domain_host_confirmation(
    email: &str,
    imap_host: &str,
    smtp_host: Option<&str>,
    confirmed: bool,
    is_zh: bool,
) -> Result<(), String> {
    if confirmed {
        return Ok(());
    }
    if hosts_require_cross_domain_confirmation(email, imap_host, smtp_host) {
        let smtp_label = smtp_host
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("-");
        return Err(if is_zh {
            format!(
                "[CROSS_DOMAIN_HOST_CONFIRM_REQUIRED] 服务器主机（IMAP: {imap_host}, SMTP: {smtp_label}）与邮箱域名不同且不属于内置或已知服务商，请先明确确认主机名后再发送密码。"
            )
        } else {
            format!(
                "[CROSS_DOMAIN_HOST_CONFIRM_REQUIRED] Server host(s) (IMAP: {imap_host}, SMTP: {smtp_label}) differ from the email domain and are not a built-in/known provider. Explicitly confirm the hostnames before sending credentials."
            )
        });
    }
    Ok(())
}

pub(crate) async fn test_imap_connection_inner(
    state: &AppState,
    input: TestImapConnectionInput,
) -> Result<ImapConnectionTestResult, String> {
    let is_zh = state.is_zh();
    let email = input.email.trim().to_string();
    if !email.contains('@') {
        return Err(state.tr("请输入有效的邮箱地址", "Please enter a valid email address").into());
    }
    let preset = lookup_preset_by_email(&email);
    let imap_host = input
        .imap_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.imap_host.to_string()))
        .ok_or_else(|| state.tr("请填写 IMAP 服务器地址", "Please enter the IMAP server host").to_string())?;
    let imap_port = input
        .imap_port
        .or_else(|| preset.map(|p| p.imap_port))
        .unwrap_or(993);
    let imap_tls = parse_tls_mode_opt(
        input.imap_tls.as_deref(),
        preset.map(|p| p.imap_tls).unwrap_or(TlsMode::ImplicitTls),
        is_zh,
    )?;
    let (host_send_imap_id, _host_auto_append_sent) = apply_provider_heuristics(&imap_host);
    let send_imap_id = input
        .send_imap_id
        .or_else(|| preset.map(|p| p.send_imap_id))
        .unwrap_or(false)
        || host_send_imap_id;
    let smtp_host = input
        .smtp_host
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| preset.map(|p| p.smtp_host.to_string()))
        .unwrap_or_default();
    let smtp_port = input
        .smtp_port
        .or_else(|| preset.map(|p| p.smtp_port))
        .unwrap_or(465);
    let smtp_tls = parse_tls_mode_opt(
        input.smtp_tls.as_deref(),
        preset.map(|p| p.smtp_tls).unwrap_or(TlsMode::ImplicitTls),
        is_zh,
    )?;
    let try_smtp_fallback = input.try_smtp_fallback.unwrap_or(false);

    // Existing saved accounts whose hosts have not changed were already confirmed when saved.
    let existing_hosts_unchanged = if let Some(ref aid) = input.account_id {
        let pool = state.db_pool.clone();
        let aid_owned = aid.clone();
        let ih = imap_host.clone();
        let sh = smtp_host.clone();
        tokio::task::spawn_blocking(move || {
            pool.get()
                .ok()
                .and_then(|s| s.get_account(&aid_owned).ok().flatten())
                .is_some_and(|existing| {
                    existing.imap_host.eq_ignore_ascii_case(&ih)
                        && (sh.is_empty() || existing.smtp_host.eq_ignore_ascii_case(&sh))
                })
        })
        .await
        .unwrap_or(false)
    } else {
        false
    };
    enforce_cross_domain_host_confirmation(
        &email,
        &imap_host,
        (!smtp_host.is_empty()).then_some(smtp_host.as_str()),
        input.confirm_cross_domain_hosts || existing_hosts_unchanged,
        is_zh,
    )?;

    if state.demo_mode {
        let sample_folders = if is_zh {
            vec!["收件箱".into(), "已发送".into(), "草稿箱".into(), "归档".into(), "已删除".into()]
        } else {
            vec!["INBOX".into(), "Sent".into(), "Drafts".into(), "Archive".into(), "Trash".into()]
        };
        let smtp_tested = !smtp_host.is_empty();
        return Ok(ImapConnectionTestResult {
            ok: true,
            idle_supported: true,
            id_handshake_sent: send_imap_id,
            folder_count: 5,
            capabilities: vec!["IMAP4rev1".into(), "IDLE".into(), "ID".into(), "MOVE".into()],
            sample_folders,
            smtp_tested,
            smtp_ok: smtp_tested,
            smtp_error: None,
            resolved_smtp_port: smtp_tested.then_some(smtp_port),
            resolved_smtp_tls: smtp_tested.then_some(smtp_tls),
        });
    }

    let pw_err = state
        .tr("请填写客户端授权码 / 应用密码", "Please enter the app password or authorization code")
        .to_string();
    let password = match input.password.filter(|p| !p.trim().is_empty()) {
        Some(p) => p,
        None => {
            if let Some(ref aid) = input.account_id {
                WindowsCredentialStore
                    .get(&format!("account:{aid}"))
                    .map_err(|_| pw_err.clone())?
            } else {
                return Err(pw_err);
            }
        }
    };

    let login_username = input
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| email.clone());

    let mut temp_acct = Account {
        id: input
            .account_id
            .unwrap_or_else(|| format!("probe_{}", Uuid::new_v4().simple())),
        kind: AccountKind::Imap,
        email: email.clone(),
        display_name: email.clone(),
        imap_host,
        imap_port,
        imap_tls,
        smtp_host: smtp_host.clone(),
        smtp_port,
        smtp_tls,
        username: login_username,
        send_imap_id,
        auto_append_sent: true,
    };

    let requires_oauth = preset.is_some_and(|p| p.requires_oauth)
        || temp_acct.imap_host.eq_ignore_ascii_case("outlook.office365.com");
    let oauth_reason = state.tr(
        "当前版本不支持 Microsoft 登录（OAuth2），Outlook.com / Hotmail 通常无法添加。",
        "Microsoft sign-in (OAuth2) is not supported in this version. Outlook.com / Hotmail accounts usually cannot be added.",
    );

    let report = probe_imap_tls(&temp_acct, &password)
        .await
        .map_err(|e| {
            if requires_oauth {
                format!("{oauth_reason} ({e})")
            } else {
                format!(
                    "{}: {e}",
                    state.tr("IMAP 连接测试失败", "IMAP connection test failed")
                )
            }
        })?;
    state.cache_imap_probe(ProbeCacheKey::from_account(&temp_acct, &password), report.clone());
    let sample_folders = report
        .folders
        .iter()
        .take(8)
        .map(|f| f.display_name.clone())
        .collect();

    let (smtp_tested, smtp_ok, smtp_error, resolved_smtp_port, resolved_smtp_tls) =
        if smtp_host.is_empty() {
            (false, false, None, None, None)
        } else {
            match probe_smtp_tls(&temp_acct, &password).await {
                Ok(()) => (true, true, None, Some(smtp_port), Some(smtp_tls)),
                Err(first_err) => {
                    let first_msg = first_err.to_string();
                    if try_smtp_fallback && !is_smtp_auth_error(&first_msg) {
                        let (alt_port, alt_tls) = match (smtp_port, smtp_tls) {
                            (465, TlsMode::ImplicitTls) => (587, TlsMode::StartTls),
                            _ => (465, TlsMode::ImplicitTls),
                        };
                        temp_acct.smtp_port = alt_port;
                        temp_acct.smtp_tls = alt_tls;
                        match probe_smtp_tls(&temp_acct, &password).await {
                            Ok(()) => (true, true, None, Some(alt_port), Some(alt_tls)),
                            Err(second_err) => (
                                true,
                                false,
                                Some(format!(
                                    "{}: {first_msg} / {second_err}",
                                    state.tr("SMTP 验证失败", "SMTP verification failed")
                                )),
                                None,
                                None,
                            ),
                        }
                    } else {
                        (
                            true,
                            false,
                            Some(if requires_oauth {
                                format!("{oauth_reason} ({first_msg})")
                            } else {
                                format!(
                                    "{}: {first_msg}",
                                    state.tr("SMTP 验证失败", "SMTP verification failed")
                                )
                            }),
                            None,
                            None,
                        )
                    }
                }
            }
        };

    Ok(ImapConnectionTestResult {
        ok: true,
        idle_supported: report.idle_supported,
        id_handshake_sent: report.id_handshake_sent,
        folder_count: report.folders.len(),
        capabilities: report.capabilities,
        sample_folders,
        smtp_tested,
        smtp_ok,
        smtp_error,
        resolved_smtp_port,
        resolved_smtp_tls,
    })
}

#[tauri::command]
pub(crate) async fn test_imap_connection(
    state: State<'_, AppState>,
    input: TestImapConnectionInput,
) -> Result<ImapConnectionTestResult, String> {
    test_imap_connection_inner(&state, input).await
}

pub(crate) async fn add_imap_account_inner(
    app: Option<tauri::AppHandle>,
    state: &AppState,
    input: AddImapAccountInput,
) -> Result<Account, String> {
    let is_zh = state.is_zh();
    let email = input.email.trim().to_string();
    if !email.contains('@') {
        return Err(state.tr("请输入有效的邮箱地址", "Please enter a valid email address").into());
    }
    let preset = lookup_preset_by_email(&email);
    let imap_host = input
        .imap_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.imap_host.to_string()))
        .ok_or_else(|| state.tr("请填写 IMAP 服务器地址", "Please enter the IMAP server host").to_string())?;
    let smtp_host = input
        .smtp_host
        .filter(|s| !s.trim().is_empty())
        .or_else(|| preset.map(|p| p.smtp_host.to_string()))
        .ok_or_else(|| state.tr("请填写 SMTP 服务器地址", "Please enter the SMTP server host").to_string())?;
    enforce_cross_domain_host_confirmation(
        &email,
        &imap_host,
        Some(&smtp_host),
        input.confirm_cross_domain_hosts,
        is_zh,
    )?;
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
        is_zh,
    )?;
    let smtp_tls = parse_tls_mode_opt(
        input.smtp_tls.as_deref(),
        preset.map(|p| p.smtp_tls).unwrap_or(TlsMode::ImplicitTls),
        is_zh,
    )?;

    let login_username = input
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| email.clone());

    let (host_send_imap_id, host_auto_append_sent) = apply_provider_heuristics(&imap_host);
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
        username: login_username,
        send_imap_id: input
            .send_imap_id
            .or_else(|| preset.map(|p| p.send_imap_id))
            .unwrap_or(false)
            || host_send_imap_id,
        auto_append_sent: input
            .auto_append_sent
            .or_else(|| preset.map(|p| p.auto_append_sent))
            .unwrap_or(host_auto_append_sent),
    };

    let pool = state.db_pool.clone();
    let password = input.password;
    let pw_err_prefix = state
        .tr(
            "无法保存授权码到 Windows 凭据管理器",
            "Failed to save password to Windows Credential Manager",
        )
        .to_string();
    let has_password = !password.is_empty();

    let probe_report = if has_password && !state.demo_mode {
        let probe_key = ProbeCacheKey::from_account(&account, &password);
        if let Some(cached) = state.take_fresh_imap_probe(&probe_key) {
            Some(cached)
        } else {
            let requires_oauth = preset.is_some_and(|p| p.requires_oauth)
                || account.imap_host.eq_ignore_ascii_case("outlook.office365.com");
            let oauth_reason = state.tr(
                "当前版本不支持 Microsoft 登录（OAuth2），Outlook.com / Hotmail 通常无法添加。",
                "Microsoft sign-in (OAuth2) is not supported in this version. Outlook.com / Hotmail accounts usually cannot be added.",
            );
            match probe_imap_tls(&account, &password).await {
                Ok(rep) => Some(rep),
                Err(err) => {
                    let err_str = err.to_string();
                    if !err.is_transient_network() && is_auth_error_msg(&err_str) {
                        return Err(if requires_oauth {
                            format!("{oauth_reason} ({err_str})")
                        } else {
                            format!(
                                "{}: {err_str}",
                                state.tr("IMAP 认证失败", "IMAP authentication failed")
                            )
                        });
                    }
                    eprintln!(
                        "[accounts] initial IMAP LIST unavailable for {} ({}); creating INBOX only for later sync",
                        account.email, err_str
                    );
                    None
                }
            }
        }
    } else {
        None
    };

    let initial_folders: Option<Vec<(String, String, FolderRole)>> = probe_report.as_ref().map(|r| {
        r.folders
            .iter()
            .map(|f| (f.imap_name.clone(), f.display_name.clone(), f.role))
            .collect()
    });
    let initial_special_use: std::collections::HashSet<String> = probe_report
        .as_ref()
        .map(|r| {
            r.folders
                .iter()
                .filter(|f| f.from_special_use)
                .map(|f| f.imap_name.clone())
                .collect()
        })
        .unwrap_or_default();
    let initial_delimiter = probe_report.as_ref().and_then(|r| r.delimiter.clone());
    let initial_ns_prefix = probe_report.as_ref().and_then(|r| r.namespace_prefix.clone());

    let acct_for_blocking = account.clone();
    let sync_policy_opt = input.sync_policy;
    let saved_policy = tokio::task::spawn_blocking(move || -> Result<AccountSyncPolicy, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .upsert_account(&acct_for_blocking)
            .map_err(|e| e.to_string())?;
        let policy = if let Some(mut pol) = sync_policy_opt {
            pol.account_id = acct_for_blocking.id.clone();
            store
                .upsert_account_sync_policy(&pol)
                .map_err(|e| e.to_string())?
        } else {
            AccountSyncPolicy::default_for_account(&acct_for_blocking.id)
        };
        let created_folders = store
            .populate_initial_imap_folders(
                &acct_for_blocking.id,
                initial_folders.as_deref(),
                initial_delimiter.as_deref(),
                initial_ns_prefix.as_deref(),
            )
            .map_err(|e| e.to_string())?;
        for f in &created_folders {
            if initial_special_use.contains(&f.imap_name) {
                let _ = store.set_folder_special_use(&f.id, true);
            }
        }
        if has_password {
            WindowsCredentialStore
                .set(&format!("account:{}", acct_for_blocking.id), &password)
                .map_err(|e| format!("{pw_err_prefix}: {e}"))?;
        }
        Ok(policy)
    })
    .await
    .map_err(|e| e.to_string())??;

    if has_password
        && !state.demo_mode
        && saved_policy.auto_sync_enabled
        && let Some(app_handle) = app
    {
        crate::tray_idle::spawn_idle_for_account(
            app_handle,
            state.data_dir.clone(),
            &state.idle_handles,
            account.clone(),
        );
    }

    Ok(account)
}

#[tauri::command]
pub(crate) async fn add_imap_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: AddImapAccountInput,
) -> Result<Account, String> {
    add_imap_account_inner(Some(app), &state, input).await
}

pub(crate) async fn update_imap_account_inner(
    app: Option<tauri::AppHandle>,
    state: &AppState,
    input: UpdateImapAccountInput,
) -> Result<Account, String> {
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let (acct, policy) = tokio::task::spawn_blocking(move || -> Result<(Account, AccountSyncPolicy), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut acct = store
            .get_account(&input.id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                format!(
                    "{}: {}",
                    if is_zh { "账户不存在" } else { "Account not found" },
                    input.id
                )
            })?;

        let display = input.display_name.trim();
        if !display.is_empty() {
            acct.display_name = display.to_string();
        }

        if acct.kind == AccountKind::Imap {
            let prev_imap_host = acct.imap_host.clone();
            let prev_smtp_host = acct.smtp_host.clone();
            if let Some(ref uname) = input.username
                && !uname.trim().is_empty()
            {
                acct.username = uname.trim().to_string();
            }
            if let Some(ref host) = input.imap_host
                && !host.trim().is_empty()
            {
                acct.imap_host = host.trim().to_string();
            }
            if let Some(port) = input.imap_port {
                acct.imap_port = port;
            }
            acct.imap_tls = parse_tls_mode_opt(input.imap_tls.as_deref(), acct.imap_tls, is_zh)?;

            if let Some(ref host) = input.smtp_host
                && !host.trim().is_empty()
            {
                acct.smtp_host = host.trim().to_string();
            }
            if let Some(port) = input.smtp_port {
                acct.smtp_port = port;
            }
            acct.smtp_tls = parse_tls_mode_opt(input.smtp_tls.as_deref(), acct.smtp_tls, is_zh)?;

            let hosts_changed = !acct.imap_host.eq_ignore_ascii_case(&prev_imap_host)
                || !acct.smtp_host.eq_ignore_ascii_case(&prev_smtp_host);
            if hosts_changed {
                enforce_cross_domain_host_confirmation(
                    &acct.email,
                    &acct.imap_host,
                    (!acct.smtp_host.is_empty()).then_some(acct.smtp_host.as_str()),
                    input.confirm_cross_domain_hosts,
                    is_zh,
                )?;
            }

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
                .map_err(|e| {
                    format!(
                        "{}: {e}",
                        if is_zh {
                            "无法保存授权码到 Windows 凭据管理器"
                        } else {
                            "Failed to save password to Windows Credential Manager"
                        }
                    )
                })?;
        }

        store.upsert_account(&acct).map_err(|e| e.to_string())?;
        let saved_policy = if let Some(mut pol) = input.sync_policy {
            pol.account_id = acct.id.clone();
            store
                .upsert_account_sync_policy(&pol)
                .map_err(|e| e.to_string())?
        } else {
            store
                .get_account_sync_policy(&acct.id)
                .map_err(|e| e.to_string())?
        };
        Ok((acct, saved_policy))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !state.demo_mode && acct.kind == AccountKind::Imap {
        if policy.auto_sync_enabled {
            if let Some(app_handle) = app {
                crate::tray_idle::spawn_idle_for_account(
                    app_handle,
                    state.data_dir.clone(),
                    &state.idle_handles,
                    acct.clone(),
                );
            }
        } else if let Ok(mut guard) = state.idle_handles.lock()
            && let Some(tx) = guard.remove(&acct.id)
        {
            let _ = tx.send(true);
        }
    }
    Ok(acct)
}

#[tauri::command]
pub(crate) async fn update_imap_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: UpdateImapAccountInput,
) -> Result<Account, String> {
    update_imap_account_inner(Some(app), &state, input).await
}

#[tauri::command]
pub(crate) async fn get_account_sync_policy(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<AccountSyncPolicy, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .get_account_sync_policy(&account_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn save_account_sync_policy(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    policy: AccountSyncPolicy,
) -> Result<AccountSyncPolicy, String> {
    let pool = state.db_pool.clone();
    let (saved, acct_opt) = tokio::task::spawn_blocking(move || -> Result<(AccountSyncPolicy, Option<Account>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let saved = store
            .upsert_account_sync_policy(&policy)
            .map_err(|e| e.to_string())?;
        let acct = store.get_account(&saved.account_id).map_err(|e| e.to_string())?;
        Ok((saved, acct))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !state.demo_mode
        && let Some(acct) = acct_opt
        && acct.kind == AccountKind::Imap
    {
        if saved.auto_sync_enabled {
            crate::tray_idle::spawn_idle_for_account(
                app,
                state.data_dir.clone(),
                &state.idle_handles,
                acct,
            );
        } else if let Ok(mut guard) = state.idle_handles.lock()
            && let Some(tx) = guard.remove(&acct.id)
        {
            let _ = tx.send(true);
        }
    }

    Ok(saved)
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AccountDeleteProgressEvent {
    pub(crate) account_id: String,
    pub(crate) stage: String,
    pub(crate) detail: Option<String>,
}

/// Core account-deletion orchestrator factored out with injectable DB/credential/event/IDLE
/// hooks so both the Tauri IPC command and unit tests exercise the exact same locking,
/// sync-cancellation, phase reporting, and failure-recovery logic.
pub(crate) async fn execute_delete_account_flow<FStage, FDelete, FRecover>(
    state: &AppState,
    account_id: String,
    mut on_stage: FStage,
    delete_fn: FDelete,
    mut on_recover_idle: FRecover,
) -> Result<bool, String>
where
    FStage: FnMut(&str, Option<String>),
    FDelete: FnOnce(String) -> Result<bool, String> + Send + 'static,
    FRecover: FnMut(Account),
{
    let delete_guard = state.begin_account_delete(&account_id)?;
    on_stage("stopping_sync", None);

    // Stop IDLE and periodic reconcile timers immediately so they cannot trigger new syncs.
    let had_idle = if let Ok(mut guard) = state.idle_handles.lock()
        && let Some(tx) = guard.remove(&account_id)
    {
        let _ = tx.send(true);
        true
    } else {
        false
    };
    state.take_sync_dirty_mode(&account_id);

    // Wait for any in-flight sync/IMAP operation (already signalled via `begin_account_delete`)
    // to finish its current atomic step and release `account_sync_lock`.
    let global_guard = state.global_storage_lock.read().await;
    let sync_guard = state.account_sync_lock(&account_id).lock_owned().await;

    on_stage("deleting_data", None);
    let aid_del = account_id.clone();
    let delete_res = tokio::task::spawn_blocking(move || delete_fn(aid_del))
        .await
        .map_err(|e| e.to_string())
        .and_then(|inner| inner);

    match delete_res {
        Ok(deleted) => {
            delete_guard.commit_deleted();
            state.remove_account_status(&account_id);
            state.take_sync_dirty_mode(&account_id);
            state.clear_full_reconcile(&account_id);
            drop(sync_guard);
            drop(global_guard);
            on_stage("done", None);
            Ok(deleted)
        }
        Err(err) => {
            // Check whether the account row still exists in SQLite (e.g., DB error rolled back
            // vs. post-commit local `.eml` directory deletion error).
            let pool_chk = state.db_pool.clone();
            let aid_chk = account_id.clone();
            let surviving_acct = tokio::task::spawn_blocking(move || {
                let store = pool_chk.get().ok()?;
                let acct = store.get_account(&aid_chk).ok().flatten()?;
                let auto_sync = store
                    .get_account_sync_policy(&aid_chk)
                    .map(|p| p.auto_sync_enabled)
                    .unwrap_or(true);
                Some((acct, auto_sync))
            })
            .await
            .ok()
            .flatten();

            if let Some((acct, auto_sync)) = surviving_acct {
                // Roll back `deleting = false` and install a fresh un-cancelled handle so
                // future syncs & IDLE work normally again.
                drop(delete_guard);
                drop(sync_guard);
                drop(global_guard);
                if (had_idle || auto_sync) && acct.kind == AccountKind::Imap && !state.demo_mode {
                    on_recover_idle(acct);
                }
            } else {
                // Account row is already gone from SQLite; finalize deletion state cleanly.
                delete_guard.commit_deleted();
                state.remove_account_status(&account_id);
                state.take_sync_dirty_mode(&account_id);
                state.clear_full_reconcile(&account_id);
                drop(sync_guard);
                drop(global_guard);
            }
            on_stage("error", Some(err.clone()));
            Err(err)
        }
    }
}

#[tauri::command]
pub(crate) async fn delete_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    delete_local_emls: Option<bool>,
) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    let delete_emls = delete_local_emls.unwrap_or(false);
    let aid_evt = account_id.clone();
    let app_evt = app.clone();
    let app_idle = app.clone();
    let data_dir = state.data_dir.clone();

    let state_ref: &AppState = &state;
    execute_delete_account_flow(
        state_ref,
        account_id,
        move |stage, detail| {
            let _ = app_evt.emit(
                "account-delete-progress",
                AccountDeleteProgressEvent {
                    account_id: aid_evt.clone(),
                    stage: stage.to_string(),
                    detail,
                },
            );
        },
        move |aid| {
            let store = pool.get().map_err(|e| e.to_string())?;
            let deleted = store
                .delete_account(&aid, delete_emls)
                .map_err(|e| e.to_string())?;
            if deleted
                && let Err(err) = WindowsCredentialStore.delete(&format!("account:{aid}"))
            {
                eprintln!(
                    "[secrets] warning: failed to remove credential for deleted account {aid}: {err}"
                );
            }
            Ok(deleted)
        },
        move |acct| {
            crate::tray_idle::spawn_idle_for_account(
                app_idle.clone(),
                data_dir.clone(),
                &state_ref.idle_handles,
                acct,
            );
        },
    )
    .await
}

#[tauri::command]
pub(crate) async fn list_folders(state: State<'_, AppState>, account_id: String) -> Result<Vec<Folder>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_folders(&account_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_folder_id_redirects(
    state: State<'_, AppState>,
) -> Result<Vec<FolderIdRedirect>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_folder_id_redirects()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn get_folder_role_overrides(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<Vec<FolderRoleOverride>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_folder_role_overrides(&account_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn set_folder_role_overrides(
    state: State<'_, AppState>,
    account_id: String,
    overrides: Vec<FolderRoleOverride>,
) -> Result<Vec<FolderRoleOverride>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .set_folder_role_overrides(&account_id, &overrides)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_folder_sync_divergences(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<FolderSyncDivergence>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_folder_sync_divergences(account_id.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn preview_divergence_merge(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<DivergenceMergePreview, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .preview_divergence_merge(&folder_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn resolve_folder_sync_divergence(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder_id: String,
    action: DivergenceResolutionAction,
) -> Result<DivergenceResolutionReport, String> {
    let pool = state.db_pool.clone();
    let fid_lookup = folder_id.clone();
    let (div, acct) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let div = store
            .get_folder_sync_divergence(&fid_lookup)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no pending sync divergence for folder: {fid_lookup}"))?;
        let acct = store
            .get_account(&div.account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("account not found: {}", div.account_id))?;
        Ok((div, acct))
    })
    .await
    .map_err(|e| e.to_string())??;

    let _global_guard = state.global_storage_lock.read().await;
    let sync_lock = state.account_sync_lock(&acct.id);
    let _sync_guard = sync_lock.lock().await;

    let report = match action {
        DivergenceResolutionAction::AcceptServer => {
            let pool = state.db_pool.clone();
            let fid = folder_id.clone();
            tokio::task::spawn_blocking(move || {
                let store = pool.get().map_err(|e| e.to_string())?;
                store
                    .resolve_divergence_accept_server(&fid)
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??
        }
        DivergenceResolutionAction::KeepLocalArchive => {
            let pool = state.db_pool.clone();
            let fid = folder_id.clone();
            let archive_label = state
                .tr("本地保留存档", "Local Preserved Archive")
                .to_string();
            tokio::task::spawn_blocking(move || {
                let store = pool.get().map_err(|e| e.to_string())?;
                store
                    .resolve_divergence_keep_local_archive(&fid, &archive_label)
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??
        }
        DivergenceResolutionAction::MergeUpload => {
            if state.demo_mode {
                let pool = state.db_pool.clone();
                let fid = folder_id.clone();
                tokio::task::spawn_blocking(move || -> Result<DivergenceResolutionReport, String> {
                    let store = pool.get().map_err(|e| e.to_string())?;
                    let prev = store
                        .preview_divergence_merge(&fid)
                        .map_err(|e| e.to_string())?;
                    store
                        .clear_folder_sync_divergence(&fid)
                        .map_err(|e| e.to_string())?;
                    Ok(DivergenceResolutionReport {
                        folder_id: fid,
                        action: DivergenceResolutionAction::MergeUpload,
                        resolved: true,
                        processed_count: prev.uploadable_count,
                        skipped_headers_only_count: prev.headers_only_count,
                        deduplicated_count: 0,
                        remaining_count: 0,
                        quarantine_retention_days: rustyfox_core::model::QUARANTINE_RETENTION_DAYS,
                        archive_account_id: None,
                        archive_folder_id: None,
                        stopped_reason: None,
                    })
                })
                .await
                .map_err(|e| e.to_string())??
            } else {
                if acct.kind != AccountKind::Imap {
                    return Err(state
                        .tr("仅 IMAP 账户支持合并补传", "Merge upload is only available for IMAP accounts")
                        .to_string());
                }
                let pw = WindowsCredentialStore
                    .get(&format!("account:{}", acct.id))
                    .map_err(|e| e.to_string())?;
                if pw.is_empty() {
                    return Err(state
                        .tr("缺少账户密码，无法连接服务器补传", "Missing account password for merge upload")
                        .to_string());
                }
                let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
                let pool = state.db_pool.clone();
                let data_dir = state.data_dir.clone();
                let fid = folder_id.clone();
                let acct_for_upload = acct.clone();
                tokio::task::spawn_blocking(move || -> Result<DivergenceResolutionReport, String> {
                    let rt = tokio::runtime::Handle::current();
                    let store = pool.get().map_err(|e| e.to_string())?;
                    let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
                    rt.block_on(merge_upload_divergence_cancellable(
                        &store,
                        &eml_store,
                        &acct_for_upload,
                        &pw,
                        &fid,
                        &mut cancel_rx,
                    ))
                    .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())??
            }
        }
    };

    let _ = app.emit("folder-divergence-changed", serde_json::json!({
        "account_id": div.account_id,
        "folder_id": folder_id,
    }));
    let _ = app.emit("mailbox-updated", ());
    Ok(report)
}

#[tauri::command]
pub(crate) async fn create_folder(
    state: State<'_, AppState>,
    account_id: String,
    name: String,
    parent_folder_id: Option<String>,
) -> Result<Folder, String> {
    let is_zh = state.is_zh();
    let leaf = validate_folder_leaf_name_with_locale(&name, is_zh)?;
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
                .ok_or_else(|| format!("{}: {aid}", if is_zh { "账户不存在" } else { "Account not found" }))?;
            let encoded_leaf = encode_mutf7_folder(&leaf);
            let delim = store
                .get_account_imap_delimiter(&acct.id)
                .unwrap_or_else(|_| "/".to_string());
            let (disp, imap) = if let Some(pid) = parent_id.as_deref().filter(|s| !s.is_empty()) {
                let parent = store
                    .get_folder(pid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("{}: {pid}", if is_zh { "父文件夹不存在" } else { "Parent folder not found" }))?;
                if parent.account_id != acct.id {
                    return Err(
                        if is_zh {
                            "父文件夹不属于当前账户"
                        } else {
                            "Parent folder does not belong to this account"
                        }
                        .into(),
                    );
                }
                (
                    format!("{}/{leaf}", parent.display_name),
                    format!("{}{delim}{encoded_leaf}", parent.imap_name),
                )
            } else {
                if leaf.eq_ignore_ascii_case("INBOX") {
                    return Err(
                        if is_zh {
                            "INBOX 为系统保留目录名称"
                        } else {
                            "INBOX is a reserved system folder name"
                        }
                        .into(),
                    );
                }
                (leaf.clone(), encoded_leaf)
            };
            let existing = store.list_folders(&acct.id).map_err(|e| e.to_string())?;
            if existing.iter().any(|f| {
                f.imap_name.eq_ignore_ascii_case(&imap) || f.display_name.eq_ignore_ascii_case(&disp)
            }) {
                return Err(format!("{}: {disp}", if is_zh { "同名文件夹已存在" } else { "Folder already exists" }));
            }
            Ok((acct, disp, imap))
        })
        .await
        .map_err(|e| e.to_string())??;

    let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
    if cancel_rx.is_cancelled() {
        return Err(state.tr("账户正在删除中，操作已取消", "Operation cancelled because account is being deleted").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
    if cancel_rx.is_cancelled() {
        return Err(state.tr("账户正在删除中，操作已取消", "Operation cancelled because account is being deleted").to_string());
    }
    if !demo_mode && acct.kind == AccountKind::Imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            cancel_rx
                .run(imap_create_folder(&acct, &pw, &imap_name))
                .await
                .map_err(|e| format!("{}: {e}", if is_zh { "远端创建文件夹失败" } else { "Remote folder creation failed" }))?;
        }
    }

    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || -> Result<Folder, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        if store.get_account(&acct.id).map_err(|e| e.to_string())?.is_none() {
            return Err(format!("{}: {}", if is_zh { "账户不存在" } else { "Account not found" }, acct.id));
        }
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
    let is_zh = state.is_zh();
    let leaf = validate_folder_leaf_name_with_locale(&new_name, is_zh)?;
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (acct, old_folder, new_imap, new_display) =
        tokio::task::spawn_blocking(move || -> Result<(Account, Folder, String, String), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("{}: {fid}", if is_zh { "文件夹不存在" } else { "Folder not found" }))?;
            if folder.role != FolderRole::Custom {
                return Err(
                    if is_zh {
                        "系统内置文件夹不允许重命名"
                    } else {
                        "Built-in system folders cannot be renamed"
                    }
                    .into(),
                );
            }
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("{}: {}", if is_zh { "账户不存在" } else { "Account not found" }, folder.account_id))?;

            let encoded_leaf = encode_mutf7_folder(&leaf);
            let delim = store
                .get_account_imap_delimiter(&acct.id)
                .unwrap_or_else(|_| "/".to_string());
            let new_disp = match folder.display_name.rsplit_once('/') {
                Some((prefix, _)) if !prefix.is_empty() => format!("{prefix}/{leaf}"),
                _ => leaf.clone(),
            };
            let split_imap = folder
                .imap_name
                .rsplit_once(delim.as_str())
                .map(|(p, _)| (p, delim.as_str()))
                .or_else(|| folder.imap_name.rsplit_once('/').map(|(p, _)| (p, "/")));
            let new_imap = match split_imap {
                Some((prefix, sep)) if !prefix.is_empty() => format!("{prefix}{sep}{encoded_leaf}"),
                _ => {
                    if leaf.eq_ignore_ascii_case("INBOX") {
                        return Err(
                            if is_zh {
                                "INBOX 为系统保留目录名称"
                            } else {
                                "INBOX is a reserved system folder name"
                            }
                            .into(),
                        );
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
                return Err(format!("{}: {new_disp}", if is_zh { "目标名称的文件夹已存在" } else { "Target folder name already exists" }));
            }
            Ok((acct, folder, new_imap, new_disp))
        })
        .await
        .map_err(|e| e.to_string())??;

    if old_folder.imap_name == new_imap && old_folder.display_name == new_display {
        return Ok(old_folder);
    }

    let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
    if cancel_rx.is_cancelled() {
        return Err(state.tr("账户正在删除中，操作已取消", "Operation cancelled because account is being deleted").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
    if cancel_rx.is_cancelled() {
        return Err(state.tr("账户正在删除中，操作已取消", "Operation cancelled because account is being deleted").to_string());
    }
    if !demo_mode && acct.kind == AccountKind::Imap && old_folder.imap_name != new_imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            cancel_rx
                .run(imap_rename_folder(&acct, &pw, &old_folder.imap_name, &new_imap))
                .await
                .map_err(|e| format!("{}: {e}", if is_zh { "远端重命名文件夹失败" } else { "Remote folder rename failed" }))?;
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
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (acct, folder) = tokio::task::spawn_blocking(move || -> Result<(Account, Folder), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let folder = store
            .get_folder(&fid)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{}: {fid}", if is_zh { "文件夹不存在" } else { "Folder not found" }))?;
        if folder.role != FolderRole::Custom {
            return Err(
                if is_zh {
                    "系统内置文件夹不允许删除"
                } else {
                    "Built-in system folders cannot be deleted"
                }
                .into(),
            );
        }
        let acct = store
            .get_account(&folder.account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{}: {}", if is_zh { "账户不存在" } else { "Account not found" }, folder.account_id))?;
        Ok((acct, folder))
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
    if cancel_rx.is_cancelled() {
        return Err(state.tr("账户正在删除中，操作已取消", "Operation cancelled because account is being deleted").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
    if cancel_rx.is_cancelled() {
        return Err(state.tr("账户正在删除中，操作已取消", "Operation cancelled because account is being deleted").to_string());
    }
    if !demo_mode && acct.kind == AccountKind::Imap {
        let pw = WindowsCredentialStore
            .get(&format!("account:{}", acct.id))
            .unwrap_or_default();
        if !pw.is_empty() {
            cancel_rx
                .run(imap_delete_folder(&acct, &pw, &folder.imap_name))
                .await
                .map_err(|e| format!("{}: {e}", if is_zh { "远端删除文件夹失败" } else { "Remote folder deletion failed" }))?;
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

type FolderWritebackPhaseA = (usize, Account, String, Vec<u32>, Vec<i64>);

async fn finalize_folder_imap_writeback(
    state: &AppState,
    op_ids: &[i64],
    outcome: Result<(), (bool, String)>,
) {
    let pool = state.db_pool.clone();
    let ids = op_ids.to_vec();
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(store) = pool.get() {
            match outcome {
                Ok(()) => {
                    for id in ids {
                        let _ = store.delete_pending_imap_op(id);
                    }
                }
                Err((true, err_str)) => {
                    for id in ids {
                        let _ = store.record_pending_imap_op_transient_error(id, &err_str);
                    }
                }
                Err((false, err_str)) => {
                    for id in ids {
                        let _ = store.mark_pending_imap_op_failed(id, &err_str);
                    }
                }
            }
        }
    })
    .await;
}

#[tauri::command]
pub(crate) async fn mark_folder_all_read(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<usize, String> {
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (updated, acct, folder_imap, uids, op_ids) = tokio::task::spawn_blocking(
        move || -> Result<FolderWritebackPhaseA, String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("{}: {fid}", if is_zh { "文件夹不存在" } else { "Folder not found" }))?;
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("{}: {}", if is_zh { "账户不存在" } else { "Account not found" }, folder.account_id))?;
            store.begin_tx().map_err(|e| e.to_string())?;
            let tx_res = (|| -> Result<(usize, Vec<u32>, Vec<i64>), String> {
                let (updated, uids) = store
                    .mark_folder_all_read(&fid)
                    .map_err(|e| e.to_string())?;
                let mut op_ids = Vec::new();
                if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
                    let payload = serde_json::json!({ "is_read": true, "is_starred": null }).to_string();
                    for &uid in &uids {
                        let op_id = store
                            .enqueue_imap_op(
                                &acct.id,
                                "set_flags",
                                &folder.imap_name,
                                None,
                                uid,
                                &payload,
                                "",
                            )
                            .map_err(|e| e.to_string())?;
                        if !op_ids.contains(&op_id) {
                            op_ids.push(op_id);
                        }
                    }
                }
                Ok((updated, uids, op_ids))
            })();
            let (updated, uids, op_ids) = match tx_res {
                Ok(v) => {
                    store.commit_tx().map_err(|e| e.to_string())?;
                    v
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            };
            Ok((updated, acct, folder.imap_name, uids, op_ids))
        },
    )
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
        let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
        let _global_guard = state.global_storage_lock.read().await;
        let sync_lock = state.account_sync_lock(&acct.id);
        let _sync_guard = sync_lock.lock().await;
        if !cancel_rx.is_cancelled() {
            let (active_op_ids, active_uids) =
                crate::commands::messages::filter_still_pending_ops(&state, &op_ids).await;
            if !active_op_ids.is_empty() && !active_uids.is_empty() {
                let pw = WindowsCredentialStore
                    .get(&format!("account:{}", acct.id))
                    .unwrap_or_default();
                let outcome = if pw.is_empty() {
                    Some(Err((true, "Missing account credential for IMAP mark_folder_all_read".to_string())))
                } else {
                    match cancel_rx
                        .run(imap_set_flags(&acct, &pw, &folder_imap, &active_uids, Some(true), None))
                        .await
                    {
                        Ok(()) => Some(Ok(())),
                        Err(e) if e.is_cancelled() => None,
                        Err(e) => Some(Err((e.is_transient_network(), e.to_string()))),
                    }
                };
                if let Some(outcome) = outcome {
                    finalize_folder_imap_writeback(&state, &active_op_ids, outcome).await;
                }
            }
        }
    }

    Ok(updated)
}

#[tauri::command]
pub(crate) async fn empty_trash_folder(state: State<'_, AppState>, folder_id: String) -> Result<usize, String> {
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let fid = folder_id.clone();

    let (deleted, acct, folder_imap, uids, op_ids) = tokio::task::spawn_blocking(
        move || -> Result<FolderWritebackPhaseA, String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let folder = store
                .get_folder(&fid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("{}: {fid}", if is_zh { "文件夹不存在" } else { "Folder not found" }))?;
            let acct = store
                .get_account(&folder.account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("{}: {}", if is_zh { "账户不存在" } else { "Account not found" }, folder.account_id))?;
            type EmptyTrashTxOut = (usize, Vec<u32>, Vec<i64>, Vec<String>, String, String);
            store.begin_tx().map_err(|e| e.to_string())?;
            let tx_res = (|| -> Result<EmptyTrashTxOut, String> {
                let (deleted, uids, rels, acct_id, trash_seg) = store
                    .empty_trash_folder_db_only(&fid)
                    .map_err(|e| e.to_string())?;
                let mut op_ids = Vec::new();
                if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
                    for &uid in &uids {
                        let op_id = store
                            .enqueue_imap_op(
                                &acct.id,
                                "delete_permanent",
                                &folder.imap_name,
                                None,
                                uid,
                                "{}",
                                "",
                            )
                            .map_err(|e| e.to_string())?;
                        if !op_ids.contains(&op_id) {
                            op_ids.push(op_id);
                        }
                    }
                }
                Ok((deleted, uids, op_ids, rels, acct_id, trash_seg))
            })();
            let (deleted, uids, op_ids, rels, acct_id, trash_seg) = match tx_res {
                Ok(v) => {
                    store.commit_tx().map_err(|e| e.to_string())?;
                    v
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            };
            store.unlink_folder_emls(&acct_id, &trash_seg, &rels);
            let _ = store.refresh_folder_unread_counts();
            Ok((deleted, acct, folder.imap_name, uids, op_ids))
        },
    )
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode && acct.kind == AccountKind::Imap && !uids.is_empty() {
        let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
        let _global_guard = state.global_storage_lock.read().await;
        let sync_lock = state.account_sync_lock(&acct.id);
        let _sync_guard = sync_lock.lock().await;
        if !cancel_rx.is_cancelled() {
            let (active_op_ids, active_uids) =
                crate::commands::messages::filter_still_pending_ops(&state, &op_ids).await;
            if !active_op_ids.is_empty() && !active_uids.is_empty() {
                let pw = WindowsCredentialStore
                    .get(&format!("account:{}", acct.id))
                    .unwrap_or_default();
                let outcome = if pw.is_empty() {
                    Some(Err((true, "Missing account credential for IMAP empty_trash".to_string())))
                } else {
                    match cancel_rx
                        .run(imap_delete_permanently(&acct, &pw, &folder_imap, &active_uids))
                        .await
                    {
                        Ok(()) => Some(Ok(())),
                        Err(e) if e.is_cancelled() => None,
                        Err(e) => Some(Err((e.is_transient_network(), e.to_string()))),
                    }
                };
                if let Some(outcome) = outcome {
                    finalize_folder_imap_writeback(&state, &active_op_ids, outcome).await;
                }
            }
        }
    }

    Ok(deleted)
}

pub(crate) async fn move_messages_to_folder_inner(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    message_ids: Vec<String>,
    target_folder_id: String,
) -> Result<Vec<RestoreFolderItem>, String> {
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    type ImapMoveGroup = (Account, String, String, String, bool, Vec<u32>, Vec<i64>, Vec<(String, String)>);
    let (moved_items, groups) = tokio::task::spawn_blocking(
        move || -> Result<(Vec<RestoreFolderItem>, Vec<ImapMoveGroup>), String> {
            let store = pool.get().map_err(|e| e.to_string())?;
            let target = store
                .get_folder(&target_folder_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| {
                    format!(
                        "{}: {target_folder_id}",
                        if is_zh { "目标文件夹不存在" } else { "Target folder not found" }
                    )
                })?;
            let ensure_target = target.uid_validity.is_none()
                && target.last_uid == 0
                && !target.imap_name.eq_ignore_ascii_case("INBOX");
            let mut moved_items: Vec<RestoreFolderItem> = Vec::new();
            let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

            let mut deferred_moves: Vec<rustyfox_storage::PendingEmlMove> = Vec::new();
            store.begin_tx().map_err(|e| e.to_string())?;
            let tx_res = (|| -> Result<(), String> {
                for id in &message_ids {
                    let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())? else {
                        continue;
                    };
                    if detail.header.account_id != target.account_id {
                        continue;
                    }
                    let (was_moved, mv_plan) = store
                        .move_message_db_only(id, &target.id, true)
                        .map_err(|e| e.to_string())?;
                    if was_moved {
                        moved_items.push(RestoreFolderItem {
                            message_id: id.clone(),
                            folder_id: detail.header.folder_id.clone(),
                        });
                        if let Some(mv) = mv_plan {
                            deferred_moves.push(mv);
                        }
                    }
                    if !demo_mode
                        && was_moved
                        && let Some(acct) = store
                            .get_account(&detail.header.account_id)
                            .map_err(|e| e.to_string())?
                        && acct.kind == AccountKind::Imap
                    {
                        let origin = if let Some(uid) = detail.header.imap_uid {
                            store
                                .get_folder(&detail.header.folder_id)
                                .map_err(|e| e.to_string())?
                                .map(|f| (None, f.imap_name, uid))
                        } else {
                            store
                                .get_pending_move_origin(id)
                                .map_err(|e| e.to_string())?
                                .map(|(op_id, src_imap, uid)| (Some(op_id), src_imap, uid))
                        };
                        if let Some((origin_op_id, src_imap, uid)) = origin {
                            if src_imap == target.imap_name {
                                if let Some(op_id) = origin_op_id {
                                    store
                                        .cancel_pending_move_and_restore_uid(op_id, id, &target.id, uid)
                                        .map_err(|e| e.to_string())?;
                                }
                            } else {
                                let payload = if ensure_target {
                                    r#"{"ensure_target_folder":true}"#
                                } else {
                                    "{}"
                                };
                                let op_id = store
                                    .enqueue_imap_op_for_message(
                                        &acct.id,
                                        "move",
                                        &src_imap,
                                        Some(&target.imap_name),
                                        uid,
                                        payload,
                                        "",
                                        Some(id),
                                    )
                                    .map_err(|e| e.to_string())?;
                                let key = (
                                    acct.id.clone(),
                                    src_imap.clone(),
                                    target.imap_name.clone(),
                                );
                                let entry = grouped
                                    .entry(key)
                                    .or_insert_with(|| (acct, src_imap, target.imap_name.clone(), target.id.clone(), ensure_target, Vec::new(), Vec::new(), Vec::new()));
                                entry.4 = entry.4 || ensure_target;
                                if !entry.5.contains(&uid) {
                                    entry.5.push(uid);
                                }
                                if !entry.6.contains(&op_id) {
                                    entry.6.push(op_id);
                                }
                                if let Some(ref rfc_id) = detail.header.rfc_message_id
                                    && !rfc_id.trim().is_empty()
                                {
                                    entry.7.push((id.clone(), rfc_id.clone()));
                                }
                            }
                        }
                    }
                }
                Ok(())
            })();
            match tx_res {
                Ok(()) => {
                    store.commit_tx().map_err(|e| e.to_string())?;
                    store.apply_pending_eml_moves(&deferred_moves);
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            }
            Ok((moved_items, grouped.into_values().collect()))
        })
        .await
        .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, target_fid, ensure_target, _uids, op_ids, msg_rfc_ids) in groups {
            let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
            let _global_guard = state.global_storage_lock.read().await;
            let sync_lock = state.account_sync_lock(&acct.id);
            let _sync_guard = sync_lock.lock().await;
            if cancel_rx.is_cancelled() {
                continue;
            }
            let (active_op_ids, active_uids) =
                crate::commands::messages::filter_still_pending_ops(state, &op_ids).await;
            if active_op_ids.is_empty() || active_uids.is_empty() {
                continue;
            }
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            let outcome = if pw.is_empty() {
                Some(crate::commands::messages::MoveWritebackResult::Transient(
                    "Missing account credential for IMAP move_folder".to_string(),
                ))
            } else {
                match cancel_rx
                    .run(imap_move_messages_and_resolve_uids_with_ensure(
                        &acct,
                        &pw,
                        &src_imap,
                        &dst_imap,
                        &active_uids,
                        &msg_rfc_ids,
                        ensure_target,
                    ))
                    .await
                {
                    Ok(MoveAndResolveOutcome::Moved {
                        resolved_uids,
                        target_created,
                    }) => {
                        if target_created {
                            crate::commands::messages::emit_folder_auto_created(app, &acct.id, &dst_imap);
                        }
                        crate::commands::messages::backfill_moved_uids(state, &target_fid, resolved_uids).await;
                        Some(crate::commands::messages::MoveWritebackResult::Ok)
                    }
                    Ok(MoveAndResolveOutcome::PermanentRejection {
                        reason,
                        existing_source_uids,
                    }) => Some(
                        crate::commands::messages::MoveWritebackResult::PermanentRejection {
                            reason,
                            existing_source_uids,
                        },
                    ),
                    Err(e) if e.is_cancelled() => None,
                    Err(e) => {
                        if e.is_transient_network() {
                            Some(crate::commands::messages::MoveWritebackResult::Transient(
                                e.to_string(),
                            ))
                        } else {
                            Some(
                                crate::commands::messages::MoveWritebackResult::RetryableProtocol(
                                    e.to_string(),
                                ),
                            )
                        }
                    }
                }
            };
            if let Some(outcome) = outcome {
                crate::commands::messages::finalize_imap_move_writeback(
                    state,
                    app,
                    &active_op_ids,
                    outcome,
                )
                .await;
            }
        }
    }

    Ok(moved_items)
}

#[tauri::command]
pub(crate) async fn move_messages_to_folder(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_folder_id: String,
) -> Result<Vec<RestoreFolderItem>, String> {
    move_messages_to_folder_inner(&state, Some(&app), message_ids, target_folder_id).await
}

#[tauri::command]
pub(crate) async fn get_folder_stats(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<FolderStats, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.get_folder_stats(&folder_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn open_folder_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<(), String> {
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let target = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let mail_root = eml_store.mail_root();
        let mut dir = store
            .resolve_folder_dir(&folder_id, &eml_store)
            .map_err(|e| e.to_string())?;
        while !dir.is_dir() && dir != mail_root && dir.starts_with(&mail_root) {
            if let Some(parent) = dir.parent() {
                dir = parent.to_path_buf();
            } else {
                break;
            }
        }
        if !dir.starts_with(&mail_root) {
            return Err("resolved folder directory escapes Mail root".to_string());
        }
        Ok(dir)
    })
    .await
    .map_err(|e| e.to_string())??;
    app.opener()
        .open_path(target.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| e.to_string())
}
