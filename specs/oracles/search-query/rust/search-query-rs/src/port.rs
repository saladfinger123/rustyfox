//! The Rust port of `src/search_query.ts`.
//! RustyFox search DSL parser and injection-safe SQLite FTS5 trigram
//! MATCH compiler verified via `rust-anything` behavioral gating.

#![forbid(unsafe_code)]

use serde::Serialize;

const MAX_SEARCH_TERMS: usize = 64;
const MAX_SIZE_BYTES: u64 = 100 * 1024 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum SearchWarningKind {
    InvalidValue,
    UnsupportedNegation,
    UnsupportedOperator,
}

#[derive(Debug, Serialize)]
struct SearchWarning {
    kind: SearchWarningKind,
    raw: String,
    operator: Option<String>,
    value: Option<String>,
}

#[derive(Debug, Default, Serialize)]
struct ParsedQuery {
    from: Vec<String>,
    exclude_from: Vec<String>,
    to: Vec<String>,
    cc: Vec<String>,
    subject: Vec<String>,
    folder: Option<String>,
    label: Option<String>,
    has_attachment: Option<bool>,
    is_unread: Option<bool>,
    is_starred: Option<bool>,
    before: Option<String>,
    after: Option<String>,
    fts_terms: Vec<String>,
    short_terms: Vec<String>,
    exclude_terms: Vec<String>,
    filenames: Vec<String>,
    filetypes: Vec<String>,
    larger: Option<String>,
    larger_bytes: Option<u64>,
    smaller: Option<String>,
    smaller_bytes: Option<u64>,
    ordered_keywords: Vec<String>,
    warnings: Vec<SearchWarning>,
    has_blocking_error: bool,
}

fn is_js_ws(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn trim_js(s: &str) -> &str {
    s.trim_matches(is_js_ws)
}

fn normalize_fullwidth_char(c: char) -> char {
    match c {
        '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}' => {
            char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
        }
        '\u{FF0D}' => '-',
        '\u{FF3F}' => '_',
        _ => c,
    }
}

fn normalize_fullwidth_alnum(s: &str) -> String {
    s.chars().map(normalize_fullwidth_char).collect()
}

fn tokenize(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    let n = chars.len();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < n {
        while i < n && is_js_ws(chars[i]) {
            i += 1;
        }
        if i >= n {
            break;
        }
        let mut tok = String::new();
        let mut in_quote = false;
        while i < n {
            let ch = chars[i];
            if in_quote && ch == '\\' && i + 1 < n && matches!(chars[i + 1], '"' | '\\') {
                tok.push(ch);
                tok.push(chars[i + 1]);
                i += 2;
            } else if ch == '"' {
                in_quote = !in_quote;
                tok.push(ch);
                i += 1;
            } else if !in_quote && is_js_ws(ch) {
                break;
            } else {
                tok.push(ch);
                i += 1;
            }
        }
        if !tok.is_empty() {
            tokens.push(tok);
        }
    }
    tokens
}

fn strip_outer_quotes_unescape(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\'
                && let Some(&next) = chars.peek()
                && matches!(next, '"' | '\\')
            {
                out.push(next);
                chars.next();
            } else {
                out.push(c);
            }
        }
        out
    } else {
        s.to_string()
    }
}

fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn normalize_date_condition(raw: &str) -> Option<String> {
    let norm = normalize_fullwidth_alnum(trim_js(raw));
    if norm.is_empty() {
        return None;
    }
    if let Some(last) = norm.chars().last() {
        let unit = last.to_ascii_lowercase();
        if matches!(unit, 'd' | 'w' | 'm' | 'y') {
            let num_part = &norm[..norm.len() - last.len_utf8()];
            if !num_part.is_empty()
                && num_part.bytes().all(|b| b.is_ascii_digit())
                && let Ok(n) = num_part.parse::<u32>()
            {
                let max_n = match unit {
                    'd' => 36_500,
                    'w' => 5_200,
                    'm' => 1_200,
                    'y' => 100,
                    _ => 0,
                };
                if n >= 1 && n <= max_n {
                    return Some(format!("{n}{unit}"));
                }
            }
            return None;
        }
    }
    let sep = if norm.contains('-') && !norm.contains('/') {
        '-'
    } else if norm.contains('/') && !norm.contains('-') {
        '/'
    } else {
        return None;
    };
    let mut parts = norm.split(sep);
    let y_str = parts.next()?;
    let m_str = parts.next()?;
    let d_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if y_str.len() != 4 || !(1..=2).contains(&m_str.len()) || !(1..=2).contains(&d_str.len()) {
        return None;
    }
    if !y_str.bytes().all(|b| b.is_ascii_digit())
        || !m_str.bytes().all(|b| b.is_ascii_digit())
        || !d_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year: u32 = y_str.parse().ok()?;
    let month: u32 = m_str.parse().ok()?;
    let day: u32 = d_str.parse().ok()?;
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn normalize_filetype_value(raw: &str) -> Option<String> {
    let norm = normalize_fullwidth_alnum(trim_js(raw));
    let trimmed = norm.trim_start_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    match lower.as_str() {
        "pdf" => return Some("pdf".to_string()),
        "word" => return Some("word".to_string()),
        "excel" | "sheet" | "表格" => return Some("excel".to_string()),
        "ppt" | "powerpoint" | "slides" | "演示" | "幻灯片" => return Some("ppt".to_string()),
        "image" | "img" | "图片" => return Some("image".to_string()),
        "archive" | "compressed" | "压缩包" => return Some("archive".to_string()),
        "document" | "文档" => return Some("document".to_string()),
        _ => {}
    }
    if lower.len() <= 16 && lower.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(lower)
    } else {
        None
    }
}

