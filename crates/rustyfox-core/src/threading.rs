/// Strip repeating reply/forward prefixes (English + Chinese, ASCII & fullwidth colons)
/// so messages lacking `In-Reply-To`/`References` still thread reliably.
/// Uses a zero-copy slice cursor so long repeating prefix chains run in O(N) time.
pub fn normalize_subject(subject: &str) -> String {
    let mut cur = subject.trim();
    loop {
        cur = cur.trim_start();
        let mut next: Option<&str> = None;

        // Strip optional leading bracket tag like "[External] "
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
    cur.split_whitespace().collect::<Vec<_>>().join(" ")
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
    }
}
