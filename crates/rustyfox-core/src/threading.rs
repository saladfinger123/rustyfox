/// Parse repeating reply/forward prefixes (English + Chinese, ASCII & fullwidth colons)
/// so messages lacking `In-Reply-To`/`References` thread accurately without merging unrelated
/// same-subject originals.
/// Returns `(normalized_subject, is_reply_or_forward)`.
/// Leading transport tags like `[External]` / `[外部]` are stripped from the normalized subject
/// but do NOT count as reply/forward prefixes.
/// Uses a zero-copy slice cursor so long repeating prefix chains run in O(N) time.
pub fn parse_subject_threading(subject: &str) -> (String, bool) {
    let mut cur = subject.trim();
    let mut is_reply = false;
    loop {
        cur = cur.trim_start();
        let mut next: Option<&str> = None;

        // Strip optional leading bracket tag like "[External] " — does NOT mark as reply.
        if cur.starts_with('[')
            && let Some(close) = cur.find(']')
            && close <= 24
        {
            let tag = cur[1..close].to_lowercase();
            if matches!(tag.as_str(), "external" | "外部" | "外部邮件" | "ext") {
                next = Some(cur[close + 1..].trim_start());
            }
        }

        if next.is_none() {
            for prefix in [
                "re", "fwd", "fw", "aw", "sv", "rv", "tr", "wg", "回复", "答复", "转发",
            ] {
                let rest_after_prefix = if prefix.is_ascii() {
                    cur.get(..prefix.len())
                        .filter(|p| p.eq_ignore_ascii_case(prefix))
                        .map(|_| &cur[prefix.len()..])
                } else {
                    cur.strip_prefix(prefix)
                };
                if let Some(orig_after) = rest_after_prefix {
                    // Optional space and/or numbered form like Re[2]: or Re :
                    let trimmed_after = orig_after.trim_start();
                    let after_num = if let Some(b) = trimmed_after.strip_prefix('[')
                        && let Some(end) = b.find(']')
                        && b[..end].bytes().all(|c| c.is_ascii_digit())
                    {
                        b[end + 1..].trim_start()
                    } else {
                        trimmed_after
                    };
                    if let Some(rest) = after_num
                        .strip_prefix(':')
                        .or_else(|| after_num.strip_prefix('：'))
                    {
                        is_reply = true;
                        next = Some(rest.trim_start());
                        break;
                    }
                }
            }
        }

        match next {
            Some(trimmed) if trimmed.len() < cur.len() => cur = trimmed,
            _ => break,
        }
    }
    let normalized = cur.split_whitespace().collect::<Vec<_>>().join(" ");
    (normalized, is_reply)
}

/// Strip repeating reply/forward prefixes (English + Chinese, ASCII & fullwidth colons)
/// so messages lacking `In-Reply-To`/`References` still thread reliably.
pub fn normalize_subject(subject: &str) -> String {
    parse_subject_threading(subject).0
}

/// Returns `true` if `subject` contains at least one reply/forward prefix (`Re:`, `Fwd:`, `回复：`, etc.).
/// Leading tags like `[External]` / `[外部]` alone return `false`.
pub fn is_reply_subject(subject: &str) -> bool {
    parse_subject_threading(subject).1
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
        assert_eq!(normalize_subject("Aw: Sv: 回复[2]：合同审阅"), "合同审阅");
        // Regression: Unicode case-folding that changes UTF-8 byte length must never panic
        assert_eq!(normalize_subject("[KKK] Kelvin Tag"), "[KKK] Kelvin Tag");
        assert_eq!(normalize_subject("[İ] Turkish I"), "[İ] Turkish I");
        let repeated = format!("{}Budget", "Re: ".repeat(20_000));
        assert_eq!(normalize_subject(&repeated), "Budget");
        assert!(is_reply_subject(&repeated));
    }

    #[test]
    fn distinguishes_reply_prefixes_from_external_tags() {
        assert!(!is_reply_subject("日报"));
        assert!(!is_reply_subject("[External] 日报"));
        assert!(!is_reply_subject("[外部] Daily Report"));
        assert!(!is_reply_subject("[外部邮件] Project Update"));
        assert!(!is_reply_subject("Report: Q3 Summary"));

        assert!(is_reply_subject("Re: 日报"));
        assert!(is_reply_subject("回复：日报"));
        assert!(is_reply_subject("回复: 日报"));
        assert!(is_reply_subject("答复：合同审阅"));
        assert!(is_reply_subject("转发：发票"));
        assert!(is_reply_subject("[External] Re: 日报"));
        assert!(is_reply_subject("[外部] 回复[2]：日报"));
        assert!(is_reply_subject("Fw:  Fwd：Project Alpha"));
        assert_eq!(parse_subject_threading("[External] 日报"), ("日报".into(), false));
        assert_eq!(parse_subject_threading("[External] Re: 日报"), ("日报".into(), true));
    }
}
