#![forbid(unsafe_code)]

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32},
    },
};

use rustyfox_core::model::AccountKind;
use rustyfox_mcp_core::{
    McpContext, McpEventBus,
    http::spawn_embedded_http_server,
    policy::{McpPolicy, default_policy_path, load_or_default_policy},
};
use rustyfox_storage::{StoragePool, StorageStore};
use tauri::{
    Emitter, Manager,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_window_state::StateFlags;
use uuid::Uuid;

mod commands;
mod demo;
mod logging;
mod mailto;
mod state;
mod taskbar_badge;
mod tray_idle;

#[cfg(test)]
mod tests;

use demo::seed_demo_data;
use mailto::{extract_mailto_from_args, parse_mailto_uri};
use state::{AppState, default_data_dir_with_conflict, load_or_create_bearer_token};
use tray_idle::{
    TRAY_ID, build_tray_menu, compute_total_unread, format_tray_tooltip, handle_tray_otp_click,
    reveal_main_window, spawn_idle_for_account,
};

fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            tray_idle::get_shell_status,
            tray_idle::set_window_theme,
            tray_idle::set_app_behavior_prefs,
            tray_idle::set_app_language,
            tray_idle::update_tray_unread_count,
            tray_idle::set_taskbar_badge_mode,
            tray_idle::send_test_notification,
            tray_idle::quit_app,
            tray_idle::take_pending_mailto,
            tray_idle::list_account_statuses,
            commands::accounts_folders::list_presets,
            commands::accounts_folders::lookup_preset,
            commands::accounts_folders::check_cross_domain_host_confirmation,
            commands::accounts_folders::discover_mail_config,
            commands::accounts_folders::list_accounts,
            commands::accounts_folders::get_account_sync_policy,
            commands::accounts_folders::save_account_sync_policy,
            commands::accounts_folders::test_imap_connection,
            commands::accounts_folders::add_imap_account,
            commands::accounts_folders::update_imap_account,
            commands::accounts_folders::delete_account,
            commands::accounts_folders::list_folders,
            commands::accounts_folders::list_folder_id_redirects,
            commands::accounts_folders::get_folder_role_overrides,
            commands::accounts_folders::set_folder_role_overrides,
            commands::accounts_folders::list_folder_sync_divergences,
            commands::accounts_folders::preview_divergence_merge,
            commands::accounts_folders::resolve_folder_sync_divergence,
            commands::accounts_folders::create_folder,
            commands::accounts_folders::rename_folder,
            commands::accounts_folders::delete_folder,
            commands::accounts_folders::mark_folder_all_read,
            commands::accounts_folders::empty_trash_folder,
            commands::accounts_folders::get_folder_stats,
            commands::accounts_folders::open_folder_dir,
            commands::messages::search_messages,
            commands::messages::parse_search_query,
            commands::messages::format_search_query,
            commands::messages::get_search_local_coverage,
            commands::messages::list_saved_searches,
            commands::messages::save_search_preset,
            commands::messages::rename_saved_search,
            commands::messages::delete_saved_search,
            commands::messages::list_thread_headers,
            commands::messages::list_attachments_center,
            commands::messages::get_message_detail,
            commands::messages::hydrate_message_content,
            commands::messages::get_thread_item_body,
            commands::messages::get_message_raw_source,
            commands::messages::get_message_unsubscribe_info,
            commands::messages::unsubscribe_one_click,
            commands::messages::export_message_eml,
            commands::messages::set_message_flags,
            commands::messages::move_messages_to_role,
            commands::accounts_folders::move_messages_to_folder,
            commands::messages::restore_messages_to_folders,
            commands::messages::delete_messages_permanently,
            commands::messages::bulk_action_by_query,
            commands::org_mcp::list_labels,
            commands::org_mcp::upsert_label,
            commands::org_mcp::delete_label,
            commands::org_mcp::get_labels_for_messages,
            commands::org_mcp::set_messages_label,
            commands::org_mcp::list_filters,
            commands::org_mcp::upsert_filter,
            commands::org_mcp::delete_filter,
            commands::org_mcp::reorder_filters,
            commands::org_mcp::run_filters_on_folder,
            commands::compose_sync::save_draft,
            commands::compose_sync::get_draft,
            commands::compose_sync::list_drafts,
            commands::compose_sync::delete_draft,
            commands::compose_sync::list_draft_attachments,
            commands::compose_sync::send_email_ui,
            commands::compose_sync::schedule_send_email_ui,
            commands::compose_sync::schedule_user_send_email_ui,
            commands::compose_sync::reschedule_outbox_message_ui,
            commands::compose_sync::send_scheduled_outbox_now_ui,
            commands::compose_sync::cancel_scheduled_send_ui,
            commands::compose_sync::cancel_all_scheduled_outbox_ui,
            commands::compose_sync::flush_scheduled_outbox_ui,
            commands::compose_sync::check_outgoing_recipients,
            commands::compose_sync::list_outbox_messages,
            commands::compose_sync::retry_outbox_message,
            commands::compose_sync::move_outbox_to_draft,
            commands::compose_sync::discard_outbox_message,
            commands::compose_sync::list_followup_reminders_ui,
            commands::compose_sync::get_message_followup_ui,
            commands::compose_sync::set_message_followup_ui,
            commands::compose_sync::snooze_followup_reminder_ui,
            commands::compose_sync::mark_followup_done_ui,
            commands::compose_sync::cancel_followup_reminder_ui,
            commands::compose_sync::resolve_followup_location_ui,
            commands::compose_sync::check_scheduled_and_followups_now_ui,
            commands::compose_sync::sync_account_ui,
            commands::compose_sync::sync_folder_ui,
            commands::compose_sync::sync_folder_older_ui,
            commands::compose_sync::import_mbox_ui,
            commands::compose_sync::import_eml_ui,
            commands::compose_sync::export_mbox_ui,
            commands::compose_sync::rebuild_index_ui,
            commands::client_import::scan_email_clients,
            commands::client_import::inspect_manual_client_profile,
            commands::client_import::authorize_external_account_storage,
            commands::client_import::get_client_import_state,
            commands::client_import::clear_client_import_result,
            commands::client_import::check_client_import_disk_space,
            commands::client_import::start_client_import,
            commands::client_import::cancel_client_import,
            commands::compose_sync::list_pending_imap_ops,
            commands::compose_sync::retry_pending_imap_ops,
            commands::compose_sync::discard_pending_imap_ops,
            commands::attachments::pick_dialog_path,
            commands::attachments::extract_attachment_to_downloads,
            commands::attachments::extract_attachment_to_path,
            commands::attachments::extract_all_attachments_to_dir,
            commands::attachments::open_attachment_with_system_app,
            commands::attachments::fetch_message_calendar_invite,
            commands::attachments::open_calendar_invite_with_system_app,
            commands::attachments::read_attachment_preview,
            commands::attachments::read_attachment_binary,
            commands::attachments::list_tnef_attachments,
            commands::attachments::extract_tnef_attachment_to_downloads,
            commands::attachments::extract_tnef_attachment_to_path,
            commands::attachments::open_tnef_attachment_with_system_app,
            commands::attachments::read_tnef_attachment_preview,
            commands::attachments::read_tnef_attachment_binary,
            commands::messages::fetch_remote_images,
            commands::messages::list_trusted_remote_senders,
            commands::messages::trust_remote_sender,
            commands::messages::untrust_remote_sender,
            commands::org_mcp::list_account_signatures,
            commands::org_mcp::set_account_signature,
            commands::org_mcp::list_signatures,
            commands::org_mcp::upsert_signature,
            commands::org_mcp::delete_signature,
            commands::org_mcp::set_default_signature,
            commands::org_mcp::sanitize_signature_html_ui,
            commands::org_mcp::validate_signature_image_ui,
            commands::org_mcp::import_signature_html_file,
            commands::org_mcp::list_contacts,
            commands::org_mcp::upsert_contact,
            commands::org_mcp::delete_contact,
            commands::org_mcp::suggest_contacts,
            commands::org_mcp::import_contacts_vcf,
            commands::org_mcp::export_contacts_vcf,
            commands::org_mcp::get_mcp_settings,
            commands::org_mcp::save_mcp_policy_ui,
            commands::org_mcp::list_mcp_approvals,
            commands::org_mcp::resolve_mcp_approval,
            commands::org_mcp::list_mcp_audit_log,
            commands::org_mcp::list_skill_targets,
            commands::org_mcp::install_skill_targets,
            commands::org_mcp::uninstall_skill_target,
            commands::org_mcp::export_skill_to_dir,
            commands::org_mcp::open_external_url,
            commands::org_mcp::open_data_dir,
            commands::org_mcp::open_quarantine_dir,
            logging::get_diagnostics_summary,
            commands::messages::build_reply_quote_ui,
            commands::updater::check_for_update,
            commands::updater::install_pending_update,
        ])
        .constant(
            "TWO_LEVEL_PUBLIC_SUFFIXES",
            rustyfox_core::sender_warnings::TWO_LEVEL_PUBLIC_SUFFIXES,
        )
        .dangerously_cast_bigints_to_number()
        .error_handling(tauri_specta::ErrorHandlingMode::Throw)
}

