use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub from: Vec<String>,
    pub exclude_from: Vec<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: Vec<String>,
    pub folder: Option<String>,
    pub label: Option<String>,
    pub has_attachment: Option<bool>,
    pub is_unread: Option<bool>,
    pub is_starred: Option<bool>,
    pub before: Option<String>,
    pub after: Option<String>,
    /// Tokens with >= 3 chars: routed to SQLite FTS5 trigram index.
    pub fts_terms: Vec<String>,
    /// Tokens with 1-2 chars (e.g., 1-2 char Chinese): routed to normalized LIKE fallback.
    pub short_terms: Vec<String>,
    pub exclude_terms: Vec<String>,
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

pub fn parse_search_query(input: &str) -> SearchQuery {
    let mut result = SearchQuery::default();

    for raw_tok in tokenize(input) {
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
        let total_terms = result.fts_terms.len()
            + result.short_terms.len()
            + result.exclude_terms.len();
        if total_terms >= 64 {
            break;
        }
        let clean_fts: String = term
            .chars()
            .map(|c| if (c as u32) <= 0x1f { ' ' } else { c })
            .collect();
        let clean_fts_trimmed = trim_js(&clean_fts);
        if negated {
            result.exclude_terms.push(term.to_string());
        } else if clean_fts_trimmed.chars().count() >= 3 {
            result.fts_terms.push(clean_fts_trimmed.to_string());
        } else if !clean_fts_trimmed.is_empty() {
            result.short_terms.push(clean_fts_trimmed.to_string());
        }
    }

    result
}

pub fn compile_fts5_trigram_match(terms: &[String]) -> String {
    let mut parts = Vec::new();
    for raw in terms {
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
    parts.join(" AND ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn prop_search_query_and_fts5_compile_invariants(input in ".{0,160}") {
            let parsed = parse_search_query(&input);
            for term in &parsed.fts_terms {
                prop_assert!(term.chars().count() >= 3);
            }
            for term in &parsed.short_terms {
                let len = term.chars().count();
                prop_assert!((1..=2).contains(&len));
            }
            let fts_expr = compile_fts5_trigram_match(&parsed.fts_terms);
            prop_assert_eq!(fts_expr.matches('"').count() % 2, 0);
            prop_assert!(!fts_expr.chars().any(|c| (c as u32) <= 0x1f));
        }
    }

    #[test]
    fn caps_terms_at_64_and_routes_control_stripped_short_tokens() {
        let many: String = (0..100).map(|i| format!("word{i:03}")).collect::<Vec<_>>().join(" ");
        let parsed = parse_search_query(&many);
        assert_eq!(parsed.fts_terms.len(), 64);

        let ctl = parse_search_query("\u{0001}hi\u{0002} invoice");
        assert!(ctl.short_terms.contains(&"hi".to_string()));
        assert!(!ctl.fts_terms.iter().any(|t| t.contains("hi")));
        assert!(ctl.fts_terms.contains(&"invoice".to_string()));
    }
}
