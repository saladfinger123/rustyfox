use crate::model::SenderAuthStatus;

/// Maximum top-level RFC 5322 header bytes inspected for sender authentication.
/// Oversized headers fail closed as `Unverifiable`.
pub const MAX_AUTH_HEADER_BYTES: usize = 128 * 1024;

/// Verified receiving-provider rule for trusting an `Authentication-Results` header.
///
/// Only providers that have completed live header sampling (confirming their `authserv-id`,
/// `Received:` boundary, and stripping of spoofed incoming `Authentication-Results` headers)
/// may be listed in `SAMPLED_PROVIDER_AUTH_RULES`. See `docs/sender-auth-sampling.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderAuthRule {
    /// Lowercase IMAP hosts that belong to this provider (e.g. `imap.gmail.com`).
    pub imap_hosts: &'static [&'static str],
    /// Trusted RFC 8601 `authserv-id` tokens written by this provider's receiving MTA.
    pub authserv_ids: &'static [&'static str],
    /// Trusted domain suffixes appearing in the `by <host>` clause of internal `Received:` hops.
    pub received_hop_suffixes: &'static [&'static str],
}

/// Verified provider rules populated strictly after real-account header sampling.
/// Unsampled providers intentionally return `None` -> `SenderAuthStatus::Unverifiable`.
pub const SAMPLED_PROVIDER_AUTH_RULES: &[ProviderAuthRule] = &[];

/// Look up the verified authentication-results rule for an account's `imap_host`.
pub fn lookup_provider_auth_rule(imap_host: &str) -> Option<&'static ProviderAuthRule> {
    let host = imap_host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    SAMPLED_PROVIDER_AUTH_RULES.iter().find(|rule| {
        rule.imap_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&host))
    })
}

/// Evaluate sender authentication for raw RFC 5322 bytes using the account's `imap_host`.
/// Local imports (`imap_host == None` or empty) and unsampled providers always return `Unverifiable`.
pub fn evaluate_sender_auth(raw_eml_or_headers: &[u8], imap_host: Option<&str>) -> SenderAuthStatus {
    let Some(host) = imap_host.map(str::trim).filter(|s| !s.is_empty()) else {
        return SenderAuthStatus::Unverifiable;
    };
    let rule = lookup_provider_auth_rule(host);
    evaluate_sender_auth_with_rule(raw_eml_or_headers, rule)
}

/// Core RFC 8601 `Authentication-Results` evaluator parameterized by a `ProviderAuthRule`.
pub fn evaluate_sender_auth_with_rule(
    raw_eml_or_headers: &[u8],
    rule: Option<&ProviderAuthRule>,
) -> SenderAuthStatus {
    let Some(rule) = rule else {
        return SenderAuthStatus::Unverifiable;
    };
    if rule.authserv_ids.is_empty() {
        return SenderAuthStatus::Unverifiable;
    }

    let Some(header_bytes) = slice_header_block(raw_eml_or_headers) else {
        return SenderAuthStatus::Unverifiable;
    };
    let headers = unfold_raw_headers(header_bytes);

    let Some(from_domain) = extract_single_from_domain(&headers) else {
        return SenderAuthStatus::Unverifiable;
    };

    for (name, value) in &headers {
        // Explicitly never trust ARC or vendor X- headers.
        if name == "arc-authentication-results" || name.starts_with("x-") {
            continue;
        }

        if name == "received" {
            if !received_hop_is_trusted(value, rule.received_hop_suffixes) {
                // We crossed outside the receiving provider's trusted MTA boundary.
                // Any Authentication-Results below this line may have been forged upstream.
                break;
            }
            continue;
        }

        if name == "authentication-results" {
            let Some((authserv_id, results)) = parse_auth_results_header(value) else {
                continue;
            };
            if !rule
                .authserv_ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&authserv_id))
            {
                continue;
            }
            return evaluate_parsed_results(&results, &from_domain);
        }
    }

    SenderAuthStatus::Unverifiable
}

