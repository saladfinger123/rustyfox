//! The Rust port of `src/search_query.ts`.
//! Foxmail/RustyFox search DSL parser and injection-safe SQLite FTS5 trigram
//! MATCH compiler verified via `rust-anything` behavioral gating.

#![forbid(unsafe_code)]

use serde::Serialize;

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
            if ch == '"' {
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

fn strip_outer_quotes(s: &str) -> &str {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
}

/// Port of `parseSearchQueryJson` (`src/search_query.ts:68`).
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
            && let Some(colon) = tok.find(':')
            && colon > 0
        {
            let key = tok[..colon].to_lowercase();
            let val = trim_js(strip_outer_quotes(&tok[colon + 1..]));
            if !val.is_empty() {
                match key.as_str() {
                    "from" => {
                        if negated {
                            result.exclude_from.push(val.to_lowercase());
                        } else {
                            result.from.push(val.to_lowercase());
                        }
                        continue;
                    }
                    "to" if !negated => {
                        result.to.push(val.to_lowercase());
                        continue;
                    }
                    "cc" if !negated => {
                        result.cc.push(val.to_lowercase());
                        continue;
                    }
                    "subject" if !negated => {
                        result.subject.push(val.to_string());
                        continue;
                    }
                    "folder" if !negated => {
                        result.folder = Some(val.to_string());
                        continue;
                    }
                    "label" if !negated => {
                        result.label = Some(val.to_string());
                        continue;
                    }
                    "has" if val.to_lowercase() == "attachment" => {
                        result.has_attachment = Some(!negated);
                        continue;
                    }
                    "is" => {
                        let lv = val.to_lowercase();
                        if lv == "unread" {
                            result.is_unread = Some(!negated);
                            continue;
                        }
                        if lv == "read" {
                            result.is_unread = Some(negated);
                            continue;
                        }
                        if lv == "starred" || lv == "flagged" {
                            result.is_starred = Some(!negated);
                            continue;
                        }
                    }
                    "before" if !negated && is_iso_date(val) => {
                        result.before = Some(val.to_string());
                        continue;
                    }
                    "after" if !negated && is_iso_date(val) => {
                        result.after = Some(val.to_string());
                        continue;
                    }
                    _ => {}
                }
            }
        }

        let term = trim_js(strip_outer_quotes(tok));
        if term.is_empty() {
            continue;
        }
        if negated {
            result.exclude_terms.push(term.to_string());
        } else if term.chars().count() >= 3 {
            result.fts_terms.push(term.to_string());
        } else {
            result.short_terms.push(term.to_string());
        }
    }

    serde_json::to_string(&result).map_err(|e| e.to_string())
}

/// Port of `compileFts5TrigramMatch` (`src/search_query.ts:168`).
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
}