fn parse_size_condition(raw: &str) -> Option<(String, u64)> {
    let norm = normalize_fullwidth_alnum(trim_js(raw));
    if norm.is_empty() {
        return None;
    }
    let bytes_slice = norm.as_bytes();
    let mut split_at = bytes_slice.len();
    for (i, &b) in bytes_slice.iter().enumerate() {
        if !(b.is_ascii_digit() || b == b'.') {
            split_at = i;
            break;
        }
    }
    let num_str = &norm[..split_at];
    let unit_raw = norm[split_at..].trim().to_ascii_lowercase();
    if num_str.is_empty() || num_str.starts_with('.') || num_str.ends_with('.') {
        return None;
    }
    if num_str.bytes().filter(|&b| b == b'.').count() > 1 {
        return None;
    }
    let (multiplier, canon_unit): (u64, &str) = match unit_raw.as_str() {
        "" | "b" => (1, "B"),
        "k" | "kb" => (1024, "K"),
        "m" | "mb" => (1024 * 1024, "M"),
        "g" | "gb" => (1024 * 1024 * 1024, "G"),
        _ => return None,
    };
    let size_bytes: u64 = if let Some((int_s, frac_s)) = num_str.split_once('.') {
        if frac_s.len() > 6 {
            return None;
        }
        let int_val: u64 = int_s.parse().ok()?;
        let frac_val: u64 = frac_s.parse().ok()?;
        let scale = 10u64.pow(frac_s.len() as u32);
        let whole = int_val.checked_mul(multiplier)?;
        let frac_bytes =
            ((frac_val as u128) * (multiplier as u128) + (scale as u128 / 2)) / (scale as u128);
        whole.checked_add(u64::try_from(frac_bytes).ok()?)?
    } else {
        let int_val: u64 = num_str.parse().ok()?;
        int_val.checked_mul(multiplier)?
    };
    if size_bytes == 0 || size_bytes > MAX_SIZE_BYTES {
        return None;
    }
    let clean_num = if let Some((int_s, frac_s)) = num_str.split_once('.') {
        let int_trimmed = int_s.trim_start_matches('0');
        let int_part = if int_trimmed.is_empty() {
            "0"
        } else {
            int_trimmed
        };
        let frac_trimmed = frac_s.trim_end_matches('0');
        if frac_trimmed.is_empty() {
            int_part.to_string()
        } else {
            format!("{int_part}.{frac_trimmed}")
        }
    } else {
        let trimmed = num_str.trim_start_matches('0');
        if trimmed.is_empty() {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    };
    Some((format!("{clean_num}{canon_unit}"), size_bytes))
}

fn is_known_operator(key: &str) -> bool {
    matches!(
        key,
        "from"
            | "to"
            | "cc"
            | "subject"
            | "folder"
            | "label"
            | "has"
            | "is"
            | "before"
            | "after"
            | "filename"
            | "filetype"
            | "larger"
            | "smaller"
    )
}

fn is_non_operator_prefix(key: &str) -> bool {
    matches!(
        key,
        "re" | "fw"
            | "fwd"
            | "aw"
            | "sv"
            | "rv"
            | "http"
            | "https"
            | "ftp"
            | "ftps"
            | "mailto"
            | "tel"
            | "data"
            | "file"
            | "ws"
            | "wss"
            | "cid"
            | "urn"
            | "about"
            | "ssh"
            | "git"
            | "s3"
            | "chrome"
            | "edge"
            | "javascript"
    )
}

fn is_suspected_unsupported_operator(key: &str, raw_val: &str) -> bool {
    if raw_val.is_empty() {
        return false;
    }
    if raw_val.starts_with("//") || raw_val.starts_with(':') || raw_val.starts_with('\\') {
        return false;
    }
    if is_known_operator(key) || is_non_operator_prefix(key) {
        return false;
    }
    let bytes = key.as_bytes();
    (2..=20).contains(&bytes.len())
        && bytes[0].is_ascii_alphabetic()
        && bytes.iter().all(|&b| b.is_ascii_alphabetic() || b == b'_')
}

/// Port of `parseSearchQueryJson` (`src/search_query.ts`).
pub fn parse_search_query_json(input: String) -> Result<String, String> {
    let mut result = ParsedQuery::default();

    for raw_tok in tokenize(&input) {
        let (negated, tok) = if let Some(rest) = raw_tok.strip_prefix('-')
            && !rest.is_empty()
        {
            (true, rest)
        } else {
            (false, raw_tok.as_str())
        };

        if !tok.starts_with('"')
            && let Some(sep_pos) = tok.find([':', '\u{FF1A}'])
            && sep_pos > 0
        {
            let sep_char = tok[sep_pos..].chars().next().unwrap_or(':');
            let key = normalize_fullwidth_alnum(&tok[..sep_pos]).to_lowercase();
            let raw_val_part = &tok[sep_pos + sep_char.len_utf8()..];
            let unescaped_val = strip_outer_quotes_unescape(raw_val_part);
            let val_norm = normalize_fullwidth_alnum(trim_js(&unescaped_val));

            if is_known_operator(&key) {
                if val_norm.is_empty() {
                    result.warnings.push(SearchWarning {
                        kind: SearchWarningKind::InvalidValue,
                        raw: raw_tok,
                        operator: Some(key),
                        value: None,
                    });
                    result.has_blocking_error = true;
                    continue;
                }
                match key.as_str() {
                    "from" => {
                        if negated {
                            result.exclude_from.push(val_norm.to_lowercase());
                        } else {
                            result.from.push(val_norm.to_lowercase());
                        }
                    }
                    "to" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else {
                            result.to.push(val_norm.to_lowercase());
                        }
                    }
                    "cc" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else {
                            result.cc.push(val_norm.to_lowercase());
                        }
                    }
                    "subject" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else {
                            result.subject.push(val_norm);
                        }
                    }
                    "folder" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else {
                            result.folder = Some(val_norm);
                        }
                    }
                    "label" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else {
                            result.label = Some(val_norm);
                        }
                    }
                    "has" => {
                        if val_norm.to_lowercase() == "attachment" {
                            result.has_attachment = Some(!negated);
                        } else {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::InvalidValue,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        }
                    }
                    "is" => {
                        let lv = val_norm.to_lowercase();
                        if lv == "unread" {
                            result.is_unread = Some(!negated);
                        } else if lv == "read" {
                            result.is_unread = Some(negated);
                        } else if lv == "starred" || lv == "flagged" {
                            result.is_starred = Some(!negated);
                        } else {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::InvalidValue,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        }
                    }
                    "before" | "after" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some(canon) = normalize_date_condition(&val_norm) {
                            if key == "before" {
                                result.before = Some(canon);
                            } else {
                                result.after = Some(canon);
                            }
                        } else {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::InvalidValue,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        }
                    }
                    "filename" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else {
                            result.filenames.push(val_norm);
                        }
                    }
                    "filetype" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some(canon) = normalize_filetype_value(&val_norm) {
                            result.filetypes.push(canon);
                        } else {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::InvalidValue,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        }
                    }
                    "larger" | "smaller" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some((canon, bytes)) = parse_size_condition(&val_norm) {
                            if key == "larger" {
                                result.larger = Some(canon);
                                result.larger_bytes = Some(bytes);
                            } else {
                                result.smaller = Some(canon);
                                result.smaller_bytes = Some(bytes);
                            }
                        } else {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::InvalidValue,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        }
                    }
                    _ => {}
                }
                continue;
            } else if is_suspected_unsupported_operator(&key, raw_val_part) {
                result.warnings.push(SearchWarning {
                    kind: SearchWarningKind::UnsupportedOperator,
                    raw: raw_tok.clone(),
                    operator: Some(key),
                    value: if val_norm.is_empty() {
                        None
                    } else {
                        Some(val_norm)
                    },
                });
                if negated {
                    result.has_blocking_error = true;
                    continue;
                }
            }
        }

        let unescaped = strip_outer_quotes_unescape(tok);
        let term_trimmed = trim_js(&unescaped);
        if term_trimmed.is_empty() {
            continue;
        }
        let term = normalize_fullwidth_alnum(term_trimmed);
        let total_terms =
            result.fts_terms.len() + result.short_terms.len() + result.exclude_terms.len();
        if total_terms >= MAX_SEARCH_TERMS {
            break;
        }
        let clean_fts: String = term
            .chars()
            .map(|c| if (c as u32) <= 0x1f { ' ' } else { c })
            .collect();
        let clean_fts_trimmed = trim_js(&clean_fts);
        if negated {
            result.exclude_terms.push(term);
        } else if clean_fts_trimmed.chars().count() >= 3 {
            let s = clean_fts_trimmed.to_string();
            result.ordered_keywords.push(s.clone());
            result.fts_terms.push(s);
        } else if !clean_fts_trimmed.is_empty() {
            let s = clean_fts_trimmed.to_string();
            result.ordered_keywords.push(s.clone());
            result.short_terms.push(s);
        }
    }

    serde_json::to_string(&result).map_err(|e| e.to_string())
}

