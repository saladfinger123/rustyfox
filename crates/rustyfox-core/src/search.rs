use serde::{Deserialize, Serialize};

use crate::model::SyncTimeWindow;

/// Known SQLite FTS5 content columns (excludes `code_tokens` so literal substring
/// queries never bleed into normalized code tokens like `|pkg30|`).
pub const FTS5_CONTENT_COLUMNS: &str =
    "{subject from_addr to_addrs cc_addrs text_body attachment_names}";

const MAX_CODE_TOKENS_PER_DOC: usize = 256;
const MAX_SEARCH_TERMS: usize = 64;
const MAX_SIZE_BYTES: u64 = 100 * 1024 * 1024 * 1024; // 100 GiB

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LocalCoverageReason {
    /// Account has a non-All sync time window (e.g. last 30 days, since date, or new only).
    TimeWindowLimited,
    /// Account download scope is headers_only or messages with sync_state='headers_only' exist.
    HeadersOnlyMessages,
    /// One or more IMAP folders have not completed a full sync or were truncated (e.g. max_messages_per_folder).
    IncompleteFolderSync,
    /// Some folders are excluded from sync (excluded_folders or sync_junk_and_trash=false).
    ExcludedFolders,
    /// Retention policy prunes old local messages or bodies.
    RetentionPruning,
    /// Account or folder has never completed an initial sync.
    NeverSynced,
}

#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct SearchLocalCoverage {
    /// True if any IMAP account/folder in the current search scope may be missing remote messages or bodies locally.
    pub may_be_incomplete: bool,
    /// True if the current search scope contains at least one online IMAP account (vs pure LocalArchive).
    pub has_imap_accounts: bool,
    /// Structured reasons explaining why local coverage may be incomplete.
    pub reasons: Vec<LocalCoverageReason>,
    /// Number of messages in scope currently stored as `headers_only` (body not searchable locally).
    pub headers_only_count: usize,
    /// Number of IMAP folders in scope that are not completely synced (`sync_complete = 0` or `sync_initialized = 0`).
    pub incomplete_folder_count: usize,
    /// Most restrictive non-All sync time window in scope, if any.
    pub limited_time_window: Option<SyncTimeWindow>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SearchWarningKind {
    /// Known operator with missing or malformed value (e.g. `after:2026-13-40`, `larger:abc`, `is:unknown`, `from:`).
    InvalidValue,
    /// Known operator used with `-` negation where negation is unsupported (e.g. `-after:7d`, `-folder:INBOX`).
    UnsupportedNegation,
    /// Suspected operator syntax whose keyword is not supported (e.g. `bcc:carol`, `size:5M`, `category:work`).
    UnsupportedOperator,
}

#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct SearchWarning {
    pub kind: SearchWarningKind,
    /// Original raw token fragment from the user's query.
    pub raw: String,
    /// Normalized operator name if applicable (e.g. `"after"`, `"bcc"`).
    pub operator: Option<String>,
    /// Value portion of the token if present.
    pub value: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SearchMatchField {
    Body,
    Subject,
    From,
    To,
    Cc,
    Attachment,
}

#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct SearchMatchContext {
    /// Primary match location (`Body` when a body excerpt was extracted; otherwise highest-priority metadata field).
    pub matched_field: SearchMatchField,
    /// Plain-text excerpt around the matched hit in the body, or cleaned fallback snippet when matched only in metadata.
    pub excerpt: String,
    /// All fields where any positive query criterion matched.
    pub matched_fields: Vec<SearchMatchField>,
    /// The specific message ID that matched (for thread mode, the newest matching member in the thread).
    pub matched_message_id: String,
}

#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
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
    /// Canonical `YYYY-MM-DD` or relative `<n><d|w|m|y>` (e.g. `"7d"`).
    pub before: Option<String>,
    /// Canonical `YYYY-MM-DD` or relative `<n><d|w|m|y>` (e.g. `"7d"`).
    pub after: Option<String>,
    /// Tokens with >= 3 chars: routed to SQLite FTS5 trigram index.
    pub fts_terms: Vec<String>,
    /// Tokens with 1-2 chars (e.g., 1-2 char Chinese): routed to normalized LIKE fallback.
    pub short_terms: Vec<String>,
    pub exclude_terms: Vec<String>,
    /// Attachment filename substring filters (`filename:`).
    #[serde(default)]
    pub filenames: Vec<String>,
    /// Attachment type category (`pdf`, `word`, `excel`, `ppt`, `image`, `archive`, `document`)
    /// or specific lowercase file extension (`docx`, `dwg`, `csv`, ...).
    #[serde(default)]
    pub filetypes: Vec<String>,
    /// Canonical size threshold string for `larger:` (e.g. `"5M"`, `"500K"`).
    #[serde(default)]
    pub larger: Option<String>,
    /// Parsed minimum message size in bytes (strict `>` comparison).
    #[serde(default)]
    pub larger_bytes: Option<u64>,
    /// Canonical size threshold string for `smaller:` (e.g. `"1M"`, `"100K"`).
    #[serde(default)]
    pub smaller: Option<String>,
    /// Parsed maximum message size in bytes (strict `<` comparison).
    #[serde(default)]
    pub smaller_bytes: Option<u64>,
    /// Positive keywords in original user order (used for lossless filter-panel round-trip).
    #[serde(default)]
    pub ordered_keywords: Vec<String>,
    /// Structured parser warnings for invalid values, unsupported negations, or unsupported operators.
    #[serde(default)]
    pub warnings: Vec<SearchWarning>,
    /// True when the query contains a blocking condition error (`InvalidValue`, `UnsupportedNegation`,
    /// or negated `UnsupportedOperator`); storage fails closed (returns 0 hits) instead of silently
    /// ignoring the broken condition and returning overly broad results.
    #[serde(default)]
    pub has_blocking_error: bool,
}

impl SearchQuery {
    /// Returns true if the query includes any text/metadata matching criteria that warrant
    /// computing per-result match contexts on the current page.
    pub fn has_text_match_criteria(&self) -> bool {
        !self.fts_terms.is_empty()
            || !self.short_terms.is_empty()
            || !self.subject.is_empty()
            || !self.from.is_empty()
            || !self.to.is_empty()
            || !self.cc.is_empty()
            || !self.filenames.is_empty()
            || !self.filetypes.is_empty()
    }

