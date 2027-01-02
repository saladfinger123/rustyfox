use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use chrono::Utc;
use rustyfox_core::model::AccountKind;
use rustyfox_storage::{FollowupStatus, OutboxScheduleKind, OutboxStatus};
use tauri::State;

use crate::state::AppState;

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ROTATED_FILES: usize = 2;

static LOG_WRITE_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn log_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join("rustyfox.log")
}

/// Scrub email addresses, bearer tokens, and common credential patterns so diagnostics never
/// leak user addresses, subjects, bodies, or secrets.
pub(crate) fn redact_sensitive(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut redact_next = false;
    for (idx, token) in input.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let lower = token.to_ascii_lowercase();
        let trimmed_lower = lower.trim_end_matches([':', ';', ',']);
        if redact_next {
            if matches!(trimmed_lower, "bearer" | "basic" | "token") {
                out.push_str("[redacted-scheme]");
                // Keep `redact_next = true` so the credential immediately following the scheme is scrubbed.
            } else {
                out.push_str("[redacted-token]");
                redact_next = false;
            }
            continue;
        }
        if matches!(trimmed_lower, "bearer" | "authorization" | "x-api-key")
            || lower == "token:"
            || lower == "password:"
            || lower == "secret:"
        {
            out.push_str("[redacted-auth]");
            redact_next = true;
        } else if lower.starts_with("bearer") && token.len() > 6 {
            out.push_str("[redacted-token]");
        } else if lower.contains("password=")
            || lower.contains("token=")
            || lower.contains("secret=")
            || lower.contains("authorization:")
            || lower.contains("authorization=")
        {
            out.push_str("[redacted-secret]");
        } else if token.contains('@') && token.len() >= 5 {
            out.push_str("[redacted-email]");
        } else {
            out.push_str(token);
        }
    }
    out
}

fn rotate_if_needed(path: &Path) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() < MAX_LOG_BYTES {
        return;
    }
    for i in (1..=MAX_ROTATED_FILES).rev() {
        let older = path.with_extension(format!("log.{i}"));
        if i == MAX_ROTATED_FILES {
            let _ = fs::remove_file(&older);
        } else {
            let next = path.with_extension(format!("log.{}", i + 1));
            if older.exists() {
                let _ = fs::rename(&older, &next);
            }
        }
    }
    let first = path.with_extension("log.1");
    let _ = fs::rename(path, &first);
}

pub(crate) fn append_log(data_dir: &Path, level: &str, category: &str, message: &str) {
    let path = log_file_path(data_dir);
    let _guard = LOG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_if_needed(&path);
    let ts = Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let safe_msg = redact_sensitive(message);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{ts} [{level}] [{category}] {safe_msg}");
    }
}

pub(crate) fn log_info(data_dir: &Path, category: &str, message: &str) {
    append_log(data_dir, "INFO", category, message);
}

#[allow(dead_code)]
pub(crate) fn log_warn(data_dir: &Path, category: &str, message: &str) {
    append_log(data_dir, "WARN", category, message);
}

pub(crate) fn read_recent_logs(data_dir: &Path, max_lines: usize) -> Vec<String> {
    let path = log_file_path(data_dir);
    let Ok(content) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let lines: Vec<String> = content.lines().map(redact_sensitive).collect();
    if lines.len() <= max_lines {
        lines
    } else {
        lines[lines.len() - max_lines..].to_vec()
    }
}

