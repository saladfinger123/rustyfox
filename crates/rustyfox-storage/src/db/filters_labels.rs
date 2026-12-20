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

    /// Evaluate and optionally apply all enabled filter rules to a single stored message.
    pub fn apply_filters_to_message(
        &self,
        message_id: &str,
        dry_run: bool,
    ) -> Result<FilterEvalPlan, StorageError> {
        let rules = self.list_filters()?;
        self.apply_given_filters_to_message(&rules, message_id, dry_run)
    }

    fn apply_given_filters_to_message(
        &self,
        rules: &[FilterRule],
        message_id: &str,
        dry_run: bool,
    ) -> Result<FilterEvalPlan, StorageError> {
        let Some(detail) = self.get_message_detail(message_id)? else {
            return Ok(FilterEvalPlan::default());
        };
        let plan = evaluate_filters(rules, &detail);
        if dry_run || !plan.has_matches() {
            return Ok(plan);
        }

        if plan.mark_read || plan.mark_unread || plan.star {
            let read_opt = if plan.mark_read {
                Some(true)
            } else if plan.mark_unread {
                Some(false)
            } else {
                None
            };
            let _ = self.set_message_flags(message_id, read_opt, plan.star.then_some(true))?;
        }
        for label_name in &plan.add_labels {
            self.add_label_to_message(message_id, label_name)?;
        }
        if let Some(ref target_fld) = plan.move_to_folder_id {
            let _ = self.move_message_to_folder(message_id, target_fld)?;
        } else if plan.archive {
            let mut fld =
                self.get_or_create_folder(&detail.header.account_id, "Archive", FolderRole::Archive)?;
            if fld.display_name == "Archive" {
                fld.display_name = "归档".to_string();
                let _ = self.upsert_folder(&fld);
            }
            let _ = self.move_message_to_folder(message_id, &fld.id)?;
        } else if plan.move_to_trash {
            let mut fld =
                self.get_or_create_folder(&detail.header.account_id, "Trash", FolderRole::Trash)?;
            if fld.display_name == "Trash" {
                fld.display_name = "已删除".to_string();
                let _ = self.upsert_folder(&fld);
            }
            let _ = self.move_message_to_folder(message_id, &fld.id)?;
        } else if plan.move_to_junk {
            let mut fld =
                self.get_or_create_folder(&detail.header.account_id, "Junk", FolderRole::Junk)?;
            if fld.display_name == "Junk" {
                fld.display_name = "垃圾邮件".to_string();
                let _ = self.upsert_folder(&fld);
            }
            let _ = self.move_message_to_folder(message_id, &fld.id)?;
        }
        Ok(plan)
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
        let msgs = self.list_folder_messages(folder_id, 5_000, 0)?;
        let mut report = FilterRunReport {
            scanned: msgs.len(),
            matched: 0,
            dry_run,
            previews: Vec::new(),
        };
        for m in msgs {
            let plan = self.apply_given_filters_to_message(&rules, &m.id, dry_run)?;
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
                        message_id: m.id,
                        subject: m.subject,
                        from_addr: m.from_addr,
                        matched_rules: plan.matched_rule_names,
                        actions_summary: actions,
                    });
                }
            }
        }
        Ok(report)
    }
}