    /// Convert parsed query into the Stage 2 filter-panel draft representation.
    pub fn to_filter_draft(&self) -> SearchFilterDraft {
        let keywords = if !self.ordered_keywords.is_empty() {
            self.ordered_keywords.clone()
        } else {
            let mut k = self.fts_terms.clone();
            k.extend(self.short_terms.iter().cloned());
            k
        };
        SearchFilterDraft {
            from: self.from.clone(),
            exclude_from: self.exclude_from.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            subject: self.subject.clone(),
            keywords,
            exclude_terms: self.exclude_terms.clone(),
            after: self.after.clone(),
            before: self.before.clone(),
            folder: self.folder.clone(),
            label: self.label.clone(),
            is_unread: self.is_unread,
            is_starred: self.is_starred,
            has_attachment: self.has_attachment,
            filenames: self.filenames.clone(),
            filetypes: self.filetypes.clone(),
            larger: self.larger.clone(),
            smaller: self.smaller.clone(),
        }
    }
}

/// Structured representation for the Stage 2 filter panel <-> search query text round-trip.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct SearchFilterDraft {
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub exclude_from: Vec<String>,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub subject: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub exclude_terms: Vec<String>,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub is_unread: Option<bool>,
    #[serde(default)]
    pub is_starred: Option<bool>,
    #[serde(default)]
    pub has_attachment: Option<bool>,
    #[serde(default)]
    pub filenames: Vec<String>,
    #[serde(default)]
    pub filetypes: Vec<String>,
    #[serde(default)]
    pub larger: Option<String>,
    #[serde(default)]
    pub smaller: Option<String>,
}

/// IPC payload returned by backend `parse_search_query` for the Stage 2 filter panel.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct ParsedSearchQueryResult {
    pub draft: SearchFilterDraft,
    pub warnings: Vec<SearchWarning>,
    pub has_blocking_error: bool,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SavedSearchScopeStatus {
    #[default]
    Valid,
    MissingAccount,
    MissingFolder,
}

#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    pub query: String,
    pub account_id: Option<String>,
    pub folder_id: Option<String>,
    pub account_label: String,
    pub folder_label: String,
    pub scope_status: SavedSearchScopeStatus,
    pub sort_order: i32,
    pub created_at: i64,
    pub updated_at: i64,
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

/// Normalize full-width ASCII alphanumerics (`Ａ-Ｚ`, `ａ-ｚ`, `０-９`) and full-width
/// hyphen/underscore (`－`, `＿`) to half-width ASCII while leaving CJK punctuation untouched.
#[inline]
pub fn normalize_fullwidth_char(c: char) -> char {
    match c {
        '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}' => {
            char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
        }
        '\u{FF0D}' => '-',
        '\u{FF3F}' => '_',
        _ => c,
    }
}

/// Normalize full-width ASCII alphanumerics and `－`/`＿` across a string.
pub fn normalize_fullwidth_alnum(s: &str) -> String {
    if !contains_fullwidth_alnum(s) {
        return s.to_string();
    }
    s.chars().map(normalize_fullwidth_char).collect()
}