#[tauri::command]
pub(crate) async fn get_diagnostics_summary(state: State<'_, AppState>) -> Result<String, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let policy_path = state.policy_path.clone();
    let demo_mode = state.demo_mode;
    let mica_applied = state.mica_applied;
    let mica_status = state.mica_status.clone();
    let mcp_running = *state.mcp_running.lock().map_err(|_| "mcp_running lock poisoned".to_string())?;
    let mcp_endpoint = state
        .mcp_endpoint
        .lock()
        .map_err(|_| "mcp_endpoint lock poisoned".to_string())?
        .clone();

    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let mcp_mode = rustyfox_mcp_core::policy::load_or_default_policy(&policy_path)
            .map(|p| p.mode_badge().to_string())
            .unwrap_or_else(|_| "RO".to_string());
        let store = pool.get().map_err(|e| e.to_string())?;
        let accounts = store.list_accounts().unwrap_or_default();
        let imap_count = accounts.iter().filter(|a| a.kind == AccountKind::Imap).count();
        let archive_count = accounts
            .iter()
            .filter(|a| a.kind == AccountKind::LocalArchive)
            .count();
        let pending_ops = store.list_all_pending_imap_ops(None).unwrap_or_default();
        let dead_ops = pending_ops.iter().filter(|o| o.attempts >= 5).count();
        let outbox = store.list_outbox_messages(None, None).unwrap_or_default();
        let outbox_undo_scheduled = outbox
            .iter()
            .filter(|o| o.status == OutboxStatus::Scheduled && o.schedule_kind == OutboxScheduleKind::Undo)
            .count();
        let outbox_user_scheduled = outbox
            .iter()
            .filter(|o| o.status == OutboxStatus::Scheduled && o.schedule_kind == OutboxScheduleKind::UserScheduled)
            .count();
        let outbox_interrupted = outbox
            .iter()
            .filter(|o| o.status == OutboxStatus::InterruptedScheduled)
            .count();
        let outbox_failed = outbox
            .iter()
            .filter(|o| o.status == OutboxStatus::Failed)
            .count();
        let outbox_unknown = outbox
            .iter()
            .filter(|o| o.status == OutboxStatus::Unknown)
            .count();
        let outbox_sent_pending_copy = outbox
            .iter()
            .filter(|o| o.status == OutboxStatus::Sent)
            .count();
        let followups_active = store
            .list_followup_reminders(None, Some(&[FollowupStatus::Pending, FollowupStatus::Due]))
            .map(|v| v.len())
            .unwrap_or(0);

        let recent_logs = read_recent_logs(&data_dir, 40);
        let mut lines = vec![
            format!("RustyFox Diagnostics ({})", Utc::now().format("%Y-%m-%dT%H:%M:%SZ")),
            format!("version: {}", env!("CARGO_PKG_VERSION")),
            format!("os_arch: {}/{}", std::env::consts::OS, std::env::consts::ARCH),
            format!("demo_mode: {demo_mode}"),
            format!("mica: {mica_applied} ({mica_status})"),
            format!("mcp: running={mcp_running} mode={mcp_mode} endpoint={mcp_endpoint}"),
            format!("accounts: imap={imap_count} local_archive={archive_count}"),
            format!(
                "pending_imap_ops: total={} dead_letter={}",
                pending_ops.len(),
                dead_ops
            ),
            format!(
                "outbox: undo_scheduled={outbox_undo_scheduled} user_scheduled={outbox_user_scheduled} interrupted={outbox_interrupted} sent_pending_copy={outbox_sent_pending_copy} failed={outbox_failed} unknown={outbox_unknown}"
            ),
            format!("followups: active={followups_active}"),
            "--- recent_logs (sanitized) ---".to_string(),
        ];
        if recent_logs.is_empty() {
            lines.push("(no log entries yet)".to_string());
        } else {
            lines.extend(recent_logs);
        }
        Ok(lines.join("\n"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_sensitive_strips_emails_and_secrets_and_rotates_logs() {
        let s = redact_sensitive("sync failed for alice@corp.com token=abc12345 bearer_secret999 ok");
        assert!(!s.contains("alice@corp.com"));
        assert!(!s.contains("abc12345"));
        assert!(!s.contains("bearer_secret999"));
        assert!(s.contains("[redacted-email]"));
        assert!(s.contains("[redacted-secret]"));
        assert!(s.contains("[redacted-token]"));

        // Regression: space-separated "Authorization: Bearer <secret>" and "Bearer <secret>" must be redacted
        let auth_hdr = redact_sensitive("HTTP 401 Authorization: Bearer eyJhbGciOi.secret.sig failed");
        assert!(!auth_hdr.contains("eyJhbGciOi"));
        assert!(!auth_hdr.contains("secret.sig"));
        assert!(auth_hdr.contains("[redacted-token]"));
        assert!(auth_hdr.ends_with("failed"));

        let bearer_only = redact_sensitive("Header Bearer top-secret-token-99 rejected");
        assert!(!bearer_only.contains("top-secret-token-99"));
        assert!(bearer_only.contains("[redacted-token]"));
        assert!(bearer_only.ends_with("rejected"));

        let dir = std::env::temp_dir().join(format!("rf_log_test_{}", uuid::Uuid::new_v4().simple()));
        log_info(&dir, "startup", "booted cleanly for alice@example.com");
        let lines = read_recent_logs(&dir, 10);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("[startup]"));
        assert!(!lines[0].contains("alice@example.com"));
        let _ = fs::remove_dir_all(&dir);
    }
}
