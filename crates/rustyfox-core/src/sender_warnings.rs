//! Offline incoming & outgoing email security warnings.
//!
//! Pure, deterministic heuristics with zero network calls:
//! - Incoming: explicit server DMARC fail, lookalike sender domains (1-edit or
//!   homoglyph/punycode against known contacts/accounts), display-name email
//!   spoofing, Reply-To mismatch, and per-link display-vs-href host mismatch.
//! - Outgoing: lookalike recipient address/domain, and bulk external recipients
//!   across multiple external domains mutually visible in To/Cc.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::model::SenderAuthStatus;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WarningSeverity {
    Info,
    Warn,
    Danger,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MessageWarningKind {
    AuthFailed,
    LookalikeSenderDomain,
    DisplayNameSpoof,
    ReplyToMismatch,
}

#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct MessageWarning {
    pub kind: MessageWarningKind,
    pub severity: WarningSeverity,
    pub subject_value: String,
    pub reference_value: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum OutgoingWarningKind {
    LookalikeRecipient,
    MultipleExternalDomains,
}

#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
pub struct OutgoingWarning {
    pub kind: OutgoingWarningKind,
    pub severity: WarningSeverity,
    pub affected_addresses: Vec<String>,
    pub reference_value: Option<String>,
    pub external_domain_count: Option<u32>,
}

/// Common public/consumer email providers excluded from lookalike-domain matching
/// and from triggering enterprise multi-external-domain warnings.
const PUBLIC_EMAIL_PROVIDERS: &[&str] = &[
    "qq.com",
    "vip.qq.com",
    "foxmail.com",
    "163.com",
    "vip.163.com",
    "126.com",
    "vip.126.com",
    "yeah.net",
    "188.com",
    "sina.com",
    "sina.cn",
    "vip.sina.com",
    "sohu.com",
    "aliyun.com",
    "139.com",
    "189.cn",
    "21cn.com",
    "wo.cn",
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "yahoo.co.jp",
    "yahoo.co.uk",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "gmx.com",
    "gmx.de",
    "gmx.net",
    "web.de",
    "zoho.com",
    "fastmail.com",
    "yandex.ru",
    "yandex.com",
    "mail.ru",
    "naver.com",
    "daum.net",
    "hanmail.net",
    "aol.com",
];

/// Common two-level public suffixes so `corp.co.uk` extracts `corp.co.uk` rather than `co.uk`.
const TWO_LEVEL_TLDS: &[&str] = &[
    "co.uk", "org.uk", "ac.uk", "gov.uk", "com.cn", "net.cn", "org.cn", "gov.cn", "edu.cn",
    "com.hk", "com.tw", "com.sg", "com.au", "co.jp", "ne.jp", "or.jp", "co.kr", "com.br",
    "com.mx", "com.sa", "co.in", "com.tr", "co.za", "co.nz",
];

/// Extract a lowercase bare `local@domain` email address from a raw address or `Name <addr>` header.
pub fn extract_bare_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let (Some(lt), Some(gt)) = (trimmed.rfind('<'), trimmed.rfind('>'))
        && lt < gt
    {
        trimmed[lt + 1..gt].trim()
    } else {
        trimmed.trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ' ' | '\t'))
    };
    let (local, domain) = candidate.split_once('@')?;
    let local = local.trim();
    let domain = domain.trim().trim_end_matches('.');
    if local.is_empty()
        || domain.is_empty()
        || !domain.contains('.')
        || local.chars().any(char::is_whitespace)
        || domain.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some(format!(
        "{}@{}",
        local.to_lowercase(),
        domain.to_lowercase()
    ))
}

/// Extract the lowercase domain portion of an email address.
pub fn extract_email_domain(raw: &str) -> Option<String> {
    let bare = extract_bare_email(raw)?;
    bare.split_once('@').map(|(_, d)| d.to_string())
}

/// Reduce a host like `mail.finance.corp.com` to its registrable domain (`corp.com`).
pub fn registrable_domain(host: &str) -> String {
    let clean = host
        .trim()
        .trim_end_matches('.')
        .to_lowercase();
    let labels: Vec<&str> = clean.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() <= 2 {
        return labels.join(".");
    }
    let last_two = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
    if TWO_LEVEL_TLDS.contains(&last_two.as_str()) && labels.len() >= 3 {
        format!("{}.{last_two}", labels[labels.len() - 3])
    } else {
        last_two
    }
}