/// Fast check whether `s` contains any character affected by [`normalize_fullwidth_alnum`].
#[inline]
pub fn contains_fullwidth_alnum(s: &str) -> bool {
    // All target codepoints (\u{FF0D}..\u{FF5A}) encode in UTF-8 starting with 0xEF 0xBC or 0xEF 0xBD.
    if !s.as_bytes().contains(&0xEF) {
        return false;
    }
    s.chars().any(|c| normalize_fullwidth_char(c) != c)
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

fn strip_outer_quotes_unescape(s: &str) -> (String, bool) {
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
        (out, true)
    } else {
        (s.to_string(), false)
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

/// Parse an absolute date (`YYYY-MM-DD`, `YYYY-M-D`, `YYYY/MM/DD`, `YYYY/M/D`) with real
/// Gregorian calendar validation, or a relative date (`<n><d|w|m|y>`, e.g. `7d`, `2w`, `3m`, `1y`).
/// Returns canonical ISO `"YYYY-MM-DD"` or lowercase relative `"<n><unit>"`.
pub fn normalize_date_condition(raw: &str) -> Option<String> {
    let norm = normalize_fullwidth_alnum(trim_js(raw));
    if norm.is_empty() {
        return None;
    }

    // 1. Relative date: `<positive_int><d|w|m|y>` (case-insensitive)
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

    // 2. Absolute date: consistent separator `-` or `/`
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
    let max_day = days_in_month(year, month);
    if day < 1 || day > max_day {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Parse a relative date token (already canonical, e.g. `"7d"`, `"2w"`, `"3m"`, `"1y"`) into `(count, unit)`.
pub fn parse_relative_date_spec(spec: &str) -> Option<(u32, char)> {
    let last = spec.chars().last()?;
    let unit = last.to_ascii_lowercase();
    if !matches!(unit, 'd' | 'w' | 'm' | 'y') {
        return None;
    }
    let num_part = &spec[..spec.len() - last.len_utf8()];
    if num_part.is_empty() || !num_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = num_part.parse().ok()?;
    if n == 0 {
        return None;
    }
    Some((n, unit))
}

/// Normalize a `filetype:` value into either a canonical category (`pdf`, `word`, `excel`,
/// `ppt`, `image`, `archive`, `document`) or a validated lowercase file extension (`docx`, `dwg`, ...).
pub fn normalize_filetype_value(raw: &str) -> Option<String> {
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

/// Parse a message size expression (`larger:` / `smaller:`) using binary IEC units
/// (`1K = 1024`, `1M = 1,048,576`, `1G = 1,073,741,824`, bare or `B` = bytes).
/// Accepts integers and simple decimals (e.g. `500K`, `5M`, `1.5M`, `2MB`, `1024B`).
/// Returns `(canonical_display, bytes)`. Rejects 0, negative, or > 100 GiB.
pub fn parse_size_condition(raw: &str) -> Option<(String, u64)> {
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
        let frac_bytes = ((frac_val as u128) * (multiplier as u128) + (scale as u128 / 2))
            / (scale as u128);
        whole.checked_add(u64::try_from(frac_bytes).ok()?)?
    } else {
        let int_val: u64 = num_str.parse().ok()?;
        int_val.checked_mul(multiplier)?
    };

    if size_bytes == 0 || size_bytes > MAX_SIZE_BYTES {
        return None;
    }

    // Format canonical display cleanly (e.g. "5M", "1.5M", "500K", "1024B")
    let clean_num = if let Some((int_s, frac_s)) = num_str.split_once('.') {
        let int_trimmed = int_s.trim_start_matches('0');
        let int_part = if int_trimmed.is_empty() { "0" } else { int_trimmed };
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
        // Email reply / forward prefixes
        "re" | "fw" | "fwd" | "aw" | "sv" | "rv"
        // Standard URI / protocol schemes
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
    // Must be an ASCII identifier of length 2..=20 starting with a letter, containing only letters/underscores.
    // This excludes times (`10:30`), drive letters (`C:\`), version tags (`v1:2`), and Chinese labels (`注意：xxx`).
    let bytes = key.as_bytes();
    (2..=20).contains(&bytes.len())
        && bytes[0].is_ascii_alphabetic()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphabetic() || b == b'_')
}

/// Extract bounded "letters + optional [-_ ] + digits" canonical code tokens from `text`.
///
/// Boundary rules:
/// - Left boundary: start of text or non-ASCII-alphanumeric (so Chinese `请核对PKG-3图纸` extracts `pkg3`,
///   while `XPKG-3` does not).
/// - `letters`: 1..=12 ASCII letters (`a-z`), normalized from full-width.
/// - `separator`: optional single `-`, `_`, or space (including full-width `－`, `＿`, `\u{3000}`).
/// - `digits`: 1..=8 ASCII digits (`0-9`), normalized from full-width.
/// - Right boundary: end of text or non-ASCII-alphanumeric (so `PKG-30` extracts `pkg30` and NEVER `pkg3`,
///   and `PKG-3A` / `H2O` extract nothing).
pub fn extract_canonical_codes(text: &str) -> Vec<String> {
    let chars: Vec<char> = text
        .chars()
        .map(|c| {
            let n = normalize_fullwidth_char(c);
            if n == '\u{3000}' {
                ' '
            } else if n.is_ascii_uppercase() {
                n.to_ascii_lowercase()
            } else {
                n
            }
        })
        .collect();
    let n = chars.len();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut i = 0;

    while i < n {
        // Check left boundary: must start at ASCII letter preceded by non-ASCII-alnum (or start).
        if !chars[i].is_ascii_lowercase() {
            i += 1;
            continue;
        }
        if i > 0 && chars[i - 1].is_ascii_alphanumeric() {
            while i < n && chars[i].is_ascii_alphanumeric() {
                i += 1;
            }
            continue;
        }

        let letter_start = i;
        while i < n && chars[i].is_ascii_lowercase() {
            i += 1;
        }
        let letter_len = i - letter_start;
        if !(1..=12).contains(&letter_len) {
            continue;
        }

        let mut j = i;
        if j < n && matches!(chars[j], '-' | '_' | ' ') {
            j += 1;
        }

        let digit_start = j;
        while j < n && chars[j].is_ascii_digit() {
            j += 1;
        }
        let digit_len = j - digit_start;
        if !(1..=8).contains(&digit_len) {
            continue;
        }

        // Right boundary: must be end of string or non-ASCII-alnum
        if j < n && chars[j].is_ascii_alphanumeric() {
            continue;
        }

        let mut canonical = String::with_capacity(letter_len + digit_len);
        for &c in &chars[letter_start..letter_start + letter_len] {
            canonical.push(c);
        }
        for &c in &chars[digit_start..digit_start + digit_len] {
            canonical.push(c);
        }
        if seen.insert(canonical.clone()) {
            out.push(canonical);
            if out.len() >= MAX_CODE_TOKENS_PER_DOC {
                break;
            }
        }
        // Advance `i` to end of digits so we don't re-scan digits, while still allowing
        // chained codes separated by `-` (e.g. `A1-B2` starts `B2` right after `-`).
        i = j;
    }

    out
}

/// If the entire trimmed `term` is a single "letters + optional [-_ ] + digits" code
/// (e.g. `QX042`, `QX-042`, `QX 042`, `PKG3`, `PKG-3`, `ＰＫＧ-3`), return its canonical
/// lowercase form (`qx042`, `pkg3`). Otherwise return `None`.
pub fn parse_query_code_canonical(term: &str) -> Option<String> {
    let trimmed = trim_js(term);
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed
        .chars()
        .map(|c| {
            let n = normalize_fullwidth_char(c);
            if n == '\u{3000}' {
                ' '
            } else if n.is_ascii_uppercase() {
                n.to_ascii_lowercase()
            } else {
                n
            }
        })
        .collect();
    let n = chars.len();
    let mut i = 0;
    while i < n && chars[i].is_ascii_lowercase() {
        i += 1;
    }
    let letter_len = i;
    if !(1..=12).contains(&letter_len) {
        return None;
    }
    if i < n && matches!(chars[i], '-' | '_' | ' ') {
        i += 1;
    }
    let digit_start = i;
    while i < n && chars[i].is_ascii_digit() {
        i += 1;
    }
    let digit_len = i - digit_start;
    if i != n || !(1..=8).contains(&digit_len) {
        return None;
    }
    let mut canonical = String::with_capacity(letter_len + digit_len);
    for &c in &chars[..letter_len] {
        canonical.push(c);
    }
    for &c in &chars[digit_start..] {
        canonical.push(c);
    }
    Some(canonical)
}

/// Build the delimiter-wrapped `code_tokens` FTS5 column string (`"|qx042| |pkg3|"`).
/// Wrapping each canonical code in `|...|` prevents FTS5 trigram substring bleed
/// (e.g. searching `|pkg3|` never matches `|pkg30|`).
pub fn format_code_tokens_column(parts: &[&str]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut tokens = Vec::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        for code in extract_canonical_codes(part) {
            if seen.insert(code.clone()) {
                tokens.push(format!("|{code}|"));
                if tokens.len() >= MAX_CODE_TOKENS_PER_DOC {
                    return tokens.join(" ");
                }
            }
        }
    }
    tokens.join(" ")
}

/// Returns true if `text` contains the exact bounded canonical code `canonical` (e.g. `"pkg3"`).
pub fn text_contains_canonical_code(text: &str, canonical: &str) -> bool {
    if text.is_empty() || canonical.is_empty() {
        return false;
    }
    extract_canonical_codes(text).iter().any(|c| c == canonical)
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
            && let Some(sep_pos) = tok.find([':', '\u{FF1A}'])
            && sep_pos > 0
        {
            let sep_char = tok[sep_pos..].chars().next().unwrap_or(':');
            let key_raw = &tok[..sep_pos];
            let key = normalize_fullwidth_alnum(key_raw).to_lowercase();
            let raw_val_part = &tok[sep_pos + sep_char.len_utf8()..];
            let (unescaped_val, _) = strip_outer_quotes_unescape(raw_val_part);
            let val_trimmed = trim_js(&unescaped_val);
            let val_norm = normalize_fullwidth_alnum(val_trimmed);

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
                    "before" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some(canon) = normalize_date_condition(&val_norm) {
                            result.before = Some(canon);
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
                    "after" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some(canon) = normalize_date_condition(&val_norm) {
                            result.after = Some(canon);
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
                    "larger" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some((canon, bytes)) = parse_size_condition(&val_norm) {
                            result.larger = Some(canon);
                            result.larger_bytes = Some(bytes);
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
                    "smaller" => {
                        if negated {
                            result.warnings.push(SearchWarning {
                                kind: SearchWarningKind::UnsupportedNegation,
                                raw: raw_tok,
                                operator: Some(key),
                                value: Some(val_norm),
                            });
                            result.has_blocking_error = true;
                        } else if let Some((canon, bytes)) = parse_size_condition(&val_norm) {
                            result.smaller = Some(canon);
                            result.smaller_bytes = Some(bytes);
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
                    // Negated unsupported operator (e.g. `-bcc:carol`) must fail closed; falling through
                    // to `exclude_terms` would match almost every email and silently mislead the user.
                    result.has_blocking_error = true;
                    continue;
                }
                // Positive unsupported operator falls through as a literal term so it is neither
                // silently ignored (which would over-broaden) nor fatal for unquoted log fragments.
            }
        }

        let (unescaped_term, _) = strip_outer_quotes_unescape(tok);
        let term_trimmed = trim_js(&unescaped_term);
        if term_trimmed.is_empty() {
            continue;
        }
        let term_norm = normalize_fullwidth_alnum(term_trimmed);
        let total_terms =
            result.fts_terms.len() + result.short_terms.len() + result.exclude_terms.len();
        if total_terms >= MAX_SEARCH_TERMS {
            break;
        }
        let clean_fts: String = term_norm
            .chars()
            .map(|c| if (c as u32) <= 0x1f { ' ' } else { c })
            .collect();
        let clean_fts_trimmed = trim_js(&clean_fts);
        if negated {
            result.exclude_terms.push(term_norm);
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

    result
}

/// Format an operator value or keyword so that re-parsing via [`parse_search_query`] is lossless,
/// even when values contain whitespace, double quotes, backslashes, colons, or leading `-`.
fn format_quoted_value(val: &str, force_quote: bool) -> String {
    let needs_quotes = force_quote
        || val.is_empty()
        || val.chars().any(|c| is_js_ws(c) || c == '"');
    if !needs_quotes {
        return val.to_string();
    }
    let mut out = String::with_capacity(val.len() + 4);
    out.push('"');
    let chars: Vec<char> = val.chars().collect();
    for (idx, &c) in chars.iter().enumerate() {
        if c == '"' {
            out.push('\\');
            out.push('"');
        } else if c == '\\' {
            // Escape backslashes when they precede `"`, another `\`, or sit at the very end
            // (where an unescaped trailing `\` would escape the closing `"`).
            let next = chars.get(idx + 1).copied();
            if matches!(next, Some('"') | Some('\\') | None) {
                out.push('\\');
                out.push('\\');
            } else {
                out.push('\\');
            }
        } else {
            out.push(c);
        }
    }
    out.push('"');
    out
}

/// Serialize a [`SearchFilterDraft`] back into canonical search query syntax.
/// Round-trips cleanly through [`parse_search_query`].
pub fn format_search_query(draft: &SearchFilterDraft) -> String {
    let mut parts: Vec<String> = Vec::new();

    let push_op = |parts: &mut Vec<String>, prefix: &str, raw: &str| {
        let trimmed = trim_js(raw);
        if trimmed.is_empty() {
            return;
        }
        parts.push(format!("{prefix}{}", format_quoted_value(trimmed, false)));
    };

    for v in &draft.from {
        push_op(&mut parts, "from:", v);
    }
    for v in &draft.exclude_from {
        push_op(&mut parts, "-from:", v);
    }
    for v in &draft.to {
        push_op(&mut parts, "to:", v);
    }
    for v in &draft.cc {
        push_op(&mut parts, "cc:", v);
    }
    for v in &draft.subject {
        push_op(&mut parts, "subject:", v);
    }
    if let Some(ref folder) = draft.folder {
        push_op(&mut parts, "folder:", folder);
    }
    if let Some(ref label) = draft.label {
        push_op(&mut parts, "label:", label);
    }
    match draft.has_attachment {
        Some(true) => parts.push("has:attachment".to_string()),
        Some(false) => parts.push("-has:attachment".to_string()),
        None => {}
    }
    match draft.is_unread {
        Some(true) => parts.push("is:unread".to_string()),
        Some(false) => parts.push("is:read".to_string()),
        None => {}
    }
    match draft.is_starred {
        Some(true) => parts.push("is:starred".to_string()),
        Some(false) => parts.push("-is:starred".to_string()),
        None => {}
    }
    if let Some(ref after) = draft.after {
        let trimmed = trim_js(after);
        if !trimmed.is_empty() {
            let val = normalize_date_condition(trimmed).unwrap_or_else(|| trimmed.to_string());
            parts.push(format!("after:{}", format_quoted_value(&val, false)));
        }
    }
    if let Some(ref before) = draft.before {
        let trimmed = trim_js(before);
        if !trimmed.is_empty() {
            let val = normalize_date_condition(trimmed).unwrap_or_else(|| trimmed.to_string());
            parts.push(format!("before:{}", format_quoted_value(&val, false)));
        }
    }
    for v in &draft.filenames {
        push_op(&mut parts, "filename:", v);
    }
    for v in &draft.filetypes {
        let trimmed = trim_js(v);
        if !trimmed.is_empty() {
            let val = normalize_filetype_value(trimmed).unwrap_or_else(|| trimmed.to_string());
            parts.push(format!("filetype:{}", format_quoted_value(&val, false)));
        }
    }
    if let Some(ref larger) = draft.larger {
        let trimmed = trim_js(larger);
        if !trimmed.is_empty() {
            let val = parse_size_condition(trimmed)
                .map(|(c, _)| c)
                .unwrap_or_else(|| trimmed.to_string());
            parts.push(format!("larger:{}", format_quoted_value(&val, false)));
        }
    }
    if let Some(ref smaller) = draft.smaller {
        let trimmed = trim_js(smaller);
        if !trimmed.is_empty() {
            let val = parse_size_condition(trimmed)
                .map(|(c, _)| c)
                .unwrap_or_else(|| trimmed.to_string());
            parts.push(format!("smaller:{}", format_quoted_value(&val, false)));
        }
    }
    for kw in &draft.keywords {
        let trimmed = trim_js(kw);
        if trimmed.is_empty() {
            continue;
        }
        // Quote keywords that start with `-` or contain `:` / `：` so they always re-parse as literal terms.
        let force_quote = trimmed.starts_with('-')
            || trimmed.contains(':')
            || trimmed.contains('\u{FF1A}');
        parts.push(format_quoted_value(trimmed, force_quote));
    }
    for ex in &draft.exclude_terms {
        let trimmed = trim_js(ex);
        if trimmed.is_empty() {
            continue;
        }
        let force_quote = trimmed.contains(':') || trimmed.contains('\u{FF1A}');
        parts.push(format!("-{}", format_quoted_value(trimmed, force_quote)));
    }

    parts.join(" ")
}

/// Legacy plain FTS5 trigram MATCH compiler (kept compatible with existing unit/oracle callers).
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

/// Column-scoped FTS5 trigram MATCH compiler with code-variant expansion:
/// - Restricts literal phrase matching to the 6 content columns (`FTS5_CONTENT_COLUMNS`) so
///   literal substring queries never match inside `code_tokens` (preventing `PKG3` -> `|pkg30|`).
/// - For code-like terms (`QX042`, `QX-042`, `PKG3`, `PKG-3`, `"PKG 3"`, ...), expands to
///   `({content_cols} : "<term>" OR code_tokens : "|<canonical>|")` so all separator variants
///   match with exact code boundaries while preserving existing substring behavior.
pub fn compile_fts5_trigram_match_with_codes(terms: &[String]) -> String {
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
        if let Some(code) = parse_query_code_canonical(cleaned) {
            parts.push(format!(
                "({FTS5_CONTENT_COLUMNS} : \"{escaped}\" OR code_tokens : \"|{code}|\")"
            ));
        } else {
            parts.push(format!("{FTS5_CONTENT_COLUMNS} : \"{escaped}\""));
        }
    }
    parts.join(" AND ")
}

/// Strip HTML markup (including `<script>` and `<style>` blocks) and collapse whitespace
/// to produce clean, unescaped-HTML-free plain text for search excerpts.
pub fn html_to_plain_text(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(raw.len().min(4096));
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'<' {
            // Check for <script ...>...</script> or <style ...>...</style>
            let rest = &raw[i..];
            let lower_prefix: String = rest.chars().take(10).collect::<String>().to_ascii_lowercase();
            if lower_prefix.starts_with("<script") && is_tag_name_boundary(rest.as_bytes().get(7)) {
                if let Some(end_rel) = find_ascii_case_insensitive(rest, "</script>") {
                    i += end_rel + "</script>".len();
                    out.push(' ');
                    continue;
                } else {
                    break;
                }
            }
            if lower_prefix.starts_with("<style") && is_tag_name_boundary(rest.as_bytes().get(6)) {
                if let Some(end_rel) = find_ascii_case_insensitive(rest, "</style>") {
                    i += end_rel + "</style>".len();
                    out.push(' ');
                    continue;
                } else {
                    break;
                }
            }
            // Strip generic HTML tag `<...>` (only when it looks like a tag or comment)
            if rest.starts_with("<!--") {
                if let Some(end_rel) = rest.find("-->") {
                    i += end_rel + 3;
                    out.push(' ');
                    continue;
                } else {
                    break;
                }
            }
            let next_byte = bytes.get(i + 1).copied();
            if let Some(nb) = next_byte
                && (nb.is_ascii_alphabetic() || nb == b'/' || nb == b'!')
                && let Some(gt_rel) = rest.find('>')
            {
                i += gt_rel + 1;
                out.push(' ');
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
        i += ch.len_utf8();
    }

    // Decode common safe HTML entities (do NOT decode `&lt;`/`&gt;` into raw tags if they
    // could resemble markup, or decode standard punctuation entities safely into plain text).
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");

    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_tag_name_boundary(b: Option<&u8>) -> bool {
    match b {
        None => true,
        Some(c) => matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/'),
    }
}

fn find_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    for i in 0..=(h.len() - n.len()) {
        if h[i..i + n.len()]
            .iter()
            .zip(n.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return Some(i);
        }
    }
    None
}

/// Find the earliest char span `(start_char, end_char)` in `plain_text` matching any of `terms`
/// (either by case/fullwidth-insensitive substring or by bounded canonical code variant).
fn find_first_hit_char_span(plain_text: &str, terms: &[String]) -> Option<(usize, usize)> {
    if plain_text.is_empty() || terms.is_empty() {
        return None;
    }
    let orig_chars: Vec<char> = plain_text.chars().collect();
    // Build a normalized lowercase string along with a map from normalized byte offset -> orig char index.
    let mut norm = String::with_capacity(plain_text.len());
    let mut byte_to_char: Vec<(usize, usize)> = Vec::with_capacity(orig_chars.len() + 1);
    for (ci, &ch) in orig_chars.iter().enumerate() {
        let fw = normalize_fullwidth_char(ch);
        let mapped = if fw == '\u{3000}' { ' ' } else { fw };
        for lc in mapped.to_lowercase() {
            byte_to_char.push((norm.len(), ci));
            norm.push(lc);
        }
    }
    byte_to_char.push((norm.len(), orig_chars.len()));

    let byte_to_ci = |byte_pos: usize| -> usize {
        match byte_to_char.binary_search_by_key(&byte_pos, |&(b, _)| b) {
            Ok(idx) => byte_to_char[idx].1,
            Err(idx) => byte_to_char
                .get(idx)
                .map(|&(_, ci)| ci)
                .unwrap_or(orig_chars.len()),
        }
    };

    let mut best: Option<(usize, usize)> = None;
    let mut record = |span: (usize, usize)| {
        if best.is_none_or(|b| span.0 < b.0) {
            best = Some(span);
        }
    };

    for term in terms {
        let needle = normalize_fullwidth_alnum(trim_js(term)).to_lowercase();
        if needle.is_empty() {
            continue;
        }
        if let Some(pos) = norm.find(&needle) {
            let s = byte_to_ci(pos);
            let e = byte_to_ci(pos + needle.len());
            record((s, e));
        } else if let Some(canon) = parse_query_code_canonical(&needle)
            && let Some(span) = find_canonical_code_char_span(&orig_chars, &canon)
        {
            record(span);
        }
    }
    best
}

fn find_canonical_code_char_span(orig_chars: &[char], target_canon: &str) -> Option<(usize, usize)> {
    let chars: Vec<char> = orig_chars
        .iter()
        .map(|&c| {
            let n = normalize_fullwidth_char(c);
            if n == '\u{3000}' {
                ' '
            } else if n.is_ascii_uppercase() {
                n.to_ascii_lowercase()
            } else {
                n
            }
        })
        .collect();
    let n = chars.len();
    let mut i = 0;
    while i < n {
        if !chars[i].is_ascii_lowercase() {
            i += 1;
            continue;
        }
        if i > 0 && chars[i - 1].is_ascii_alphanumeric() {
            while i < n && chars[i].is_ascii_alphanumeric() {
                i += 1;
            }
            continue;
        }
        let letter_start = i;
        while i < n && chars[i].is_ascii_lowercase() {
            i += 1;
        }
        let letter_len = i - letter_start;
        if !(1..=12).contains(&letter_len) {
            continue;
        }
        let mut j = i;
        if j < n && matches!(chars[j], '-' | '_' | ' ') {
            j += 1;
        }
        let digit_start = j;
        while j < n && chars[j].is_ascii_digit() {
            j += 1;
        }
        let digit_len = j - digit_start;
        if !(1..=8).contains(&digit_len) || (j < n && chars[j].is_ascii_alphanumeric()) {
            continue;
        }
        let mut canon = String::with_capacity(letter_len + digit_len);
        for &c in &chars[letter_start..letter_start + letter_len] {
            canon.push(c);
        }
        for &c in &chars[digit_start..digit_start + digit_len] {
            canon.push(c);
        }
        if canon == target_canon {
            return Some((letter_start, j));
        }
        i = j;
    }
    None
}

fn slice_excerpt_window(plain_text: &str, hit_start: usize, hit_end: usize) -> String {
    let chars: Vec<char> = plain_text.chars().collect();
    let total = chars.len();
    if total == 0 {
        return String::new();
    }
    const LEAD_CHARS: usize = 12;
    const TRAIL_CHARS: usize = 100;

    let mut start = hit_start.saturating_sub(LEAD_CHARS);
    let mut end = (hit_end + TRAIL_CHARS).min(total);

    // Snap gently to whitespace within 6 chars so ASCII words aren't chopped mid-word.
    if start > 0 {
        let search_limit = (start + 6).min(hit_start);
        if let Some(ws_pos) = (start..search_limit).find(|&idx| chars[idx].is_whitespace()) {
            start = (ws_pos + 1).min(hit_start);
        }
    }
    if end < total {
        let search_floor = end.saturating_sub(12).max(hit_end);
        if let Some(ws_pos) = (search_floor..end).rev().find(|&idx| chars[idx].is_whitespace()) {
            end = ws_pos;
        }
    }

    let core: String = chars[start..end].iter().collect();
    let core = core.trim();
    let mut out = String::with_capacity(core.len() + 6);
    if start > 0 {
        out.push('…');
    }
    out.push_str(core);
    if end < total {
        out.push('…');
    }
    out
}

fn field_matches_any(haystack: &str, needles: &[String], check_codes: bool) -> bool {
    if haystack.is_empty() || needles.is_empty() {
        return false;
    }
    let hay_norm = normalize_fullwidth_alnum(haystack).to_lowercase();
    for raw in needles {
        let needle = normalize_fullwidth_alnum(trim_js(raw)).to_lowercase();
        if needle.is_empty() {
            continue;
        }
        if hay_norm.contains(&needle) {
            return true;
        }
        if check_codes
            && let Some(canon) = parse_query_code_canonical(&needle)
            && text_contains_canonical_code(haystack, &canon)
        {
            return true;
        }
    }
    false
}

/// Inputs required to build a [`SearchMatchContext`] for a single matched message.
pub struct MatchContextInput<'a> {
    pub message_id: &'a str,
    pub subject: &'a str,
    pub from_name: Option<&'a str>,
    pub from_addr: &'a str,
    pub to_addrs: &'a str,
    pub cc_addrs: &'a str,
    pub snippet: &'a str,
    pub text_body: &'a str,
    pub html_body: Option<&'a str>,
    pub attachment_names: &'a [String],
}

/// Compute plain-text hit excerpt and match location for a single result row on the current page.
pub fn build_search_match_context(
    query: &SearchQuery,
    input: &MatchContextInput<'_>,
) -> Option<SearchMatchContext> {
    if !query.has_text_match_criteria() {
        return None;
    }

    let mut general_terms: Vec<String> = Vec::with_capacity(query.fts_terms.len() + query.short_terms.len());
    general_terms.extend(query.fts_terms.iter().cloned());
    general_terms.extend(query.short_terms.iter().cloned());

    let plain_body = if !input.text_body.trim().is_empty() {
        html_to_plain_text(input.text_body)
    } else if let Some(html) = input.html_body {
        html_to_plain_text(html)
    } else {
        String::new()
    };

    let mut matched_fields = Vec::new();
    let body_hit = find_first_hit_char_span(&plain_body, &general_terms);
    if body_hit.is_some() {
        matched_fields.push(SearchMatchField::Body);
    }

    let subject_hit = field_matches_any(input.subject, &general_terms, true)
        || field_matches_any(input.subject, &query.subject, true);
    if subject_hit {
        matched_fields.push(SearchMatchField::Subject);
    }

    let from_combined = match input.from_name {
        Some(n) if !n.trim().is_empty() => format!("{n} {}", input.from_addr),
        _ => input.from_addr.to_string(),
    };
    let from_hit = field_matches_any(&from_combined, &general_terms, false)
        || field_matches_any(&from_combined, &query.from, false);
    if from_hit {
        matched_fields.push(SearchMatchField::From);
    }

    let to_hit = field_matches_any(input.to_addrs, &general_terms, false)
        || field_matches_any(input.to_addrs, &query.to, false);
    if to_hit {
        matched_fields.push(SearchMatchField::To);
    }

    let cc_hit = field_matches_any(input.cc_addrs, &general_terms, false)
        || field_matches_any(input.cc_addrs, &query.cc, false);
    if cc_hit {
        matched_fields.push(SearchMatchField::Cc);
    }

    let att_joined = input.attachment_names.join(" ");
    let att_hit = field_matches_any(&att_joined, &general_terms, true)
        || field_matches_any(&att_joined, &query.filenames, true)
        || (!query.filetypes.is_empty() && !input.attachment_names.is_empty());
    if att_hit {
        matched_fields.push(SearchMatchField::Attachment);
    }

    if let Some((start, end)) = body_hit {
        let excerpt = slice_excerpt_window(&plain_body, start, end);
        return Some(SearchMatchContext {
            matched_field: SearchMatchField::Body,
            excerpt,
            matched_fields,
            matched_message_id: input.message_id.to_string(),
        });
    }

    // Metadata-only hit: pick highest-priority matched metadata field and fallback to clean snippet.
    let primary = if subject_hit {
        SearchMatchField::Subject
    } else if att_hit {
        SearchMatchField::Attachment
    } else if from_hit {
        SearchMatchField::From
    } else if cc_hit {
        SearchMatchField::Cc
    } else if to_hit {
        SearchMatchField::To
    } else {
        return None;
    };

    let fallback = {
        let s = html_to_plain_text(input.snippet);
        if !s.is_empty() {
            s
        } else {
            plain_body.chars().take(140).collect()
        }
    };

    Some(SearchMatchContext {
        matched_field: primary,
        excerpt: fallback,
        matched_fields,
        matched_message_id: input.message_id.to_string(),
    })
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

            let fts_code_expr = compile_fts5_trigram_match_with_codes(&parsed.fts_terms);
            prop_assert_eq!(fts_code_expr.matches('"').count() % 2, 0);
            prop_assert!(!fts_code_expr.chars().any(|c| (c as u32) <= 0x1f));
        }

        #[test]
        fn prop_filter_draft_round_trip(
            subj in "[A-Za-z0-9 :\"\\\\_-]{1,24}",
            kw in "[A-Za-z0-9 :\"\\\\_-]{1,24}",
            ex in "[A-Za-z0-9 :\"\\\\_-]{1,24}",
            fname in "[A-Za-z0-9 .\"_-]{1,24}",
        ) {
            let clean = |s: String| -> Option<String> {
                let t = trim_js(&s);
                if t.is_empty() { None } else { Some(normalize_fullwidth_alnum(t)) }
            };
            let mut draft = SearchFilterDraft {
                from: vec!["alice@example.com".into()],
                cc: vec!["carol@example.com".into()],
                after: Some("7d".into()),
                before: Some("2026-12-08".into()),
                is_unread: Some(true),
                is_starred: Some(true),
                has_attachment: Some(true),
                filetypes: vec!["pdf".into()],
                larger: Some("5M".into()),
                smaller: Some("50M".into()),
                ..Default::default()
            };
            if let Some(s) = clean(subj) { draft.subject.push(s); }
            if let Some(k) = clean(kw) { draft.keywords.push(k); }
            if let Some(e) = clean(ex) { draft.exclude_terms.push(e); }
            if let Some(f) = clean(fname) { draft.filenames.push(f); }

            let formatted = format_search_query(&draft);
            let parsed = parse_search_query(&formatted);
            prop_assert!(parsed.warnings.is_empty(), "unexpected warnings for `{formatted}`: {:?}", parsed.warnings);
            prop_assert!(!parsed.has_blocking_error);
            prop_assert_eq!(parsed.to_filter_draft(), draft);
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

    #[test]
    fn parses_flexible_dates_relative_dates_chinese_colon_and_fullwidth() {
        let q = parse_search_query("from：Alan after:2026/12/8 before:2026-12-08 ＰＫＧ-3");
        assert!(q.warnings.is_empty());
        assert!(!q.has_blocking_error);
        assert_eq!(q.from, vec!["alan"]);
        assert_eq!(q.after.as_deref(), Some("2026-12-08"));
        assert_eq!(q.before.as_deref(), Some("2026-12-08"));
        assert_eq!(q.fts_terms, vec!["PKG-3"]);

        let rel = parse_search_query("after:7d before:2w");
        assert!(rel.warnings.is_empty());
        assert_eq!(rel.after.as_deref(), Some("7d"));
        assert_eq!(rel.before.as_deref(), Some("2w"));

        let rel_my = parse_search_query("after：3M before：1Y");
        assert!(rel_my.warnings.is_empty());
        assert_eq!(rel_my.after.as_deref(), Some("3m"));
        assert_eq!(rel_my.before.as_deref(), Some("1y"));

        // Leap year & calendar bounds
        assert_eq!(normalize_date_condition("2024/2/29").as_deref(), Some("2024-02-29"));
        assert_eq!(normalize_date_condition("2026-02-29"), None);
        assert_eq!(normalize_date_condition("2026-13-40"), None);
        assert_eq!(normalize_date_condition("2026-04-31"), None);
        assert_eq!(normalize_date_condition("0d"), None);
    }

    #[test]
    fn emits_structured_warnings_without_false_positives_on_normal_colons() {
        // Normal colon-containing text must NOT warn
        let normal = parse_search_query(
            "RE:Budget Fwd:Plan 10:30 https://example.com/a:b mailto:alice@test.com C:\\Users\\docs std::vec Note: 注意：事项",
        );
        assert!(normal.warnings.is_empty(), "false warnings: {:?}", normal.warnings);
        assert!(!normal.has_blocking_error);

        // Invalid date & size values -> InvalidValue + fail-closed
        let bad = parse_search_query("invoice after:2026-13-40 larger:abc -folder:INBOX");
        assert!(bad.has_blocking_error);
        assert_eq!(bad.warnings.len(), 3);
        assert_eq!(bad.warnings[0].kind, SearchWarningKind::InvalidValue);
        assert_eq!(bad.warnings[0].operator.as_deref(), Some("after"));
        assert_eq!(bad.warnings[0].raw, "after:2026-13-40");
        assert_eq!(bad.warnings[1].kind, SearchWarningKind::InvalidValue);
        assert_eq!(bad.warnings[1].operator.as_deref(), Some("larger"));
        assert_eq!(bad.warnings[2].kind, SearchWarningKind::UnsupportedNegation);
        assert_eq!(bad.warnings[2].operator.as_deref(), Some("folder"));

        // Unsupported operator -> UnsupportedOperator
        let unsup = parse_search_query("bcc:carol@test.com size:5M category：work");
        assert_eq!(unsup.warnings.len(), 3);
        assert!(unsup.warnings.iter().all(|w| w.kind == SearchWarningKind::UnsupportedOperator));
        assert!(!unsup.has_blocking_error);

        // Negated unsupported operator must fail closed
        let neg_unsup = parse_search_query("invoice -bcc:carol@test.com");
        assert!(neg_unsup.has_blocking_error);
        assert_eq!(neg_unsup.warnings.len(), 1);
        assert_eq!(neg_unsup.warnings[0].kind, SearchWarningKind::UnsupportedOperator);
    }

    #[test]
    fn extracts_codes_with_strict_alphanumeric_boundaries() {
        assert_eq!(extract_canonical_codes("QX042"), vec!["qx042"]);
        assert_eq!(extract_canonical_codes("QX-042"), vec!["qx042"]);
        assert_eq!(extract_canonical_codes("QX 042"), vec!["qx042"]);
        assert_eq!(extract_canonical_codes("请核对PKG-3图纸"), vec!["pkg3"]);
        assert_eq!(extract_canonical_codes("ＰＫＧ－３"), vec!["pkg3"]);
        assert_eq!(extract_canonical_codes("PKG-30"), vec!["pkg30"]);
        assert!(!text_contains_canonical_code("PKG-30", "pkg3"));
        assert!(!text_contains_canonical_code("PKG-3A", "pkg3"));
        assert!(!text_contains_canonical_code("XPKG-3", "pkg3"));
        assert!(extract_canonical_codes("H2O 2026-12-08 10:30 invoice").is_empty());

        let expr = compile_fts5_trigram_match_with_codes(&["PKG3".into(), "invoice".into()]);
        assert!(expr.contains("code_tokens : \"|pkg3|\""));
        assert!(expr.contains(FTS5_CONTENT_COLUMNS));
        assert!(!expr.contains("code_tokens : \"|invoice|\""));
    }

    #[test]
    fn parses_filename_filetype_and_size_operators() {
        let q = parse_search_query(
            "filename:\"项目 报价.pdf\" filename：Datasheet filetype:图片 filetype:.dwg larger:1.5M smaller:500K",
        );
        assert!(q.warnings.is_empty());
        assert!(!q.has_blocking_error);
        assert_eq!(q.filenames, vec!["项目 报价.pdf", "Datasheet"]);
        assert_eq!(q.filetypes, vec!["image", "dwg"]);
        assert_eq!(q.larger.as_deref(), Some("1.5M"));
        assert_eq!(q.larger_bytes, Some(1_572_864));
        assert_eq!(q.smaller.as_deref(), Some("500K"));
        assert_eq!(q.smaller_bytes, Some(512_000));
    }

    #[test]
    fn filter_draft_round_trips_spaces_quotes_colons_and_chinese() {
        let draft = SearchFilterDraft {
            from: vec!["alice@test.com".into()],
            exclude_from: vec!["spam@test.com".into()],
            to: vec!["bob@test.com".into()],
            cc: vec!["carol@test.com".into()],
            subject: vec!["Q3 \"Final\": 财务 报表".into()],
            keywords: vec!["RE: 10:30".into(), "-literal".into(), "发票".into(), "5\" valve".into()],
            exclude_terms: vec!["草稿:旧版".into()],
            after: Some("7d".into()),
            before: Some("2026-12-08".into()),
            folder: Some("项目 文件夹".into()),
            label: Some("紧急:高".into()),
            is_unread: Some(true),
            is_starred: Some(false),
            has_attachment: Some(true),
            filenames: vec!["Datasheet \"Rev A\".pdf".into()],
            filetypes: vec!["pdf".into(), "excel".into()],
            larger: Some("1M".into()),
            smaller: Some("20M".into()),
        };
        let query_str = format_search_query(&draft);
        let parsed = parse_search_query(&query_str);
        assert!(parsed.warnings.is_empty(), "query=`{query_str}`, warnings={:?}", parsed.warnings);
        assert!(!parsed.has_blocking_error);
        assert_eq!(parsed.to_filter_draft(), draft);
    }

    #[test]
    fn builds_plain_text_match_excerpt_and_metadata_fallback() {
        let q = parse_search_query("QX042");
        let ctx = build_search_match_context(
            &q,
            &MatchContextInput {
                message_id: "m1",
                subject: "Spec",
                from_name: Some("Alice"),
                from_addr: "alice@test.com",
                to_addrs: "bob@test.com",
                cc_addrs: "",
                snippet: "orig snippet",
                text_body: "",
                html_body: Some(
                    "<div><style>.x{color:red}</style><script>alert(1)</script><p>Please inspect <b>QX-042</b> valve today.</p></div>",
                ),
                attachment_names: &[],
            },
        )
        .expect("should produce body match context");
        assert_eq!(ctx.matched_field, SearchMatchField::Body);
        assert!(ctx.excerpt.contains("QX-042"));
        assert!(!ctx.excerpt.contains('<'));
        assert!(!ctx.excerpt.contains("alert(1)"));
        assert!(!ctx.excerpt.contains("color:red"));

        // CC-only hit falls back to snippet and reports Cc
        let q_cc = parse_search_query("Carol");
        let ctx_cc = build_search_match_context(
            &q_cc,
            &MatchContextInput {
                message_id: "m2",
                subject: "Kickoff",
                from_name: Some("Alan"),
                from_addr: "alan@test.com",
                to_addrs: "bob@test.com",
                cc_addrs: "Carol Wang <carol@test.com>",
                snippet: "Plain summary",
                text_body: "Meeting starts at 10am.",
                html_body: None,
                attachment_names: &[],
            },
        )
        .expect("cc match context");
        assert_eq!(ctx_cc.matched_field, SearchMatchField::Cc);
        assert_eq!(ctx_cc.excerpt, "Plain summary");
        assert_eq!(ctx_cc.matched_fields, vec![SearchMatchField::Cc]);
    }
}
