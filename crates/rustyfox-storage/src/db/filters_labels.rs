use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::{
    filters::{
        FilterAction, FilterCondition, FilterEvalPlan, FilterMatchMode, FilterRule,
        evaluate_filters,
    },
    model::{FolderRole, Label, LabelWithCounts},
};

use super::{StorageError, StorageStore};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FilterMatchPreview {
    pub message_id: String,
    pub subject: String,
    pub from_addr: String,
    pub matched_rules: Vec<String>,
    pub actions_summary: Vec<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FilterRunReport {
    pub scanned: usize,
    pub matched: usize,
    pub dry_run: bool,
    pub previews: Vec<FilterMatchPreview>,
}

impl StorageStore {
    pub fn add_label_to_message(&self, message_id: &str, label_name: &str) -> Result<(), StorageError> {
        let clean = label_name.trim();
        if clean.is_empty() {
            return Ok(());
        }
        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM labels WHERE LOWER(name) = LOWER(?1)",
                params![clean],
                |r| r.get(0),
            )
            .optional()?;
        let label_id = match existing_id {
            Some(id) => id,
            None => {
                let id = format!("lbl_{}", uuid::Uuid::new_v4().simple());
                self.conn.execute(
                    "INSERT INTO labels (id, name) VALUES (?1, ?2)",
                    params![id, clean],
                )?;
                id
            }
        };
        self.conn.execute(
            "INSERT OR IGNORE INTO message_labels (message_id, label_id) VALUES (?1, ?2)",
            params![message_id, label_id],
        )?;
        Ok(())
    }

    pub fn remove_label_from_message(
        &self,
        message_id: &str,
        label_name: &str,
    ) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "DELETE FROM message_labels
             WHERE message_id = ?1
               AND label_id IN (SELECT id FROM labels WHERE LOWER(name) = LOWER(?2))",
            params![message_id, label_name.trim()],
        )?;
        Ok(n > 0)
    }

    pub fn list_labels_with_counts(&self) -> Result<Vec<LabelWithCounts>, StorageError> {
        self.list_labels_with_counts_for_accounts(&[])
    }

    pub fn list_labels_with_counts_for_accounts(
        &self,
        allowed_accounts: &[String],
    ) -> Result<Vec<LabelWithCounts>, StorageError> {
        if allowed_accounts.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT l.id, l.name, l.color,
                        COUNT(ml.message_id) AS total_count,
                        COALESCE(SUM(CASE WHEN m.is_read = 0 THEN 1 ELSE 0 END), 0) AS unread_count
                 FROM labels l
                 LEFT JOIN message_labels ml ON ml.label_id = l.id
                 LEFT JOIN messages m ON m.id = ml.message_id
                 GROUP BY l.id, l.name, l.color
                 ORDER BY LOWER(l.name) ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(LabelWithCounts {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                    total_count: r.get::<_, i64>(3)?.max(0) as u32,
                    unread_count: r.get::<_, i64>(4)?.max(0) as u32,
                })
            })?;
            return rows.collect::<Result<Vec<_>, _>>().map_err(Into::into);
        }

        let placeholders = (1..=allowed_accounts.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT l.id, l.name, l.color,
                    COUNT(m.id) AS total_count,
                    COALESCE(SUM(CASE WHEN m.is_read = 0 THEN 1 ELSE 0 END), 0) AS unread_count
             FROM labels l
             INNER JOIN message_labels ml ON ml.label_id = l.id
             INNER JOIN messages m ON m.id = ml.message_id
             WHERE LOWER(m.account_id) IN ({placeholders})
             GROUP BY l.id, l.name, l.color
             HAVING COUNT(m.id) > 0
             ORDER BY LOWER(l.name) ASC"
        );
        let params_vec: Vec<rusqlite::types::Value> = allowed_accounts
            .iter()
            .map(|a| rusqlite::types::Value::Text(a.trim().to_lowercase()))
            .collect();
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params_vec.iter()), |r| {
            Ok(LabelWithCounts {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                total_count: r.get::<_, i64>(3)?.max(0) as u32,
                unread_count: r.get::<_, i64>(4)?.max(0) as u32,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_label(
        &self,
        id: Option<&str>,
        name: &str,
        color: &str,
    ) -> Result<Label, StorageError> {
        let clean_name = name.trim();
        let clean_color = if color.trim().is_empty() {
            "#3b82f6"
        } else {
            color.trim()
        };
        if let Some(existing_id) = id.filter(|s| !s.trim().is_empty()) {
            self.conn.execute(
                "INSERT INTO labels (id, name, color) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color",
                params![existing_id, clean_name, clean_color],
            )?;
            return Ok(Label {
                id: existing_id.to_string(),
                name: clean_name.to_string(),
                color: clean_color.to_string(),
            });
        }
        if let Some(found_id) = self
            .conn
            .query_row(
                "SELECT id FROM labels WHERE LOWER(name) = LOWER(?1)",
                params![clean_name],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            self.conn.execute(
                "UPDATE labels SET name = ?1, color = ?2 WHERE id = ?3",
                params![clean_name, clean_color, found_id],
            )?;
            return Ok(Label {
                id: found_id,
                name: clean_name.to_string(),
                color: clean_color.to_string(),
            });
        }
        let new_id = format!("lbl_{}", uuid::Uuid::new_v4().simple());
        self.conn.execute(
            "INSERT INTO labels (id, name, color) VALUES (?1, ?2, ?3)",
            params![new_id, clean_name, clean_color],
        )?;
        Ok(Label {
            id: new_id,
            name: clean_name.to_string(),
            color: clean_color.to_string(),
        })
    }

    pub fn delete_label(&self, label_id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM labels WHERE id = ?1", params![label_id])?;
        Ok(n > 0)
    }

    pub fn get_labels_for_messages(
        &self,
        message_ids: &[String],
    ) -> Result<HashMap<String, Vec<Label>>, StorageError> {
        let mut map: HashMap<String, Vec<Label>> = HashMap::new();
        if message_ids.is_empty() {
            return Ok(map);
        }
        let mut stmt = self.conn.prepare(
            "SELECT l.id, l.name, l.color
             FROM labels l
             INNER JOIN message_labels ml ON ml.label_id = l.id
             WHERE ml.message_id = ?1
             ORDER BY LOWER(l.name) ASC",
        )?;
        for mid in message_ids {
            let rows = stmt
                .query_map(params![mid], |r| {
                    Ok(Label {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        color: r.get(2)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if !rows.is_empty() {
                map.insert(mid.clone(), rows);
            }
        }
        Ok(map)
    }

    pub fn set_messages_label(
        &self,
        message_ids: &[String],
        label_name: &str,
        attach: bool,
    ) -> Result<usize, StorageError> {
        let mut count = 0usize;
        for mid in message_ids {
            if attach {
                self.add_label_to_message(mid, label_name)?;
                count += 1;
            } else if self.remove_label_from_message(mid, label_name)? {
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn list_filters(&self) -> Result<Vec<FilterRule>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, enabled, priority, match_mode, account_id,
                    conditions_json, actions_json, stop_processing, created_at, updated_at
             FROM filters
             ORDER BY priority ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let match_raw: String = r.get(4)?;
            let cond_raw: String = r.get(6)?;
            let act_raw: String = r.get(7)?;
            let conditions: Vec<FilterCondition> = serde_json::from_str(&cond_raw).unwrap_or_default();
            let actions: Vec<FilterAction> = serde_json::from_str(&act_raw).unwrap_or_default();
            Ok(FilterRule {
                id: r.get(0)?,
                name: r.get(1)?,
                enabled: r.get::<_, i32>(2)? != 0,
                priority: r.get(3)?,
                match_mode: if match_raw == "any" {
                    FilterMatchMode::Any
                } else {
                    FilterMatchMode::All
                },
                account_id: r.get(5)?,
                conditions,
                actions,
                stop_processing: r.get::<_, i32>(8)? != 0,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_filter(&self, rule: &FilterRule) -> Result<(), StorageError> {
        if let Some(ref acct_id) = rule.account_id {
            for action in &rule.actions {
                if let FilterAction::MoveToFolder { folder_id } = action
                    && let Some(folder) = self.get_folder(folder_id)?
                    && &folder.account_id != acct_id
                {
                    return Err(StorageError::InvalidInput(format!(
                        "filter MoveToFolder target '{folder_id}' belongs to another account"
                    )));
                }
            }
        }
        let cond_json = serde_json::to_string(&rule.conditions)?;
        let act_json = serde_json::to_string(&rule.actions)?;
        let mode = match rule.match_mode {
            FilterMatchMode::All => "all",
            FilterMatchMode::Any => "any",
        };
        self.conn.execute(
            "INSERT INTO filters (
                id, name, enabled, priority, match_mode, account_id,
                conditions_json, actions_json, stop_processing, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                enabled = excluded.enabled,
                priority = excluded.priority,
                match_mode = excluded.match_mode,
                account_id = excluded.account_id,
                conditions_json = excluded.conditions_json,
                actions_json = excluded.actions_json,
                stop_processing = excluded.stop_processing,
                updated_at = excluded.updated_at",
            params![
                rule.id,
                rule.name.trim(),
                i32::from(rule.enabled),
                rule.priority,
                mode,
                rule.account_id,
                cond_json,
                act_json,
                i32::from(rule.stop_processing),
                rule.created_at,
                rule.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_filter(&self, filter_id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM filters WHERE id = ?1", params![filter_id])?;
        Ok(n > 0)
    }

    pub fn reorder_filters(&self, ordered_ids: &[String]) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        for (idx, fid) in ordered_ids.iter().enumerate() {
            self.conn.execute(
                "UPDATE filters SET priority = ?1, updated_at = ?2 WHERE id = ?3",
                params![((idx + 1) * 10) as i32, now, fid],
            )?;
        }
        Ok(())
    }

    fn resolve_or_create_role_folder(
        &self,
        account_id: &str,
        role: FolderRole,
        fallback_imap_name: &str,
        fallback_display: &str,
    ) -> Result<rustyfox_core::model::Folder, StorageError> {
        if let Some(existing) = self.find_folder_by_role(account_id, role)? {
            return Ok(existing);
        }
        let mut fld = self.get_or_create_folder(account_id, fallback_imap_name, role)?;
        if fld.display_name == fallback_imap_name {
            fld.display_name = fallback_display.to_string();
            let _ = self.upsert_folder(&fld);
        }
        Ok(fld)
    }

    /// Evaluate and optionally apply all enabled filter rules to a single stored message.
    pub fn apply_filters_to_message(
        &self,
        message_id: &str,
        dry_run: bool,
    ) -> Result<FilterEvalPlan, StorageError> {
        self.apply_filters_to_message_with_target(message_id, dry_run)
            .map(|(plan, _)| plan)
    }

    /// Evaluate and apply enabled filter rules, returning both the plan and the resolved target
    /// folder (if a move/archive/trash/junk action fired) so IMAP sync can write back cleanly.
    pub fn apply_filters_to_message_with_target(
        &self,
        message_id: &str,
        dry_run: bool,
    ) -> Result<(FilterEvalPlan, Option<rustyfox_core::model::Folder>), StorageError> {
        let (plan, target, pending_move) =
            self.apply_filters_to_message_deferred(message_id, dry_run)?;
        if let Some(mv) = pending_move {
            self.apply_pending_eml_moves(&[mv]);
        }
        Ok((plan, target))
    }

    /// Evaluate and apply enabled filter rules inside the current transaction without moving
    /// `.eml` files on disk yet; caller must invoke `apply_pending_eml_moves` after `COMMIT`.
    pub fn apply_filters_to_message_deferred(
        &self,
        message_id: &str,
        dry_run: bool,
    ) -> Result<
        (
            FilterEvalPlan,
            Option<rustyfox_core::model::Folder>,
            Option<super::PendingEmlMove>,
        ),
        StorageError,
    > {
        let rules = self.list_filters()?;
        self.apply_given_filters_to_message(&rules, message_id, dry_run, true)
    }

    fn apply_given_filters_to_message(
        &self,
        rules: &[FilterRule],
        message_id: &str,
        dry_run: bool,
        refresh_unread: bool,
    ) -> Result<
        (
            FilterEvalPlan,
            Option<rustyfox_core::model::Folder>,
            Option<super::PendingEmlMove>,
        ),
        StorageError,
    > {
        let Some(detail) = self.get_message_detail(message_id)? else {
            return Ok((FilterEvalPlan::default(), None, None));
        };
        let plan = evaluate_filters(rules, &detail);
        if dry_run || !plan.has_matches() {
            return Ok((plan, None, None));
        }

        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let res = (|| -> Result<
            (
                FilterEvalPlan,
                Option<rustyfox_core::model::Folder>,
                Option<super::PendingEmlMove>,
            ),
            StorageError,
        > {
            if plan.mark_read || plan.mark_unread || plan.star {
                let read_opt = if plan.mark_read {
                    Some(true)
                } else if plan.mark_unread {
                    Some(false)
                } else {
                    None
                };
                if refresh_unread {
                    let _ = self.set_message_flags(message_id, read_opt, plan.star.then_some(true))?;
                } else {
                    let _ = self.set_message_flags_quiet(message_id, read_opt, plan.star.then_some(true))?;
                }
            }
            for label_name in &plan.add_labels {
                self.add_label_to_message(message_id, label_name)?;
            }

            let target_folder = if let Some(ref target_fld) = plan.move_to_folder_id {
                self.get_folder(target_fld)?
                    .filter(|f| f.account_id == detail.header.account_id)
            } else if plan.archive {
                Some(self.resolve_or_create_role_folder(
                    &detail.header.account_id,
                    FolderRole::Archive,
                    "Archive",
                    "归档",
                )?)
            } else if plan.move_to_trash {
                Some(self.resolve_or_create_role_folder(
                    &detail.header.account_id,
                    FolderRole::Trash,
                    "Trash",
                    "已删除",
                )?)
            } else if plan.move_to_junk {
                Some(self.resolve_or_create_role_folder(
                    &detail.header.account_id,
                    FolderRole::Junk,
                    "Junk",
                    "垃圾邮件",
                )?)
            } else {
                None
            };

            let pending_move = if let Some(ref fld) = target_folder {
                let (_, mv) = self.move_message_db_only(message_id, &fld.id, refresh_unread)?;
                mv
            } else {
                None
            };
            Ok((plan, target_folder, pending_move))
        })();
        if own_tx {
            match res {
                Ok(v) => {
                    self.commit_tx()?;
                    Ok(v)
                }
                Err(e) => {
                    let _ = self.rollback_tx();
                    Err(e)
                }
            }
        } else {
            res
        }
    }

    /// Run all enabled (or specified) filters across a folder, supporting dry-run hit preview.
    pub fn run_filters_on_folder(
        &self,
        folder_id: &str,
        filter_ids: Option<&[String]>,
        dry_run: bool,
    ) -> Result<FilterRunReport, StorageError> {
        let mut rules = self.list_filters()?;
        if let Some(ids) = filter_ids
            && !ids.is_empty()
        {
            rules.retain(|r| ids.iter().any(|id| id == &r.id));
        }
        let src_folder = self.get_folder(folder_id)?;
        let src_account = match src_folder.as_ref() {
            Some(f) => self.get_account(&f.account_id)?,
            None => None,
        };
        let is_imap_acct = src_account
            .as_ref()
            .is_some_and(|a| a.kind == rustyfox_core::model::AccountKind::Imap);

        // Snapshot all message IDs and IMAP UIDs in the folder first so moves during iteration don't truncate or shift pagination.
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, subject, from_addr, imap_uid FROM messages WHERE folder_id = ?1 ORDER BY date_ts DESC",
        )?;
        let rows: Vec<(String, String, String, Option<u32>)> = stmt
            .query_map(params![folder_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut report = FilterRunReport {
            scanned: rows.len(),
            matched: 0,
            dry_run,
            previews: Vec::new(),
        };
        let mut deferred_moves: Vec<super::PendingEmlMove> = Vec::new();
        for (msg_id, subject, from_addr, orig_uid) in rows {
            if dry_run {
                let (plan, _target_fld, _) =
                    self.apply_given_filters_to_message(&rules, &msg_id, true, false)?;
                if plan.has_matches() {
                    report.matched += 1;
                    if report.previews.len() < 50 {
                        let mut actions = Vec::new();
                        if plan.mark_read {
                            actions.push("标为已读".to_string());
                        }
                        if plan.mark_unread {
                            actions.push("标为未读".to_string());
                        }
                        if plan.star {
                            actions.push("加星标".to_string());
                        }
                        for lbl in &plan.add_labels {
                            actions.push(format!("贴标签:{lbl}"));
                        }
                        if let Some(ref fid) = plan.move_to_folder_id {
                            actions.push(format!("移动:{fid}"));
                        } else if plan.archive {
                            actions.push("归档".to_string());
                        } else if plan.move_to_trash {
                            actions.push("移至已删除".to_string());
                        } else if plan.move_to_junk {
                            actions.push("移至垃圾邮件".to_string());
                        }
                        report.previews.push(FilterMatchPreview {
                            message_id: msg_id,
                            subject,
                            from_addr,
                            matched_rules: plan.matched_rule_names,
                            actions_summary: actions,
                        });
                    }
                }
                continue;
            }

            let own_tx = self.is_autocommit();
            if own_tx {
                self.begin_tx()?;
            }
            let per_msg = (|| -> Result<(FilterEvalPlan, Option<super::PendingEmlMove>), StorageError> {
                let (plan, target_fld, pending_move) =
                    self.apply_given_filters_to_message(&rules, &msg_id, false, false)?;
                if plan.has_matches()
                    && is_imap_acct
                    && let Some(ref src) = src_folder
                {
                    let origin = if let Some(uid) = orig_uid {
                        Some((None, src.imap_name.clone(), uid))
                    } else {
                        self.get_pending_move_origin(&msg_id)?
                            .map(|(op_id, origin_src, origin_uid)| (Some(op_id), origin_src, origin_uid))
                    };
                    if let Some((origin_op_id, origin_src, uid)) = origin {
                        let read_opt = if plan.mark_read {
                            Some(true)
                        } else if plan.mark_unread {
                            Some(false)
                        } else {
                            None
                        };
                        let star_opt = plan.star.then_some(true);
                        if read_opt.is_some() || star_opt.is_some() {
                            let payload = serde_json::json!({
                                "is_read": read_opt,
                                "is_starred": star_opt,
                            })
                            .to_string();
                            self.enqueue_imap_op_for_message(
                                &src.account_id,
                                "set_flags",
                                &origin_src,
                                None,
                                uid,
                                &payload,
                                "",
                                Some(&msg_id),
                            )?;
                        }
                        if let Some(ref dst) = target_fld {
                            if dst.imap_name != origin_src {
                                self.enqueue_imap_op_for_message(
                                    &src.account_id,
                                    "move",
                                    &origin_src,
                                    Some(&dst.imap_name),
                                    uid,
                                    "{}",
                                    "",
                                    Some(&msg_id),
                                )?;
                            } else if let Some(op_id) = origin_op_id {
                                self.cancel_pending_move_and_restore_uid(op_id, &msg_id, &dst.id, uid)?;
                            }
                        }
                    }
                }
                Ok((plan, pending_move))
            })();
            let (plan, pending_move) = match per_msg {
                Ok(v) => {
                    if own_tx {
                        self.commit_tx()?;
                    }
                    v
                }
                Err(e) => {
                    if own_tx {
                        let _ = self.rollback_tx();
                    }
                    return Err(e);
                }
            };
            if let Some(mv) = pending_move {
                deferred_moves.push(mv);
            }
            if plan.has_matches() {
                report.matched += 1;
                if report.previews.len() < 50 {
                    let mut actions = Vec::new();
                    if plan.mark_read {
                        actions.push("标为已读".to_string());
                    }
                    if plan.mark_unread {
                        actions.push("标为未读".to_string());
                    }
                    if plan.star {
                        actions.push("加星标".to_string());
                    }
                    for lbl in &plan.add_labels {
                        actions.push(format!("贴标签:{lbl}"));
                    }
                    if let Some(ref fid) = plan.move_to_folder_id {
                        actions.push(format!("移动:{fid}"));
                    } else if plan.archive {
                        actions.push("归档".to_string());
                    } else if plan.move_to_trash {
                        actions.push("移至已删除".to_string());
                    } else if plan.move_to_junk {
                        actions.push("移至垃圾邮件".to_string());
                    }
                    report.previews.push(FilterMatchPreview {
                        message_id: msg_id,
                        subject,
                        from_addr,
                        matched_rules: plan.matched_rule_names,
                        actions_summary: actions,
                    });
                }
            }
        }
        if !deferred_moves.is_empty() {
            self.apply_pending_eml_moves(&deferred_moves);
        }
        if !dry_run && report.matched > 0 {
            self.refresh_folder_unread_counts()?;
        }
        Ok(report)
    }
}
