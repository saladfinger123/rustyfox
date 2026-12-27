use serde::{Deserialize, Serialize};

use crate::model::MessageDetail;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterMatchMode {
    All,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterField {
    From,
    To,
    Subject,
    Body,
    HasAttachment,
    Account,
    SizeKb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Contains,
    NotContains,
    Equals,
    StartsWith,
    EndsWith,
    IsTrue,
    IsFalse,
    GreaterThan,
    LessThan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct FilterCondition {
    pub field: FilterField,
    pub op: FilterOp,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FilterAction {
    MarkRead,
    MarkUnread,
    Star,
    AddLabel { label_name: String },
    MoveToFolder { folder_id: String },
    Archive,
    MoveToTrash,
    MoveToJunk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct FilterRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub priority: i32,
    pub match_mode: FilterMatchMode,
    pub account_id: Option<String>,
    pub conditions: Vec<FilterCondition>,
    pub actions: Vec<FilterAction>,
    pub stop_processing: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FilterEvalPlan {
    pub matched_rule_ids: Vec<String>,
    pub matched_rule_names: Vec<String>,
    pub mark_read: bool,
    pub mark_unread: bool,
    pub star: bool,
    pub add_labels: Vec<String>,
    pub move_to_folder_id: Option<String>,
    pub archive: bool,
    pub move_to_trash: bool,
    pub move_to_junk: bool,
}

impl FilterEvalPlan {
    pub fn has_matches(&self) -> bool {
        !self.matched_rule_ids.is_empty()
    }
}

fn eval_text_op(haystack_raw: &str, op: FilterOp, needle_raw: &str) -> bool {
    let haystack = haystack_raw.to_lowercase();
    let needle = needle_raw.trim().to_lowercase();
    match op {
        FilterOp::Contains => !needle.is_empty() && haystack.contains(&needle),
        FilterOp::NotContains => needle.is_empty() || !haystack.contains(&needle),
        FilterOp::Equals => haystack.trim() == needle,
        FilterOp::StartsWith => !needle.is_empty() && haystack.starts_with(&needle),
        FilterOp::EndsWith => !needle.is_empty() && haystack.ends_with(&needle),
        FilterOp::IsTrue => !haystack.trim().is_empty(),
        FilterOp::IsFalse => haystack.trim().is_empty(),
        FilterOp::GreaterThan | FilterOp::LessThan => false,
    }
}

fn eval_size_kb(size_bytes: u64, op: FilterOp, raw_val: &str) -> bool {
    let Ok(threshold_kb) = raw_val.trim().parse::<f64>() else {
        return false;
    };
    if !threshold_kb.is_finite() || threshold_kb < 0.0 {
        return false;
    }
    let threshold_bytes = (threshold_kb * 1024.0).round() as u64;
    match op {
        FilterOp::GreaterThan => size_bytes > threshold_bytes,
        FilterOp::LessThan => size_bytes < threshold_bytes,
        FilterOp::Equals => size_bytes / 1024 == threshold_kb.round() as u64,
        _ => false,
    }
}

fn eval_condition(cond: &FilterCondition, detail: &MessageDetail) -> bool {
    let h = &detail.header;
    match cond.field {
        FilterField::From => {
            let combined = match &h.from_name {
                Some(name) if !name.is_empty() => format!("{name} {}", h.from_addr),
                _ => h.from_addr.clone(),
            };
            eval_text_op(&combined, cond.op, &cond.value)
        }
        FilterField::To => {
            let combined = if h.cc_addrs.is_empty() {
                h.to_addrs.clone()
            } else {
                format!("{} {}", h.to_addrs, h.cc_addrs)
            };
            eval_text_op(&combined, cond.op, &cond.value)
        }
        FilterField::Subject => eval_text_op(&h.subject, cond.op, &cond.value),
        FilterField::Body => eval_text_op(&detail.text_body, cond.op, &cond.value),
        FilterField::HasAttachment => match cond.op {
            FilterOp::IsFalse => !h.has_attachment,
            FilterOp::IsTrue => h.has_attachment,
            _ => {
                let want = cond.value.trim().eq_ignore_ascii_case("true") || cond.value.trim() == "1";
                h.has_attachment == want
            }
        },
        FilterField::Account => eval_text_op(&h.account_id, cond.op, &cond.value),
        FilterField::SizeKb => eval_size_kb(h.size_bytes, cond.op, &cond.value),
    }
}

/// Evaluate ordered filter rules against a single message without performing I/O.
/// Rules are evaluated in ascending `(priority, created_at)` order; disabled rules
/// and account-scoped rules targeting another account are skipped.
pub fn evaluate_filters(rules: &[FilterRule], detail: &MessageDetail) -> FilterEvalPlan {
    let mut ordered: Vec<&FilterRule> = rules
        .iter()
        .filter(|r| r.enabled)
        .filter(|r| match &r.account_id {
            Some(aid) if !aid.trim().is_empty() => aid == &detail.header.account_id,
            _ => true,
        })
        .collect();
    ordered.sort_by_key(|r| (r.priority, r.created_at));

    let mut plan = FilterEvalPlan::default();
    for rule in ordered {
        if rule.conditions.is_empty() {
            continue;
        }
        let matched = match rule.match_mode {
            FilterMatchMode::All => rule.conditions.iter().all(|c| eval_condition(c, detail)),
            FilterMatchMode::Any => rule.conditions.iter().any(|c| eval_condition(c, detail)),
        };
        if !matched {
            continue;
        }

        plan.matched_rule_ids.push(rule.id.clone());
        plan.matched_rule_names.push(rule.name.clone());

        for action in &rule.actions {
            match action {
                FilterAction::MarkRead => {
                    plan.mark_read = true;
                    plan.mark_unread = false;
                }
                FilterAction::MarkUnread => {
                    plan.mark_unread = true;
                    plan.mark_read = false;
                }
                FilterAction::Star => plan.star = true,
                FilterAction::AddLabel { label_name } => {
                    let trimmed = label_name.trim();
                    if !trimmed.is_empty()
                        && !plan
                            .add_labels
                            .iter()
                            .any(|x| x.eq_ignore_ascii_case(trimmed))
                    {
                        plan.add_labels.push(trimmed.to_string());
                    }
                }
                FilterAction::MoveToFolder { folder_id } => {
                    if !folder_id.trim().is_empty() {
                        plan.move_to_folder_id = Some(folder_id.clone());
                        plan.archive = false;
                        plan.move_to_trash = false;
                        plan.move_to_junk = false;
                    }
                }
                FilterAction::Archive => {
                    plan.archive = true;
                    plan.move_to_folder_id = None;
                    plan.move_to_trash = false;
                    plan.move_to_junk = false;
                }
                FilterAction::MoveToTrash => {
                    plan.move_to_trash = true;
                    plan.move_to_folder_id = None;
                    plan.archive = false;
                    plan.move_to_junk = false;
                }
                FilterAction::MoveToJunk => {
                    plan.move_to_junk = true;
                    plan.move_to_folder_id = None;
                    plan.archive = false;
                    plan.move_to_trash = false;
                }
            }
        }

        if rule.stop_processing {
            break;
        }
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MessageHeader;

    fn sample_detail() -> MessageDetail {
        MessageDetail {
            header: MessageHeader {
                id: "m1".into(),
                account_id: "acc1".into(),
                folder_id: "fld_inbox".into(),
                imap_uid: Some(10),
                rfc_message_id: Some("<m1@partner.cn>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "t1".into(),
                subject: "2026年Q3增值税专用发票".into(),
                from_name: Some("周明 · 财务部".into()),
                from_addr: "finance@partner.cn".into(),
                to_addrs: "demo@rustyfox.local".into(),
                cc_addrs: String::new(),
                date_ts: 1_797_758_000,
                snippet: "请核对发票".into(),
                is_read: false,
                is_starred: false,
                has_attachment: true,
                size_bytes: 1024,
                eml_rel_path: "Mail/acc1/INBOX/2026-12/m1.eml".into(),
                content_sha256: "sha".into(),
                sync_state: crate::model::MessageSyncState::Full,
                sender_auth: crate::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "请核对附件中的增值税发票与预算清单".into(),
            html_body: None,
            attachments: vec![],
        }
    }

    #[test]
    fn evaluates_all_any_priority_and_stop_processing() {
        let msg = sample_detail();
        let rules = vec![
            FilterRule {
                id: "r2".into(),
                name: "自动归档".into(),
                enabled: true,
                priority: 20,
                match_mode: FilterMatchMode::Any,
                account_id: None,
                conditions: vec![FilterCondition {
                    field: FilterField::Body,
                    op: FilterOp::Contains,
                    value: "预算".into(),
                }],
                actions: vec![FilterAction::Archive],
                stop_processing: false,
                created_at: 2,
                updated_at: 2,
            },
            FilterRule {
                id: "r1".into(),
                name: "财务发票加标签".into(),
                enabled: true,
                priority: 10,
                match_mode: FilterMatchMode::All,
                account_id: Some("acc1".into()),
                conditions: vec![
                    FilterCondition {
                        field: FilterField::From,
                        op: FilterOp::Contains,
                        value: "partner.cn".into(),
                    },
                    FilterCondition {
                        field: FilterField::HasAttachment,
                        op: FilterOp::IsTrue,
                        value: String::new(),
                    },
                ],
                actions: vec![
                    FilterAction::AddLabel {
                        label_name: "财务发票".into(),
                    },
                    FilterAction::Star,
                ],
                stop_processing: true,
                created_at: 1,
                updated_at: 1,
            },
        ];

        let plan = evaluate_filters(&rules, &msg);
        assert_eq!(plan.matched_rule_ids, vec!["r1"]);
        assert!(plan.star);
        assert_eq!(plan.add_labels, vec!["财务发票"]);
        // r2 should not run because r1 had stop_processing = true
        assert!(!plan.archive);
    }

    #[test]
    fn evaluates_size_kb_mark_unread_and_move_to_junk() {
        let mut msg = sample_detail();
        msg.header.size_bytes = 250 * 1024;
        let rules = vec![
            FilterRule {
                id: "r_big".into(),
                name: "大附件未读提醒".into(),
                enabled: true,
                priority: 10,
                match_mode: FilterMatchMode::All,
                account_id: None,
                conditions: vec![
                    FilterCondition {
                        field: FilterField::SizeKb,
                        op: FilterOp::GreaterThan,
                        value: "100".into(),
                    },
                    FilterCondition {
                        field: FilterField::SizeKb,
                        op: FilterOp::LessThan,
                        value: "500".into(),
                    },
                ],
                actions: vec![FilterAction::MarkUnread, FilterAction::MoveToJunk],
                stop_processing: false,
                created_at: 1,
                updated_at: 1,
            },
        ];
        let plan = evaluate_filters(&rules, &msg);
        assert_eq!(plan.matched_rule_ids, vec!["r_big"]);
        assert!(plan.mark_unread);
        assert!(!plan.mark_read);
        assert!(plan.move_to_junk);

        msg.header.size_bytes = 50 * 1024;
        let plan_small = evaluate_filters(&rules, &msg);
        assert!(!plan_small.has_matches());
    }
}