pub(crate) fn run_startup_maintenance_for_account(
    store: &rustyfox_storage::StorageStore,
    acct_id: &str,
    imap_host: Option<&str>,
    need_rethread: bool,
    need_auth: bool,
) -> usize {
    // Re-verify the account still exists after acquiring `account_sync_lock` so a concurrent
    // delete never gets resurrected with orphaned `maintenance_tasks` rows.
    if !matches!(store.get_account(acct_id), Ok(Some(_))) {
        return 0;
    }
    let mut total_changed = 0usize;
    if need_rethread {
        let _ = store.upsert_maintenance_task("rethread_v022", acct_id, "running", 0, 0);
        if let Ok(n) = store.rethread_account(acct_id) {
            total_changed += n;
            if matches!(store.get_account(acct_id), Ok(Some(_))) {
                let _ = store.upsert_maintenance_task(
                    "rethread_v022",
                    acct_id,
                    "done",
                    n as i64,
                    n as i64,
                );
            }
        }
    }
    if need_auth && matches!(store.get_account(acct_id), Ok(Some(_))) {
        let _ = store.upsert_maintenance_task("sender_auth_v022", acct_id, "running", 0, 0);
        if let Ok(n) = store.backfill_sender_auth_account(acct_id, imap_host) {
            total_changed += n;
            if matches!(store.get_account(acct_id), Ok(Some(_))) {
                let _ = store.upsert_maintenance_task(
                    "sender_auth_v022",
                    acct_id,
                    "done",
                    n as i64,
                    n as i64,
                );
            }
        }
    }
    total_changed
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let specta_ipc = specta_builder();
    #[cfg(debug_assertions)]
    {
        let bindings_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
        let _ = specta_ipc.export(specta_typescript::Typescript::default(), &bindings_path);
    }
    let demo_mode = std::env::var("RUSTYFOX_DEMO_DATA")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let (data_dir, data_dir_conflict) = default_data_dir_with_conflict(demo_mode);
    let policy_path = if demo_mode {
        data_dir.join("mcp_policy.toml")
    } else {
        default_policy_path()
    };

    if demo_mode {
        seed_demo_data(&data_dir).expect("failed to seed demo dataset");
    } else {
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = StorageStore::open_file(&data_dir.join("rustyfox.db"));
        // Silently update previously-installed, unmodified Agent Skill files after app upgrades.
        // Never installs new targets on first launch and never overwrites user-modified files.
        let skill_data_dir = data_dir.clone();
        std::thread::spawn(move || {
            if let Some(env) = rustyfox_mcp_core::DetectionEnv::from_system() {
                let updated = rustyfox_mcp_core::auto_update_installed_skills(
                    &skill_data_dir,
                    &env.home_dir,
                );
                if !updated.is_empty() {
                    eprintln!(
                        "[rustyfox-desktop] auto-updated installed skill targets: {}",
                        updated.join(", ")
                    );
                }
            }
        });
    }

    let (bearer_token, token_warning) = if demo_mode {
        (
            format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
            None,
        )
    } else {
        load_or_create_bearer_token()
    };
    let policy = load_or_default_policy(&policy_path).unwrap_or_else(|_| McpPolicy::fail_closed());
    let initial_bind = policy.server.http_bind.clone();
    let launch_args: Vec<String> = std::env::args().collect();
    let initial_mailto = extract_mailto_from_args(&launch_args);

    let builder = tauri::Builder::default()
        // Register single-instance FIRST so duplicate launches exit before binding MCP HTTP/SQLite
        // and forward any Windows `mailto:` argument to the already-running instance.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            reveal_main_window(app);
            if let Some(payload) = extract_mailto_from_args(&argv) {
                let _ = app.emit("open-mailto", payload);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        // Persist multi-monitor size/position/maximized only; omit VISIBLE (tray-safe) and DECORATIONS (frameless-safe).
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_decorum::init())
        .plugin(tauri_plugin_updater::Builder::new().build());

    builder
        .setup(move |app| {
            let mut mica_applied = false;
            let mut mica_status = String::from("not-windows");
            // Do NOT call `window.create_overlay_titlebar()`: decorum injects a fixed full-width
            // z-index:100 drag div over the top 32px that blocks all custom titlebar buttons.
            // Instead we keep `tauri_plugin_decorum` registered so the Maximize button can invoke
            // `plugin:decorum|show_snap_overlay` directly on hover while custom drag spacers handle dragging.
            let decorum_status = String::from("Snap Layouts command ready (no overlay blocker)");

            if let Some(window) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                {
                    match window_vibrancy::apply_mica(&window, None) {
                        Ok(()) => {
                            mica_applied = true;
                            mica_status = String::from("Windows 11 Mica active");
                        }
                        Err(e) => {
                            mica_status = format!("Solid surface fallback: {e}");
                        }
                    }
                }
            }

            let cold_mailto = initial_mailto.or_else(|| {
                app.deep_link()
                    .get_current()
                    .ok()
                    .flatten()
                    .and_then(|urls| urls.iter().find_map(|u| parse_mailto_uri(u.as_str())))
            });

            let db_pool = StoragePool::for_data_dir(&data_dir);
            let mcp_event_bus = McpEventBus::default();
            let mcp_approval_broker = rustyfox_mcp_core::McpApprovalBroker::new();
            let sync_locks = std::sync::Arc::new(Mutex::new(HashMap::new()));
            let sync_cancels = rustyfox_proto::sync::SyncCancelRegistry::new();
            let global_storage_lock = std::sync::Arc::new(tokio::sync::RwLock::new(()));
            let initial_statuses = if demo_mode {
                let mut m = HashMap::new();
                m.insert(
                    "demo_acc_1".to_string(),
                    state::AccountStatusEntry::new_connected(Some(chrono::Utc::now().timestamp())),
                );
                m
            } else {
                HashMap::new()
            };
            app.manage(AppState {
                data_dir: data_dir.clone(),
                data_dir_conflict: data_dir_conflict.clone(),
                policy_path: policy_path.clone(),
                db_pool: db_pool.clone(),
                demo_mode,
                mica_applied,
                mica_status,
                decorum_status,
                mcp_bearer_token: bearer_token.clone(),
                mcp_token_warning: token_warning,
                mcp_endpoint: Mutex::new(initial_bind.clone()),
                mcp_running: Mutex::new(false),
                mcp_event_bus: mcp_event_bus.clone(),
                mcp_approval_broker: mcp_approval_broker.clone(),
                idle_handles: Mutex::new(HashMap::new()),
                desktop_notifications: AtomicBool::new(true),
                locale_is_zh: AtomicBool::new(true),
                taskbar_badge_mode: Mutex::new(taskbar_badge::TaskbarBadgeMode::Count),
                last_unread_total: AtomicU32::new(0),
                badge_cache: Mutex::new(taskbar_badge::TaskbarBadgeCache::default()),
                badge_frontend_synced: AtomicBool::new(false),
                last_notified_message: Mutex::new(None),
                pending_mailto: Mutex::new(cold_mailto),
                pending_update: Mutex::new(None),
                update_in_flight: AtomicBool::new(false),
                approved_read_paths: Mutex::new(HashSet::new()),
                approved_write_paths: Mutex::new(HashSet::new()),
                sync_locks: std::sync::Arc::clone(&sync_locks),
                sync_cancels: sync_cancels.clone(),
                global_storage_lock: std::sync::Arc::clone(&global_storage_lock),
                last_full_reconcile: Mutex::new(HashMap::new()),
                sync_dirty: Mutex::new(HashMap::new()),
                bg_sync_active: Mutex::new(HashSet::new()),
                account_statuses: Mutex::new(initial_statuses),
                recent_otps: Mutex::new(std::collections::VecDeque::new()),
                probe_cache: Mutex::new(HashMap::new()),
                client_import_profiles: Mutex::new(HashMap::new()),
                client_import_cancel: Mutex::new(None),
                client_import_runtime: std::sync::Arc::new(Mutex::new(
                    state::ClientImportStateSnapshot::idle(),
                )),
                scheduler_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
                startup_recovery_tx: std::sync::Arc::new(tokio::sync::watch::channel(false).0),
            });

            let deep_link_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                if let Some(payload) = event
                    .urls()
                    .iter()
                    .find_map(|u| parse_mailto_uri(u.as_str()))
                {
                    reveal_main_window(&deep_link_handle);
                    let _ = deep_link_handle.emit("open-mailto", payload);
                }
            });

            // Build Windows system tray icon & context menu
            if let Ok(tray_menu) = build_tray_menu(app.handle(), true) {
                let initial_unread = compute_total_unread(&db_pool);
                let mut builder = TrayIconBuilder::with_id(TRAY_ID)
                    .menu(&tray_menu)
                    .show_menu_on_left_click(false)
                    .tooltip(format_tray_tooltip(initial_unread, true))
                    .on_menu_event(|app_handle, event| match event.id().as_ref() {
                        "tray_otp_0" => {
                            handle_tray_otp_click(app_handle, 0);
                        }
                        "tray_otp_1" => {
                            handle_tray_otp_click(app_handle, 1);
                        }
                        "tray_otp_2" => {
                            handle_tray_otp_click(app_handle, 2);
                        }
                        "tray_show_hide" => {
                            if let Some(win) = app_handle.get_webview_window("main") {
                                let visible = win.is_visible().unwrap_or(false);
                                let minimized = win.is_minimized().unwrap_or(false);
                                if visible && !minimized {
                                    taskbar_badge::invalidate_taskbar_badge_applied(app_handle);
                                    let _ = win.hide();
                                } else {
                                    reveal_main_window(app_handle);
                                }
                            }
                        }
                        "tray_sync_all" => {
                            let _ = app_handle.emit("tray-action", "sync_all");
                        }
                        "tray_compose" => {
                            reveal_main_window(app_handle);
                            let _ = app_handle.emit("tray-action", "compose");
                        }
                        "tray_quit" => {
                            let _ = app_handle.emit("tray-action", "quit");
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                        | TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => {
                            let app_handle = tray.app_handle();
                            reveal_main_window(app_handle);
                            let st = app_handle.state::<AppState>();
                            if let Ok(mut guard) = st.last_notified_message.lock()
                                && let Some(target) = guard.take()
                            {
                                let _ = app_handle.emit("open-message", target);
                            }
                        }
                        _ => {}
                    });
                if let Some(icon) = app.default_window_icon().cloned() {
                    builder = builder.icon(icon);
                }
                let _ = builder.build(app);
                // Sync initial Windows taskbar overlay badge with startup unread count and
                // schedule delayed reapplies (160ms + ~1s) in case Explorer creates the taskbar
                // button asynchronously after window setup.
                taskbar_badge::apply_taskbar_badge(app.handle(), initial_unread, true);
                taskbar_badge::schedule_taskbar_badge_delayed_reapply(app.handle());
            }

            // Startup hygiene (A4 + A5 + A3 crash recovery): clean stale .eml.tmp.* files,
            // purge >30d quarantine, prune >24h attachment cache, resume any interrupted
            // ghost-folder .eml relocations, and write a sanitized startup log entry.
            let startup_dir = data_dir.clone();
            let startup_pool = db_pool.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let mut tmp_cleaned = 0usize;
                let mut q_purged = 0usize;
                if let Ok(eml_store) = rustyfox_storage::EmlStore::new(&startup_dir) {
                    tmp_cleaned = eml_store.cleanup_stale_tmp_files();
                    q_purged = eml_store.purge_expired_quarantine(30);
                }
                let att_cleaned = commands::attachments::cleanup_attachment_cache(&startup_dir, 86_400);
                let emls_relocated = startup_pool
                    .get()
                    .ok()
                    .and_then(|store| store.drain_pending_eml_relocations(None).ok())
                    .unwrap_or(0);
                logging::log_info(
                    &startup_dir,
                    "startup",
                    &format!(
                        "version={} tmp_cleaned={tmp_cleaned} quarantine_purged={q_purged} att_cache_pruned={att_cleaned} emls_relocated={emls_relocated}",
                        env!("CARGO_PKG_VERSION")
                    ),
                );
            });

            // Recover any interrupted outbox deliveries (`sending -> unknown`), pause leftover
            // undo windows / >10m missed scheduled sends, then release the startup gate and
            // run the periodic scheduler + follow-up loop sequentially in one task.
            commands::compose_sync::spawn_outbox_recovery_and_scheduler_loop(app.handle().clone());

            // Background v0.2.2 maintenance tasks (A1 rethread + A3 sender_auth backfill).
            // Runs off-thread per account under `account_sync_lock` so startup and UI stay responsive.
            if !demo_mode {
                let maint_app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let st = maint_app.state::<AppState>();
                    let pool = st.db_pool.clone();
                    let accounts = match tokio::task::spawn_blocking({
                        let pool = pool.clone();
                        move || pool.get().and_then(|s| s.list_accounts())
                    })
                    .await
                    {
                        Ok(Ok(accts)) => accts,
                        _ => return,
                    };

                    let mut any_changed = false;
                    for acct in accounts {
                        let pool_check = pool.clone();
                        let aid_check = acct.id.clone();
                        let needs = tokio::task::spawn_blocking(move || -> (bool, bool) {
                            let Ok(store) = pool_check.get() else {
                                return (false, false);
                            };
                            let need_rethread = store
                                .get_maintenance_task_status("rethread_v022", &aid_check)
                                .ok()
                                .flatten()
                                .as_deref()
                                != Some("done");
                            let need_auth = store
                                .get_maintenance_task_status("sender_auth_v022", &aid_check)
                                .ok()
                                .flatten()
                                .as_deref()
                                != Some("done");
                            (need_rethread, need_auth)
                        })
                        .await
                        .unwrap_or((false, false));

                        if !needs.0 && !needs.1 {
                            continue;
                        }

                        if st.is_account_deleting(&acct.id) {
                            continue;
                        }
                        let sync_lock = st.account_sync_lock(&acct.id);
                        let _sync_guard = sync_lock.lock_owned().await;
                        if st.is_account_deleting(&acct.id) {
                            continue;
                        }

                        let pool_run = pool.clone();
                        let acct_id = acct.id.clone();
                        let imap_host = (acct.kind == AccountKind::Imap && !acct.imap_host.trim().is_empty())
                            .then(|| acct.imap_host.clone());
                        let changed = tokio::task::spawn_blocking(move || -> usize {
                            let Ok(store) = pool_run.get() else {
                                return 0;
                            };
                            run_startup_maintenance_for_account(
                                &store,
                                &acct_id,
                                imap_host.as_deref(),
                                needs.0,
                                needs.1,
                            )
                        })
                        .await
                        .unwrap_or(0);

                        if changed > 0 {
                            any_changed = true;
                        }
                    }

                    if any_changed {
                        let _ = maint_app.emit("mailbox-updated", ());
                    }
                });
            }

            if !demo_mode
                && let Ok(store) = db_pool.get()
                && let Ok(accounts) = store.list_accounts()
            {
                let st = app.state::<AppState>();
                for acct in accounts {
                    if acct.kind == AccountKind::Imap
                        && store
                            .get_account_sync_policy(&acct.id)
                            .map(|p| p.auto_sync_enabled)
                            .unwrap_or(true)
                    {
                        spawn_idle_for_account(
                            app.handle().clone(),
                            data_dir.clone(),
                            &st.idle_handles,
                            acct,
                        );
                    }
                }
            }

            // Wire approval broker listener to emit Tauri events and passive tray notification
            // (never steals focus when minimized to tray).
            let approval_app = app.handle().clone();
            mcp_approval_broker.set_listener(std::sync::Arc::new(move |evt| {
                use rustyfox_mcp_core::ApprovalBrokerEvent;
                use tauri_plugin_notification::NotificationExt;
                match evt {
                    ApprovalBrokerEvent::Requested(payload) => {
                        let _ = approval_app.emit("mcp-approval-requested", payload.as_ref());
                        let st = approval_app.state::<AppState>();
                        let notify_allowed = st
                            .desktop_notifications
                            .load(std::sync::atomic::Ordering::Relaxed);
                        let win_hidden_or_min = approval_app
                            .get_webview_window("main")
                            .map(|w| {
                                !w.is_visible().unwrap_or(true)
                                    || w.is_minimized().unwrap_or(false)
                            })
                            .unwrap_or(true);
                        if notify_allowed && win_hidden_or_min {
                            let is_zh = st.is_zh();
                            let title = if is_zh {
                                "MCP 操作等待审批"
                            } else {
                                "MCP Action Awaiting Approval"
                            };
                            let body = if is_zh {
                                format!(
                                    "工具 {} 请求确认：{}（点击 RustyFox 查看详情）",
                                    payload.tool_name, payload.subject
                                )
                            } else {
                                format!(
                                    "Tool {} needs confirmation: {} (open RustyFox to review)",
                                    payload.tool_name, payload.subject
                                )
                            };
                            let _ = approval_app
                                .notification()
                                .builder()
                                .title(title)
                                .body(&body)
                                .show();
                        }
                    }
                    ApprovalBrokerEvent::Resolved { request_id } => {
                        let _ = approval_app.emit("mcp-approval-resolved", &request_id);
                    }
                }
            }));

            // Spawn embedded localhost Streamable HTTP MCP server sharing the desktop SQLite pool & event bus
            let app_handle = app.handle().clone();
            let ctx = McpContext::new(data_dir, policy_path, "http")
                .with_pool(db_pool)
                .with_event_bus(mcp_event_bus)
                .with_sync_locks(sync_locks)
                .with_sync_cancels(sync_cancels)
                .with_global_storage_lock(global_storage_lock)
                .with_approval_broker(mcp_approval_broker);
            tauri::async_runtime::spawn(async move {
                match spawn_embedded_http_server(ctx, &initial_bind, bearer_token).await {
                    Ok(handle) => {
                        let st = app_handle.state::<AppState>();
                        if let Ok(mut ep) = st.mcp_endpoint.lock() {
                            *ep = handle.bind_addr.to_string();
                        }
                        if let Ok(mut running) = st.mcp_running.lock() {
                            *running = true;
                        }
                        std::mem::forget(handle);
                    }
                    Err(e) => {
                        let st = app_handle.state::<AppState>();
                        if let Ok(mut ep) = st.mcp_endpoint.lock() {
                            *ep = format!("bind failed: {e}");
                        }
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(specta_ipc.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running RustyFox");
}
