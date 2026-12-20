use std::collections::HashMap;

/// Strip repeating reply/forward prefixes (English + Chinese, ASCII & fullwidth colons)
/// so messages lacking `In-Reply-To`/`References` still thread reliably.
pub fn normalize_subject(subject: &str) -> String {
    let mut s = subject.trim().to_string();
    loop {
        let trimmed = s.trim_start();
        let lower = trimmed.to_lowercase();
        let mut stripped = None;

        // Strip optional leading bracket tag like "[External] "
        if trimmed.starts_with('[')
            && let Some(close) = trimmed.find(']')
            && close <= 24
        {
            let tag = &lower[1..close];
            if matches!(tag, "external" | "外部" | "外部邮件" | "ext") {
                stripped = Some(trimmed[close + 1..].trim_start().to_string());
            }
        }

        if stripped.is_none() {
            for prefix in ["re", "fwd", "fw", "回复", "答复", "转发"] {
                if let Some(after) = lower.strip_prefix(prefix) {
                    let orig_after = &trimmed[prefix.len()..];
                    // Optional numbered form like Re[2]:
                    let after_num = if let Some(b) = orig_after.strip_prefix('[')
                        && let Some(end) = b.find(']')
                        && b[..end].bytes().all(|c| c.is_ascii_digit())
                    {
                        &b[end + 1..]
                    } else {
                        orig_after
                    };
                    if let Some(rest) = after_num
                        .strip_prefix(':')
                        .or_else(|| after_num.strip_prefix('：'))
                    {
                        let _ = after;
                        stripped = Some(rest.trim_start().to_string());
                        break;
                    }
                }
            }
        }

        match stripped {
            Some(next) if next != s => s = next,
            _ => break,
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
pub struct ThreadInput {
    pub id: String,
    pub rfc_message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub subject: String,
    pub date_ts: i64,
}

/// Assign deterministic `thread_id`s using Message-ID / In-Reply-To / References
/// first, then normalized subject fallback.
pub fn assign_thread_ids(mut inputs: Vec<ThreadInput>) -> HashMap<String, String> {
    inputs.sort_by_key(|m| m.date_ts);
    let mut msg_id_to_thread: HashMap<String, String> = HashMap::new();
    let mut subject_to_thread: HashMap<String, String> = HashMap::new();
    let mut out: HashMap<String, String> = HashMap::new();

    for item in inputs {
        let mut found: Option<String> = None;

        if let Some(ref irt) = item.in_reply_to
            && let Some(tid) = msg_id_to_thread.get(irt.trim())
        {
            found = Some(tid.clone());
        }
        if found.is_none() {
            for r in item.references.iter().rev() {
                if let Some(tid) = msg_id_to_thread.get(r.trim()) {
                    found = Some(tid.clone());
                    break;
                }
            }
        }
        let norm_subj = normalize_subject(&item.subject).to_lowercase();
        if found.is_none() && !norm_subj.is_empty() {
            found = subject_to_thread.get(&norm_subj).cloned();
        }

        let thread_id = found.unwrap_or_else(|| format!("thr_{}", item.id));
        if let Some(ref mid) = item.rfc_message_id {
            msg_id_to_thread.insert(mid.trim().to_string(), thread_id.clone());
        }
        if !norm_subj.is_empty() {
            subject_to_thread
                .entry(norm_subj)
                .or_insert_with(|| thread_id.clone());
        }
        out.insert(item.id, thread_id);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_chinese_and_english_subject_chains() {
        assert_eq!(
            normalize_subject("回复：Re[2]: 转发: [External] 2026 Q3 财务预算"),
            "2026 Q3 财务预算"
        );
        assert_eq!(normalize_subject("Fw:  Fwd：Project  Alpha"), "Project Alpha");
    }

    #[test]
    fn threads_by_references_and_subject_fallback() {
        let map = assign_thread_ids(vec![
            ThreadInput {
                id: "m1".into(),
                rfc_message_id: Some("<a@example.com>".into()),
                in_reply_to: None,
                references: vec![],
                subject: "合同评审".into(),
                date_ts: 100,
            },
            ThreadInput {
                id: "m2".into(),
                rfc_message_id: Some("<b@example.com>".into()),
                in_reply_to: Some("<a@example.com>".into()),
                references: vec!["<a@example.com>".into()],
                subject: "回复：合同评审".into(),
                date_ts: 200,
            },
            ThreadInput {
                id: "m3".into(),
                rfc_message_id: None,
                in_reply_to: None,
                references: vec![],
                subject: "Re: 合同评审".into(),
                date_ts: 300,
            },
            ThreadInput {
                id: "m4".into(),
                rfc_message_id: Some("<z@example.com>".into()),
                in_reply_to: None,
                references: vec![],
                subject: "无关主题".into(),
                date_ts: 400,
            },
        ]);

        assert_eq!(map["m1"], map["m2"]);
        assert_eq!(map["m1"], map["m3"]);
        assert_ne!(map["m1"], map["m4"]);
    }
}