/// Port of `compileFts5TrigramMatch` (`src/search_query.ts`).
pub fn compile_fts5_trigram_match(terms_json: String) -> Result<String, String> {
    let Ok(serde_json::Value::Array(items)) =
        serde_json::from_str::<serde_json::Value>(&terms_json)
    else {
        return Ok(String::new());
    };
    let mut parts = Vec::new();
    for item in items {
        let serde_json::Value::String(raw) = item else {
            continue;
        };
        let replaced: String = raw
            .chars()
            .map(|c| if (c as u32) <= 0x1f { ' ' } else { c })
            .collect();
        let cleaned = trim_js(&replaced);
        if cleaned.chars().count() < 3 {
            continue;
        }
        let escaped = cleaned.replace('"', "\"\"");
        parts.push(format!("\"{escaped}\""));
    }
    Ok(parts.join(" AND "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_cjk_short_and_fts_terms() {
        let json = parse_search_query_json(
            "from:Boss@QQ.com has:attachment is:unread 税 发票 2026预算 -广告".into(),
        );
        let text = json.unwrap_or_default();
        assert!(text.contains("\"from\":[\"boss@qq.com\"]"));
        assert!(text.contains("\"has_attachment\":true"));
        assert!(text.contains("\"is_unread\":true"));
        assert!(text.contains("\"short_terms\":[\"税\",\"发票\"]"));
        assert!(text.contains("\"fts_terms\":[\"2026预算\"]"));
        assert!(text.contains("\"exclude_terms\":[\"广告\"]"));
    }

    #[test]
    fn compiles_injection_safe_fts5_match() {
        assert_eq!(
            compile_fts5_trigram_match("[\"2026预算\",\"a\\\"b\\\"c\",\"发票\"]".into()),
            Ok("\"2026预算\" AND \"a\"\"b\"\"c\"".into())
        );
        assert_eq!(
            compile_fts5_trigram_match("bad json".into()),
            Ok(String::new())
        );
    }

    #[test]
    fn supports_stage1_dates_colons_fullwidth_attachments_sizes_and_warnings() {
        let ok_json = parse_search_query_json(
            "from：Alan ＰＫＧ-3 after:2026/12/8 before:7d filename:\"报价 单.pdf\" filetype:图片 larger:1.5M smaller:500K".into(),
        )
        .unwrap();
        assert!(ok_json.contains("\"from\":[\"alan\"]"));
        assert!(ok_json.contains("\"fts_terms\":[\"PKG-3\"]"));
        assert!(ok_json.contains("\"after\":\"2026-12-08\""));
        assert!(ok_json.contains("\"before\":\"7d\""));
        assert!(ok_json.contains("\"filenames\":[\"报价 单.pdf\"]"));
        assert!(ok_json.contains("\"filetypes\":[\"image\"]"));
        assert!(ok_json.contains("\"larger_bytes\":1572864"));
        assert!(ok_json.contains("\"smaller_bytes\":512000"));
        assert!(ok_json.contains("\"warnings\":[]"));
        assert!(ok_json.contains("\"has_blocking_error\":false"));

        let warn_json = parse_search_query_json(
            "RE:Budget 10:30 https://example.com after:2026-13-40 bcc:carol@test.com".into(),
        )
        .unwrap();
        assert!(warn_json.contains("\"invalid_value\""));
        assert!(warn_json.contains("\"unsupported_operator\""));
        assert!(warn_json.contains("\"has_blocking_error\":true"));
        assert!(!warn_json.contains("\"operator\":\"re\""));
        assert!(!warn_json.contains("\"operator\":\"https\""));
    }
}
