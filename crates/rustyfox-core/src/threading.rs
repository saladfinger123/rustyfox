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
            let tag = trimmed[1..close].to_lowercase();
            if matches!(tag.as_str(), "external" | "外部" | "外部邮件" | "ext") {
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
        // Regression: Unicode case-folding that changes UTF-8 byte length must never panic
        assert_eq!(normalize_subject("[KKK] Kelvin Tag"), "[KKK] Kelvin Tag");
        assert_eq!(normalize_subject("[İ] Turkish I"), "[İ] Turkish I");
    }
}