/// Base label of a registrable domain (e.g. `corp` for `corp.com` or `corp.co.uk`).
fn domain_base_label(reg_domain: &str) -> &str {
    reg_domain.split('.').next().unwrap_or(reg_domain)
}

/// Suffix of a registrable domain (e.g. `com` for `corp.com`, `co.uk` for `corp.co.uk`).
fn domain_suffix(reg_domain: &str) -> &str {
    reg_domain.split_once('.').map(|(_, s)| s).unwrap_or("")
}

pub fn is_public_email_domain(domain: &str) -> bool {
    let lower = domain.trim().trim_end_matches('.').to_lowercase();
    let reg = registrable_domain(&lower);
    PUBLIC_EMAIL_PROVIDERS.contains(&lower.as_str())
        || PUBLIC_EMAIL_PROVIDERS.contains(&reg.as_str())
}

/// Decode a single `xn--` Punycode label per RFC 3492 so IDN homoglyphs can be compared.
fn decode_punycode_label(label: &str) -> Option<String> {
    let encoded = label.strip_prefix("xn--")?;
    let mut output: Vec<char> = Vec::new();
    let (basic_part, rest) = match encoded.rfind('-') {
        Some(idx) => (&encoded[..idx], &encoded[idx + 1..]),
        None => ("", encoded),
    };
    for c in basic_part.chars() {
        if !c.is_ascii() {
            return None;
        }
        output.push(c);
    }

    let mut n: u32 = 128;
    let mut i: u32 = 0;
    let mut bias: u32 = 72;
    let bytes = rest.as_bytes();
    let mut idx = 0usize;

    while idx < bytes.len() {
        let oldi = i;
        let mut w: u32 = 1;
        let mut k: u32 = 36;
        loop {
            if idx >= bytes.len() {
                return None;
            }
            let b = bytes[idx];
            idx += 1;
            let digit: u32 = match b {
                b'a'..=b'z' => u32::from(b - b'a'),
                b'A'..=b'Z' => u32::from(b - b'A'),
                b'0'..=b'9' => u32::from(b - b'0') + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias {
                1
            } else if k >= bias + 26 {
                26
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            w = w.checked_mul(36 - t)?;
            k += 36;
        }
        let out_len = (output.len() as u32).checked_add(1)?;
        // adapt
        let mut delta = if oldi == 0 { (i - oldi) / 700 } else { (i - oldi) / 2 };
        delta += delta / out_len;
        let mut ak = 0u32;
        while delta > ((36 - 1) * 26) / 2 {
            delta /= 36 - 1;
            ak += 36;
        }
        bias = ak + ((36 - 1 + 1) * delta) / (delta + 38);

        n = n.checked_add(i / out_len)?;
        i %= out_len;
        let ch = char::from_u32(n)?;
        if output.len() >= 128 {
            return None;
        }
        output.insert(i as usize, ch);
        i += 1;
    }

    Some(output.into_iter().collect())
}

fn decode_domain_unicode(domain: &str) -> String {
    domain
        .split('.')
        .map(|lbl| {
            let lower = lbl.to_lowercase();
            if lower.starts_with("xn--") {
                decode_punycode_label(&lower).unwrap_or(lower)
            } else {
                lower
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// Map common Unicode homoglyphs & visual confusables to an ASCII skeleton.
fn confusable_skeleton(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        let mapped = match lower {
            // Cyrillic / Greek / Latin homoglyphs
            'а' | 'α' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'в' | 'β' => 'b',
            'с' | 'ϲ' | 'ç' => 'c',
            'ԁ' | 'ɗ' => 'd',
            'е' | 'ε' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'ɡ' => 'g',
            'һ' | 'հ' => 'h',
            'і' | 'ї' | 'ι' | 'í' | 'ì' | 'î' | 'ï' | '1' | 'l' | '|' => 'i',
            'ј' => 'j',
            'к' | 'κ' => 'k',
            'м' => 'm',
            'п' | 'ո' => 'n',
            'о' | 'ο' | 'σ' | '0' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'р' | 'ρ' => 'p',
            'ѕ' | '5' => 's',
            'т' | 'τ' => 't',
            'у' | 'υ' | 'γ' => 'y',
            'ν' => 'v',
            'ѡ' | 'ω' => 'w',
            'х' | 'χ' => 'x',
            other => other,
        };
        out.push(mapped);
    }
    // Multi-character visual confusables (e.g. `rn` -> `m`, `vv` -> `w`)
    out.replace("rn", "m").replace("vv", "w")
}

/// Damerau-Levenshtein distance (counts single transposition as distance 1).
fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let m = av.len();
    let n = bv.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    if m.abs_diff(n) > 2 {
        return m.abs_diff(n);
    }
    let mut d = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(av[i - 1] != bv[j - 1]);
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && av[i - 1] == bv[j - 2] && av[i - 2] == bv[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[m][n]
}

fn find_lookalike_domain(candidate_domain: &str, known_reg_domains: &HashSet<String>) -> Option<String> {
    let cand_reg = registrable_domain(candidate_domain);
    if cand_reg.is_empty() || is_public_email_domain(&cand_reg) {
        return None;
    }
    if known_reg_domains.contains(&cand_reg) {
        return None;
    }
    let cand_decoded = decode_domain_unicode(&cand_reg);
    let cand_base = domain_base_label(&cand_decoded);
    let cand_suffix = domain_suffix(&cand_decoded);
    if cand_base.chars().count() < 5 {
        return None;
    }
    let cand_skel = confusable_skeleton(cand_base);

    let mut matches: Vec<String> = Vec::new();
    for known in known_reg_domains {
        let known_decoded = decode_domain_unicode(known);
        let known_base = domain_base_label(&known_decoded);
        let known_suffix = domain_suffix(&known_decoded);
        if known_base.chars().count() < 5 {
            continue;
        }
        // Only compare domains under the same suffix (prevents unrelated cross-TLD noise).
        if known_suffix != cand_suffix {
            continue;
        }
        let known_skel = confusable_skeleton(known_base);
        let is_homoglyph = cand_skel == known_skel && cand_decoded != known_decoded;
        let is_punycode_homoglyph =
            cand_reg.contains("xn--") && (cand_skel == known_skel || damerau_levenshtein(&cand_skel, &known_skel) == 1);
        let is_one_edit = damerau_levenshtein(cand_base, known_base) == 1;
        if is_homoglyph || is_punycode_homoglyph || is_one_edit {
            matches.push(known.clone());
        }
    }
    matches.sort();
    matches.into_iter().next()
}

fn build_known_domains(known_contact_emails: &[String], own_account_emails: &[String]) -> HashSet<String> {
    let mut set = HashSet::new();
    for raw in known_contact_emails.iter().chain(own_account_emails.iter()) {
        if let Some(d) = extract_email_domain(raw) {
            let reg = registrable_domain(&d);
            if !reg.is_empty() && !is_public_email_domain(&reg) && domain_base_label(&reg).chars().count() >= 5 {
                set.insert(reg);
            }
        }
    }
    set
}

fn has_display_name_email_spoof(from_name: Option<&str>, from_bare: &str) -> Option<String> {
    let name = from_name?.trim();
    if !name.contains('@') {
        return None;
    }
    // Check if the display name contains a token looking like an email address different from `from_bare`.
    for token in name.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | ',' | ';' | '"' | '\'')) {
        if let Some(embedded) = extract_bare_email(token)
            && embedded != from_bare
        {
            return Some(embedded);
        }
    }
    None
}

/// Evaluate incoming security warnings for a single message.
pub fn evaluate_incoming_warnings(
    from_name: Option<&str>,
    from_addr: &str,
    reply_to: Option<&str>,
    sender_auth: SenderAuthStatus,
    known_contact_emails: &[String],
    own_account_emails: &[String],
) -> Vec<MessageWarning> {
    let mut warnings = Vec::new();
    let from_bare = extract_bare_email(from_addr).unwrap_or_else(|| from_addr.trim().to_lowercase());

    if sender_auth == SenderAuthStatus::Fail {
        warnings.push(MessageWarning {
            kind: MessageWarningKind::AuthFailed,
            severity: WarningSeverity::Danger,
            subject_value: from_bare.clone(),
            reference_value: None,
        });
    }

    if let Some(domain) = extract_email_domain(&from_bare) {
        let known_domains = build_known_domains(known_contact_emails, own_account_emails);
        if let Some(similar) = find_lookalike_domain(&domain, &known_domains) {
            warnings.push(MessageWarning {
                kind: MessageWarningKind::LookalikeSenderDomain,
                severity: WarningSeverity::Danger,
                subject_value: registrable_domain(&domain),
                reference_value: Some(similar),
            });
        }
    }

    if let Some(spoofed_in_name) = has_display_name_email_spoof(from_name, &from_bare) {
        warnings.push(MessageWarning {
            kind: MessageWarningKind::DisplayNameSpoof,
            severity: WarningSeverity::Warn,
            subject_value: spoofed_in_name,
            reference_value: Some(from_bare.clone()),
        });
    }

    if let Some(rt_raw) = reply_to {
        for part in rt_raw.split(',') {
            if let Some(rt_bare) = extract_bare_email(part)
                && !from_bare.is_empty()
                && rt_bare != from_bare
            {
                warnings.push(MessageWarning {
                    kind: MessageWarningKind::ReplyToMismatch,
                    severity: WarningSeverity::Info,
                    subject_value: rt_bare,
                    reference_value: Some(from_bare.clone()),
                });
                break;
            }
        }
    }

    warnings
}

/// Extract a URL host if `text` explicitly presents itself as a URL or domain name.
fn extract_explicit_host_from_link_text(link_text: &str) -> Option<String> {
    let trimmed = link_text.trim().trim_matches(|c: char| matches!(c, '<' | '>' | '[' | ']' | '(' | ')' | '"' | '\''));
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.contains(char::is_whitespace) {
        return None;
    }
    let without_scheme = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else if trimmed.to_ascii_lowercase().starts_with("www.") {
        trimmed
    } else {
        // Bare domain like `bank.example.com/login` (must not contain `@`)
        if trimmed.contains('@') {
            return None;
        }
        let host_part = trimmed.split(['/', '?', '#']).next().unwrap_or("");
        let labels: Vec<&str> = host_part.split('.').collect();
        if labels.len() < 2 {
            return None;
        }
        let tld = labels.last().copied().unwrap_or("");
        if tld.len() < 2
            || tld.len() > 10
            || !tld.chars().all(|c| c.is_ascii_alphabetic())
            || !labels
                .iter()
                .all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        {
            return None;
        }
        trimmed
    };

    let authority = without_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next().unwrap_or("").trim_end_matches('.').to_lowercase();
    if host.is_empty() || !host.contains('.') {
        None
    } else {
        Some(host)
    }
}

fn extract_host_from_href(href: &str) -> Option<String> {
    let trimmed = href.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_port.split(':').next()?.trim_end_matches('.').to_lowercase();
    if host.is_empty() || !host.contains('.') {
        None
    } else {
        Some(host)
    }
}

/// Returns `Some((displayed_host, actual_host))` when anchor text explicitly
/// displays a URL/domain pointing to a different registrable host than `href`.
pub fn detect_link_domain_mismatch(link_text: &str, href: &str) -> Option<(String, String)> {
    let shown = extract_explicit_host_from_link_text(link_text)?;
    let actual = extract_host_from_href(href)?;
    if shown == actual {
        return None;
    }
    if registrable_domain(&shown) == registrable_domain(&actual) {
        return None;
    }
    Some((shown, actual))
}

/// Evaluate outgoing recipient security warnings prior to send.
pub fn evaluate_outgoing_warnings(
    to_addrs: &[String],
    cc_addrs: &[String],
    bcc_addrs: &[String],
    known_contact_emails: &[String],
    own_account_emails: &[String],
    original_visible_recipients: &[String],
) -> Vec<OutgoingWarning> {
    let mut warnings = Vec::new();

    let known_domains = build_known_domains(known_contact_emails, own_account_emails);
    let known_bare_emails: HashSet<String> = known_contact_emails
        .iter()
        .chain(own_account_emails.iter())
        .filter_map(|e| extract_bare_email(e))
        .collect();

    let all_recipients: Vec<String> = to_addrs
        .iter()
        .chain(cc_addrs.iter())
        .chain(bcc_addrs.iter())
        .filter_map(|r| extract_bare_email(r))
        .collect();

    let mut seen_lookalike: HashSet<String> = HashSet::new();
    for addr in &all_recipients {
        if known_bare_emails.contains(addr) || !seen_lookalike.insert(addr.clone()) {
            continue;
        }
        let Some((local, domain)) = addr.split_once('@') else {
            continue;
        };
        if let Some(similar_domain) = find_lookalike_domain(domain, &known_domains) {
            warnings.push(OutgoingWarning {
                kind: OutgoingWarningKind::LookalikeRecipient,
                severity: WarningSeverity::Danger,
                affected_addresses: vec![addr.clone()],
                reference_value: Some(similar_domain),
                external_domain_count: None,
            });
            continue;
        }
        // Same-domain 1-edit local-part typo check against known contacts (length >= 5)
        if local.chars().count() >= 5 {
            let mut best_match: Option<String> = None;
            for known in &known_bare_emails {
                if let Some((k_local, k_domain)) = known.split_once('@')
                    && k_domain == domain
                    && k_local.chars().count() >= 5
                    && damerau_levenshtein(local, k_local) == 1
                {
                    best_match = Some(known.clone());
                    break;
                }
            }
            if let Some(known_ref) = best_match {
                warnings.push(OutgoingWarning {
                    kind: OutgoingWarningKind::LookalikeRecipient,
                    severity: WarningSeverity::Danger,
                    affected_addresses: vec![addr.clone()],
                    reference_value: Some(known_ref),
                    external_domain_count: None,
                });
            }
        }
    }

    // Rule 2: >= 5 external recipients across >= 2 external domains mutually visible in To/Cc.
    // Skip when user only has public email accounts.
    let own_domains: HashSet<String> = own_account_emails
        .iter()
        .filter_map(|e| extract_email_domain(e))
        .map(|d| registrable_domain(&d))
        .collect();
    let has_non_public_own_account = own_domains.iter().any(|d| !is_public_email_domain(d));
    if has_non_public_own_account {
        let orig_visible: HashSet<String> = original_visible_recipients
            .iter()
            .filter_map(|e| extract_bare_email(e))
            .collect();

        let mut external_visible: Vec<String> = Vec::new();
        let mut seen_ext: HashSet<String> = HashSet::new();
        let mut ext_domains: HashSet<String> = HashSet::new();

        for raw in to_addrs.iter().chain(cc_addrs.iter()) {
            let Some(bare) = extract_bare_email(raw) else {
                continue;
            };
            if orig_visible.contains(&bare) || !seen_ext.insert(bare.clone()) {
                continue;
            }
            if let Some(d) = extract_email_domain(&bare) {
                let reg = registrable_domain(&d);
                if !own_domains.contains(&reg) {
                    ext_domains.insert(reg);
                    external_visible.push(bare);
                }
            }
        }

        if external_visible.len() >= 5 && ext_domains.len() >= 2 {
            warnings.push(OutgoingWarning {
                kind: OutgoingWarningKind::MultipleExternalDomains,
                severity: WarningSeverity::Warn,
                affected_addresses: external_visible,
                reference_value: None,
                external_domain_count: Some(ext_domains.len() as u32),
            });
        }
    }

    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_detects_auth_fail_homoglyph_punycode_one_edit_spoof_and_reply_to() {
        let contacts = vec![
            "billing@acme-corp.com".to_string(),
            "ceo@contoso.com".to_string(),
            "short@abc.com".to_string(),
            "friend@gmail.com".to_string(),
        ];
        let own = vec!["me@myenterprise.com".to_string()];

        // 1. Explicit DMARC fail
        let w_fail = evaluate_incoming_warnings(
            None,
            "alerts@bank.example",
            None,
            SenderAuthStatus::Fail,
            &contacts,
            &own,
        );
        assert!(w_fail.iter().any(|w| w.kind == MessageWarningKind::AuthFailed));

        // 2. Punycode IDN Cyrillic 'а' (`xn--pple-43d.com` -> `аpple.com`) & `rn` homoglyph
        let puny_contacts = vec!["support@apple.com".to_string()];
        let w_puny = evaluate_incoming_warnings(
            None,
            "security@xn--pple-43d.com",
            None,
            SenderAuthStatus::Unverifiable,
            &puny_contacts,
            &own,
        );
        assert!(
            w_puny
                .iter()
                .any(|w| w.kind == MessageWarningKind::LookalikeSenderDomain && w.reference_value.as_deref() == Some("apple.com")),
            "expected punycode homoglyph detection, got {w_puny:?}"
        );

        // 3. One-edit typo (`contos0.com` / `contsoo.com` vs `contoso.com`)
        let w_edit = evaluate_incoming_warnings(
            None,
            "ceo@contsoo.com",
            None,
            SenderAuthStatus::Unverifiable,
            &contacts,
            &own,
        );
        assert!(
            w_edit
                .iter()
                .any(|w| w.kind == MessageWarningKind::LookalikeSenderDomain && w.reference_value.as_deref() == Some("contoso.com"))
        );

        // 4. Legitimate subdomain is NOT flagged
        let w_sub = evaluate_incoming_warnings(
            None,
            "noreply@mail.contoso.com",
            None,
            SenderAuthStatus::Unverifiable,
            &contacts,
            &own,
        );
        assert!(w_sub.is_empty());

        // 5. Short domain (<= 4 chars) & public provider are NOT flagged
        let w_short = evaluate_incoming_warnings(
            None,
            "x@abd.com",
            None,
            SenderAuthStatus::Unverifiable,
            &contacts,
            &own,
        );
        assert!(w_short.is_empty());
        let w_pub = evaluate_incoming_warnings(
            None,
            "x@gmai1.com",
            None,
            SenderAuthStatus::Unverifiable,
            &contacts,
            &own,
        );
        assert!(w_pub.is_empty());

        // 6. Display name spoof + Reply-To mismatch + Chinese normal display name
        let w_spoof = evaluate_incoming_warnings(
            Some("ceo@contoso.com"),
            "attacker@evil-mail.org",
            Some("collect@other-evil.org"),
            SenderAuthStatus::Unverifiable,
            &contacts,
            &own,
        );
        assert!(w_spoof.iter().any(|w| w.kind == MessageWarningKind::DisplayNameSpoof));
        assert!(w_spoof.iter().any(|w| w.kind == MessageWarningKind::ReplyToMismatch));

        let w_zh = evaluate_incoming_warnings(
            Some("财务部 王经理"),
            "billing@acme-corp.com",
            None,
            SenderAuthStatus::Unverifiable,
            &contacts,
            &own,
        );
        assert!(w_zh.is_empty());
    }

    #[test]
    fn link_mismatch_flags_different_host_but_allows_subdomains_and_prose() {
        assert_eq!(
            detect_link_domain_mismatch("https://bank.example.com/login", "https://evil-phish.net/steal"),
            Some(("bank.example.com".into(), "evil-phish.net".into()))
        );
        assert_eq!(
            detect_link_domain_mismatch("www.contoso.com", "https://click.tracker.io/r?u=1"),
            Some(("www.contoso.com".into(), "click.tracker.io".into()))
        );
        // Subdomain under same registrable domain is NOT flagged
        assert_eq!(
            detect_link_domain_mismatch("https://contoso.com", "https://portal.contoso.com/login"),
            None
        );
        // Normal prose link to tracking domain is NOT flagged
        assert_eq!(
            detect_link_domain_mismatch("Click here to view invoice", "https://click.mailchimp.com/track"),
            None
        );
    }

    #[test]
    fn outgoing_detects_lookalike_and_multi_external_respecting_public_accounts_and_replies() {
        let contacts = vec!["zhangsan@partner-co.com".to_string()];
        let corp_own = vec!["me@myenterprise.com".to_string()];
        let public_own = vec!["me@qq.com".to_string()];

        // Lookalike recipient (same domain 1-edit typo & lookalike domain)
        let w_look = evaluate_outgoing_warnings(
            &["zhangsann@partner-co.com".into(), "ops@partnar-co.com".into()],
            &[],
            &[],
            &contacts,
            &corp_own,
            &[],
        );
        assert_eq!(
            w_look
                .iter()
                .filter(|w| w.kind == OutgoingWarningKind::LookalikeRecipient)
                .count(),
            2
        );

        // 5 external recipients across 2 external domains in To/Cc -> warn for enterprise account
        let ext_five = vec![
            "a@vendor-one.com".to_string(),
            "b@vendor-one.com".to_string(),
            "c@vendor-one.com".to_string(),
            "d@vendor-two.com".to_string(),
            "e@vendor-two.com".to_string(),
        ];
        let w_corp = evaluate_outgoing_warnings(&ext_five, &[], &[], &contacts, &corp_own, &[]);
        assert!(w_corp.iter().any(|w| w.kind == OutgoingWarningKind::MultipleExternalDomains));

        // Same 5 recipients in BCC only -> NOT mutually visible -> no warning
        let w_bcc = evaluate_outgoing_warnings(&[], &[], &ext_five, &contacts, &corp_own, &[]);
        assert!(w_bcc.is_empty());

        // User only has public email accounts -> skip multi-external-domain rule
        let w_pub = evaluate_outgoing_warnings(&ext_five, &[], &[], &contacts, &public_own, &[]);
        assert!(w_pub.is_empty());

        // Reply-all where all 5 were already mutually visible -> do NOT repeat warning
        let w_reply = evaluate_outgoing_warnings(&ext_five, &[], &[], &contacts, &corp_own, &ext_five);
        assert!(w_reply.is_empty());
    }
}