fn slice_header_block(raw: &[u8]) -> Option<&[u8]> {
    let limit = raw.len().min(MAX_AUTH_HEADER_BYTES + 4);
    let slice = &raw[..limit];
    for i in 0..slice.len().saturating_sub(1) {
        if slice[i] == b'\n' && slice[i + 1] == b'\n' {
            return (i < MAX_AUTH_HEADER_BYTES).then_some(&slice[..i + 1]);
        }
        if i + 3 < slice.len()
            && slice[i] == b'\r'
            && slice[i + 1] == b'\n'
            && slice[i + 2] == b'\r'
            && slice[i + 3] == b'\n'
        {
            return (i + 2 <= MAX_AUTH_HEADER_BYTES).then_some(&slice[..i + 2]);
        }
    }
    if raw.len() > MAX_AUTH_HEADER_BYTES {
        return None;
    }
    Some(raw)
}

fn unfold_raw_headers(header_bytes: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(header_bytes);
    let mut headers: Vec<(String, String)> = Vec::new();
    for raw_line in text.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some((_, val)) = headers.last_mut() {
                val.push(' ');
                val.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    headers
}

/// Strip RFC 5322 comments `( ... )` (supporting nested parens and quoted strings) outside quotes.
fn strip_rfc5322_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    let mut comment_depth = 0usize;

    while let Some(ch) = chars.next() {
        if comment_depth > 0 {
            if ch == '\\' {
                let _ = chars.next();
            } else if ch == '(' {
                comment_depth += 1;
            } else if ch == ')' {
                comment_depth -= 1;
                if comment_depth == 0 {
                    out.push(' ');
                }
            }
            continue;
        }
        if in_quotes {
            out.push(ch);
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    out.push(esc);
                }
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_quotes = true;
                out.push(ch);
            }
            '(' => {
                comment_depth = 1;
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Split `input` by `delim` outside quoted strings and comments.
fn split_outside_quotes(input: &str, delim: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars();
    let mut in_quotes = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            cur.push(ch);
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    cur.push(esc);
                }
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        if ch == '"' {
            in_quotes = true;
            cur.push(ch);
        } else if ch == delim {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    parts.push(cur);
    parts
}

fn normalize_domain(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(['"', '\'', '<', '>'])
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 253
        || !trimmed.contains('.')
        || trimmed.contains("..")
        || trimmed.starts_with('.')
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
    {
        return None;
    }
    if !trimmed
        .split('.')
        .all(|lbl| !lbl.is_empty() && lbl.len() <= 63 && lbl.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    {
        return None;
    }
    Some(trimmed)
}

/// Extract the sender domain strictly when there is exactly one `From:` header and exactly one address.
fn extract_single_from_domain(headers: &[(String, String)]) -> Option<String> {
    let mut from_vals = headers
        .iter()
        .filter(|(k, _)| k == "from")
        .map(|(_, v)| v.as_str());
    let first = from_vals.next()?;
    if from_vals.next().is_some() {
        // Multiple From headers are ambiguous/spoof-prone -> unverifiable.
        return None;
    }
    let clean = strip_rfc5322_comments(first);
    let segments: Vec<String> = split_outside_quotes(&clean, ',')
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if segments.len() != 1 {
        return None;
    }
    let seg = &segments[0];
    let addr = if let (Some(lt), Some(gt)) = (seg.rfind('<'), seg.rfind('>'))
        && lt < gt
    {
        seg[lt + 1..gt].trim()
    } else {
        seg.trim()
    };
    let (local, dom) = addr.rsplit_once('@')?;
    if local.trim().is_empty() || local.contains('@') || addr.chars().any(char::is_whitespace) {
        return None;
    }
    normalize_domain(dom)
}

fn received_hop_is_trusted(received_val: &str, trusted_suffixes: &[&str]) -> bool {
    if trusted_suffixes.is_empty() {
        return false;
    }
    let clean = strip_rfc5322_comments(received_val);
    let tokens: Vec<&str> = clean.split_whitespace().collect();
    for pair in tokens.windows(2) {
        if pair[0].eq_ignore_ascii_case("by") {
            let candidate = pair[1]
                .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ';' | ',' | '<' | '>'))
                .trim_end_matches('.')
                .to_ascii_lowercase();
            if candidate.is_empty() {
                continue;
            }
            if trusted_suffixes.iter().any(|suf| {
                let s = suf.trim_start_matches('.').to_ascii_lowercase();
                !s.is_empty() && (candidate == s || candidate.ends_with(&format!(".{s}")))
            }) {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AuthMethodResult {
    method: String,
    result: String,
    props: Vec<(String, String)>,
}

fn unquote_token(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let mut out = String::with_capacity(t.len() - 2);
        let mut chars = t[1..t.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(esc) = chars.next() {
                    out.push(esc);
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        t.to_string()
    }
}

fn tokenize_resinfo(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            cur.push(ch);
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    cur.push(esc);
                }
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        if ch == '"' {
            in_quotes = true;
            cur.push(ch);
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn parse_auth_results_header(raw_val: &str) -> Option<(String, Vec<AuthMethodResult>)> {
    let clean = strip_rfc5322_comments(raw_val);
    let segments = split_outside_quotes(&clean, ';');
    let first_seg = segments.first()?.trim();
    if first_seg.is_empty() {
        return None;
    }
    // RFC 8601 §2.2: authserv-id [ CFWS authres-version ]
    let authserv_tokens = tokenize_resinfo(first_seg);
    let authserv_id = unquote_token(authserv_tokens.first()?);
    if authserv_id.is_empty() {
        return None;
    }

    let mut results = Vec::new();
    for seg in segments.iter().skip(1) {
        let trimmed = seg.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            continue;
        }
        let tokens = tokenize_resinfo(trimmed);
        if tokens.is_empty() {
            continue;
        }
        // Join tokens around `=` in case of `method = result` whitespace.
        let mut pairs: Vec<(String, String)> = Vec::new();
        let mut idx = 0usize;
        while idx < tokens.len() {
            let tok = &tokens[idx];
            if let Some((k, v)) = tok.split_once('=') {
                if !k.is_empty() && !v.is_empty() {
                    pairs.push((k.trim().to_ascii_lowercase(), unquote_token(v)));
                    idx += 1;
                } else if !k.is_empty() && v.is_empty() && idx + 1 < tokens.len() {
                    pairs.push((k.trim().to_ascii_lowercase(), unquote_token(&tokens[idx + 1])));
                    idx += 2;
                } else {
                    idx += 1;
                }
            } else if idx + 2 < tokens.len() && tokens[idx + 1] == "=" {
                pairs.push((tok.to_ascii_lowercase(), unquote_token(&tokens[idx + 2])));
                idx += 3;
            } else if idx + 1 < tokens.len() && tokens[idx + 1].starts_with('=') {
                let v = tokens[idx + 1].trim_start_matches('=');
                pairs.push((tok.to_ascii_lowercase(), unquote_token(v)));
                idx += 2;
            } else {
                idx += 1;
            }
        }
        let Some((method_raw, result_raw)) = pairs.first() else {
            continue;
        };
        // RFC 8601 method may carry `/version` (e.g. `dkim/1`).
        let method = method_raw.split('/').next().unwrap_or(method_raw).to_string();
        let result = result_raw.trim().to_ascii_lowercase();
        let props = pairs.into_iter().skip(1).collect();
        results.push(AuthMethodResult {
            method,
            result,
            props,
        });
    }

    Some((authserv_id, results))
}

fn domain_equals_or_is_parent(signing_domain: &str, from_domain: &str) -> bool {
    if signing_domain == from_domain {
        return true;
    }
    from_domain.ends_with(&format!(".{signing_domain}"))
}

fn evaluate_parsed_results(results: &[AuthMethodResult], from_domain: &str) -> SenderAuthStatus {
    let mut saw_dmarc = false;
    let mut dmarc_passed = false;

    for r in results {
        if r.method == "dmarc" {
            saw_dmarc = true;
            if r.result == "fail" {
                return SenderAuthStatus::Fail;
            }
            if r.result == "pass" {
                let header_from = r
                    .props
                    .iter()
                    .find(|(k, _)| k == "header.from")
                    .map(|(_, v)| v.as_str());
                let aligned = match header_from {
                    Some(raw_dom) => normalize_domain(raw_dom)
                        .is_some_and(|d| domain_equals_or_is_parent(&d, from_domain)),
                    None => true,
                };
                if aligned {
                    dmarc_passed = true;
                }
            }
        }
    }

    if dmarc_passed {
        return SenderAuthStatus::Pass;
    }
    if saw_dmarc {
        // Explicit non-pass DMARC result (e.g. none/temperror/permerror/bestguesspass) without pass:
        // do not upgrade via DKIM if DMARC explicitly failed (already returned above); fall through
        // to DKIM only if there was no DMARC conclusion at all.
        return SenderAuthStatus::Unverifiable;
    }

    // No DMARC conclusion: allow Pass only if DKIM passed with header.d == from_domain or parent.
    for r in results {
        if r.method == "dkim" && r.result == "pass" {
            let header_d = r
                .props
                .iter()
                .find(|(k, _)| k == "header.d")
                .and_then(|(_, v)| normalize_domain(v));
            if let Some(sig_dom) = header_d
                && domain_equals_or_is_parent(&sig_dom, from_domain)
            {
                return SenderAuthStatus::Pass;
            }
        }
    }

    SenderAuthStatus::Unverifiable
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_RULE: ProviderAuthRule = ProviderAuthRule {
        imap_hosts: &["imap.example-provider.test"],
        authserv_ids: &["mx.example-provider.test"],
        received_hop_suffixes: &["example-provider.test"],
    };

    #[test]
    fn unsampled_providers_and_local_imports_return_unverifiable() {
        let raw = concat!(
            "Authentication-Results: mx.google.com;\r\n",
            "       dmarc=pass header.from=bank.com\r\n",
            "From: Bank <alerts@bank.com>\r\n\r\nHi"
        );
        // LocalArchive / mbox / eml import (None)
        assert_eq!(evaluate_sender_auth(raw.as_bytes(), None), SenderAuthStatus::Unverifiable);
        // Unsampled providers must strictly return Unverifiable until sampling completes
        for host in [
            "imap.qq.com",
            "imap.163.com",
            "imap.126.com",
            "imap.gmail.com",
            "imap.aliyun.com",
        ] {
            assert_eq!(
                evaluate_sender_auth(raw.as_bytes(), Some(host)),
                SenderAuthStatus::Unverifiable,
                "unsampled provider {host} must return Unverifiable"
            );
        }
    }

    #[test]
    fn parses_folded_comments_quotes_and_case_variations() {
        let raw = concat!(
            "Received: from edge.sender.org by inbound.example-provider.test with ESMTPS\r\n",
            "Authentication-Results: \"MX.EXAMPLE-PROVIDER.TEST\" 1 (verified);\r\n",
            "   DMARC = PASS (p=REJECT sp=REJECT) header.from=\"Example.COM\";\r\n",
            "   spf=pass smtp.mailfrom=bounce@example.com\r\n",
            "Received: from sender.internal by edge.sender.org with ESMTP\r\n",
            "From: Billing (Dept) <billing@example.com>\r\n\r\nBody"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(raw.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Pass
        );
    }

    #[test]
    fn rejects_spoofed_auth_headers_and_stops_at_foreign_received() {
        // 1. Spoofed auth header with foreign authserv-id on top does NOT fool the parser,
        //    and real provider header below with DMARC fail is honored.
        let spoof_top = concat!(
            "Authentication-Results: evil.attacker.test; dmarc=pass header.from=bank.com\r\n",
            "Authentication-Results: mx.example-provider.test; dmarc=fail header.from=bank.com\r\n",
            "From: alerts@bank.com\r\n\r\nPhish"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(spoof_top.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Fail
        );

        // 2. Spoofed header claiming our provider's authserv-id placed BELOW a foreign Received hop MUST be ignored.
        let spoof_below_foreign = concat!(
            "Received: from mail.evil.test by relay.thirdparty.net with ESMTP\r\n",
            "Authentication-Results: mx.example-provider.test; dmarc=pass header.from=bank.com\r\n",
            "From: alerts@bank.com\r\n\r\nPhish"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(spoof_below_foreign.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Unverifiable
        );

        // 3. ARC and X- headers never grant Pass.
        let arc_only = concat!(
            "ARC-Authentication-Results: i=1; mx.example-provider.test; dmarc=pass header.from=bank.com\r\n",
            "X-Authentication-Results: mx.example-provider.test; dmarc=pass header.from=bank.com\r\n",
            "From: alerts@bank.com\r\n\r\nBody"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(arc_only.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Unverifiable
        );
    }

    #[test]
    fn enforces_domain_alignment_parent_dkim_no_spf_only_and_single_from() {
        // DKIM pass on parent domain passes for subdomain From
        let parent_dkim = concat!(
            "Authentication-Results: mx.example-provider.test; dkim=pass header.d=example.com\r\n",
            "From: alerts@mail.example.com\r\n\r\nOk"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(parent_dkim.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Pass
        );

        // Lookalike suffix `evil-example.com` MUST NOT match `example.com`
        let evil_suffix = concat!(
            "Authentication-Results: mx.example-provider.test; dkim=pass header.d=evil-example.com\r\n",
            "From: alerts@example.com\r\n\r\nSpoof"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(evil_suffix.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Unverifiable
        );

        // SPF alone never passes
        let spf_only = concat!(
            "Authentication-Results: mx.example-provider.test; spf=pass smtp.mailfrom=a@example.com\r\n",
            "From: a@example.com\r\n\r\nSpf"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(spf_only.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Unverifiable
        );

        // Multiple From addresses -> Unverifiable
        let multi_from = concat!(
            "Authentication-Results: mx.example-provider.test; dmarc=pass header.from=example.com\r\n",
            "From: a@example.com, b@evil.com\r\n\r\nMulti"
        );
        assert_eq!(
            evaluate_sender_auth_with_rule(multi_from.as_bytes(), Some(&TEST_RULE)),
            SenderAuthStatus::Unverifiable
        );

        // Oversized header block -> Unverifiable
        let mut huge = vec![b'X'; MAX_AUTH_HEADER_BYTES + 1024];
        huge.extend_from_slice(b"\r\nFrom: a@example.com\r\nAuthentication-Results: mx.example-provider.test; dmarc=pass\r\n\r\nBody");
        assert_eq!(
            evaluate_sender_auth_with_rule(&huge, Some(&TEST_RULE)),
            SenderAuthStatus::Unverifiable
        );
    }

    proptest::proptest! {
        #[test]
        fn prop_arbitrary_bytes_never_panic_and_never_pass_without_trusted_rule(
            raw in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)
        ) {
            let status_none = evaluate_sender_auth_with_rule(&raw, None);
            proptest::prop_assert_eq!(status_none, SenderAuthStatus::Unverifiable);

            let empty_rule = ProviderAuthRule {
                imap_hosts: &["imap.none.test"],
                authserv_ids: &[],
                received_hop_suffixes: &[],
            };
            let status_empty = evaluate_sender_auth_with_rule(&raw, Some(&empty_rule));
            proptest::prop_assert_eq!(status_empty, SenderAuthStatus::Unverifiable);

            // Must also never panic with an active rule on arbitrary bytes
            let _ = evaluate_sender_auth_with_rule(&raw, Some(&TEST_RULE));
        }
    }
}
