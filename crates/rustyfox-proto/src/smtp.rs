use std::time::Duration;

use lettre::{
    Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    address::Envelope,
    message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType},
    transport::smtp::{
        authentication::Credentials,
        client::{Certificate, CertificateStore, Tls, TlsParameters},
    },
};
use rustyfox_core::model::{Account, TlsMode};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SmtpError {
    #[error("invalid mailbox '{0}': {1}")]
    InvalidMailbox(String, String),
    #[error("mime build error: {0}")]
    Mime(String),
    #[error("smtp transport error: {0}")]
    Transport(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
    pub content_id: Option<String>,
    pub is_inline: bool,
}

#[derive(Debug, Clone, Default)]
pub struct OutgoingEmail {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub text_body: String,
    pub html_body: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<OutgoingAttachment>,
    pub message_id: Option<String>,
}

fn parse_mailbox(raw: &str) -> Result<Mailbox, SmtpError> {
    raw.parse()
        .map_err(|e: lettre::address::AddressError| SmtpError::InvalidMailbox(raw.to_string(), e.to_string()))
}

/// Format a safe `From` mailbox string, quoting `display_name` if it contains RFC 2822 specials.
pub fn format_from_header(display_name: &str, email: &str) -> String {
    let name: String = display_name.trim().chars().filter(|c| !c.is_control()).collect();
    let addr = email.trim();
    if name.is_empty() || name == addr {
        addr.to_string()
    } else if name.chars().any(|c| matches!(c, '<' | '>' | '"' | '\\' | ',' | ';' | ':' | '(' | ')')) {
        let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\" <{addr}>")
    } else {
        format!("{name} <{addr}>")
    }
}

/// Extract the RFC 2822 destination domain using the exact `lettre` mailbox parser
/// used for SMTP delivery, preventing quoted local-part parser differentials.
pub fn extract_mailbox_domain(raw: &str) -> Result<String, SmtpError> {
    let mb = parse_mailbox(raw)?;
    Ok(mb.email.domain().to_string())
}

pub fn build_mime_message(mail: &OutgoingEmail) -> Result<Message, SmtpError> {
    let from_mb = parse_mailbox(&mail.from)?;
    let mut builder = Message::builder().from(from_mb).subject(&mail.subject);
    for rcpt in &mail.to {
        builder = builder.to(parse_mailbox(rcpt)?);
    }
    for rcpt in &mail.cc {
        builder = builder.cc(parse_mailbox(rcpt)?);
    }
    for rcpt in &mail.bcc {
        builder = builder.bcc(parse_mailbox(rcpt)?);
    }
    if let Some(ref irt) = mail.in_reply_to
        && !irt.trim().is_empty()
    {
        builder = builder.in_reply_to(irt.trim().to_string());
    }
    let refs_joined: String = mail
        .references
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if !refs_joined.is_empty() {
        builder = builder.references(refs_joined);
    }
    if let Some(ref mid) = mail.message_id
        && !mid.trim().is_empty()
    {
        builder = builder.message_id(Some(mid.trim().to_string()));
    }

    let (inline_atts, regular_atts): (Vec<&OutgoingAttachment>, Vec<&OutgoingAttachment>) =
        if mail.html_body.is_some() {
            mail.attachments.iter().partition(|att| {
                att.is_inline
                    && att
                        .content_id
                        .as_deref()
                        .is_some_and(|c| !c.trim().is_empty())
            })
        } else {
            // Without an HTML part, keep inline-flagged attachments as regular MIME parts so none are dropped.
            (Vec::new(), mail.attachments.iter().collect())
        };

    if inline_atts.is_empty() && regular_atts.is_empty() {
        return match &mail.html_body {
            Some(html) => builder
                .multipart(
                    MultiPart::alternative()
                        .singlepart(
                            SinglePart::builder()
                                .header(ContentType::TEXT_PLAIN)
                                .body(mail.text_body.clone()),
                        )
                        .singlepart(
                            SinglePart::builder()
                                .header(ContentType::TEXT_HTML)
                                .body(html.clone()),
                        ),
                )
                .map_err(|e| SmtpError::Mime(e.to_string())),
            None => builder
                .header(ContentType::TEXT_PLAIN)
                .body(mail.text_body.clone())
                .map_err(|e| SmtpError::Mime(e.to_string())),
        };
    }

    let body_multipart = match (&mail.html_body, inline_atts.is_empty()) {
        (Some(html), false) => {
            let mut related = MultiPart::related().singlepart(
                SinglePart::builder()
                    .header(ContentType::TEXT_HTML)
                    .body(html.clone()),
            );
            let mut seen_cids = std::collections::HashSet::new();
            for att in &inline_atts {
                let cid = att
                    .content_id
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['<', '>'])
                    .to_string();
                let cid_key = cid.to_ascii_lowercase();
                if cid_key.is_empty() || !seen_cids.insert(cid_key) {
                    continue;
                }
                let ct = ContentType::parse(&att.content_type).unwrap_or_else(|_| {
                    ContentType::parse("application/octet-stream").expect("fallback ct")
                });
                let part = Attachment::new_inline(cid).body(att.bytes.clone(), ct);
                related = related.singlepart(part);
            }
            Some(
                MultiPart::alternative()
                    .singlepart(
                        SinglePart::builder()
                            .header(ContentType::TEXT_PLAIN)
                            .body(mail.text_body.clone()),
                    )
                    .multipart(related),
            )
        }
        (Some(html), true) => Some(
            MultiPart::alternative()
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_PLAIN)
                        .body(mail.text_body.clone()),
                )
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_HTML)
                        .body(html.clone()),
                ),
        ),
        (None, _) => None,
    };

    if regular_atts.is_empty() {
        return match body_multipart {
            Some(mp) => builder.multipart(mp).map_err(|e| SmtpError::Mime(e.to_string())),
            None => builder
                .header(ContentType::TEXT_PLAIN)
                .body(mail.text_body.clone())
                .map_err(|e| SmtpError::Mime(e.to_string())),
        };
    }

    let mut mixed = match body_multipart {
        Some(mp) => MultiPart::mixed().multipart(mp),
        None => MultiPart::mixed().singlepart(
            SinglePart::builder()
                .header(ContentType::TEXT_PLAIN)
                .body(mail.text_body.clone()),
        ),
    };

    for att in &regular_atts {
        let ct = ContentType::parse(&att.content_type)
            .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("fallback ct"));
        let part = Attachment::new(att.filename.clone()).body(att.bytes.clone(), ct);
        mixed = mixed.singlepart(part);
    }

    builder
        .multipart(mixed)
        .map_err(|e| SmtpError::Mime(e.to_string()))
}

const SMTP_SEND_TIMEOUT: Duration = Duration::from_secs(60);

fn build_smtp_tls_params(host: &str) -> Result<TlsParameters, SmtpError> {
    let ders = crate::tls::load_validated_native_cert_ders()
        .map_err(|e| SmtpError::Transport(e.to_string()))?;
    let mut builder = TlsParameters::builder(host.to_string())
        .certificate_store(CertificateStore::None);
    for der in ders {
        let cert = Certificate::from_der(der).map_err(|e| SmtpError::Transport(e.to_string()))?;
        builder = builder.add_root_certificate(cert);
    }
    builder
        .build()
        .map_err(|e| SmtpError::Transport(e.to_string()))
}

async fn send_email_to_plaintext_sink(
    sink_host: &str,
    sink_port: u16,
    mail: &OutgoingEmail,
) -> Result<Vec<u8>, SmtpError> {
    let msg = build_mime_message(mail)?;
    let raw_bytes = msg.formatted();
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(sink_host)
        .port(sink_port)
        .timeout(Some(SMTP_SEND_TIMEOUT))
        .build();
    match tokio::time::timeout(SMTP_SEND_TIMEOUT, transport.send(msg)).await {
        Err(_) => Err(SmtpError::Transport(format!(
            "SMTP delivery timed out after {}s",
            SMTP_SEND_TIMEOUT.as_secs()
        ))),
        Ok(Err(e)) => Err(SmtpError::Transport(e.to_string())),
        Ok(Ok(_)) => Ok(raw_bytes),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmtpDeliveryOutcome {
    /// Server returned 250 OK.
    Accepted,
    /// Definite pre-submission or server rejection (4xx/5xx, auth, invalid address, refused connect).
    Rejected(String),
    /// Connection dropped or timed out mid-submission; message may already have been delivered.
    Indeterminate(String),
}

fn error_chain_has_io(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur = err.source();
    while let Some(src) = cur {
        if src.is::<std::io::Error>() {
            return true;
        }
        cur = src.source();
    }
    false
}

fn find_io_error_kind(err: &dyn std::error::Error) -> Option<std::io::ErrorKind> {
    let mut cur = err.source();
    while let Some(src) = cur {
        if let Some(io_err) = src.downcast_ref::<std::io::Error>() {
            return Some(io_err.kind());
        }
        cur = src.source();
    }
    None
}

fn classify_lettre_smtp_error(err: &lettre::transport::smtp::Error) -> SmtpDeliveryOutcome {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    // Definite SMTP 4xx/5xx server rejection or local client/envelope error.
    if err.status().is_some() || err.is_client() {
        return SmtpDeliveryOutcome::Rejected(msg);
    }
    // Inspect typed std::io::ErrorKind first so localized Windows Winsock error messages
    // (Chinese/Japanese/German OS locales) classify accurately.
    if let Some(kind) = find_io_error_kind(err) {
        use std::io::ErrorKind;
        match kind {
            ErrorKind::ConnectionRefused
            | ErrorKind::AddrNotAvailable
            | ErrorKind::AddrInUse
            | ErrorKind::PermissionDenied
            | ErrorKind::NotFound => {
                return SmtpDeliveryOutcome::Rejected(msg);
            }
            ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::BrokenPipe
            | ErrorKind::UnexpectedEof
            | ErrorKind::TimedOut
            | ErrorKind::Interrupted
            | ErrorKind::WriteZero => {
                return SmtpDeliveryOutcome::Indeterminate(msg);
            }
            _ => {}
        }
    }
    if lower.contains("connection refused")
        || lower.contains("failed to lookup address")
        || lower.contains("no such host")
        || lower.contains("network is unreachable")
        || lower.contains("host is unreachable")
        || lower.contains("certificate")
        || lower.contains("handshake")
    {
        return SmtpDeliveryOutcome::Rejected(msg);
    }
    // Truncated/incomplete response (e.g. TCP drop after DATA `.`), timeout, or mid-stream I/O error:
    // the remote MTA may already have queued the message, so treat as Indeterminate (never auto-resend).
    if err.is_timeout()
        || error_chain_has_io(err)
        || lower.contains("incomplete")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("unexpected eof")
        || lower.contains("timed out")
    {
        return SmtpDeliveryOutcome::Indeterminate(msg);
    }
    if err.is_response() {
        return SmtpDeliveryOutcome::Rejected(msg);
    }
    SmtpDeliveryOutcome::Rejected(msg)
}

fn build_envelope(from: &str, recipients: &[String]) -> Result<Envelope, SmtpError> {
    let from_mb = parse_mailbox(from)?;
    let mut rcpts: Vec<Address> = Vec::with_capacity(recipients.len());
    for raw in recipients {
        let mb = parse_mailbox(raw)?;
        rcpts.push(mb.email);
    }
    Envelope::new(Some(from_mb.email), rcpts).map_err(|e| SmtpError::Mime(e.to_string()))
}

pub(crate) async fn send_raw_eml_to_plaintext_sink_classified(
    sink_host: &str,
    sink_port: u16,
    from: &str,
    recipients: &[String],
    raw_eml: &[u8],
) -> SmtpDeliveryOutcome {
    let envelope = match build_envelope(from, recipients) {
        Ok(env) => env,
        Err(e) => return SmtpDeliveryOutcome::Rejected(e.to_string()),
    };
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(sink_host)
        .port(sink_port)
        .timeout(Some(SMTP_SEND_TIMEOUT))
        .build();
    match tokio::time::timeout(SMTP_SEND_TIMEOUT, transport.send_raw(&envelope, raw_eml)).await {
        Err(_) => SmtpDeliveryOutcome::Indeterminate(format!(
            "SMTP delivery timed out after {}s",
            SMTP_SEND_TIMEOUT.as_secs()
        )),
        Ok(Ok(_)) => SmtpDeliveryOutcome::Accepted,
        Ok(Err(e)) => classify_lettre_smtp_error(&e),
    }
}

/// Only allow `SMTP_HOST` / `SMTP_PORT` plaintext override for local loopback addresses
/// (preserving `rust-anything --effects smtp` gates while preventing accidental plaintext diversion).
pub(crate) fn is_loopback_smtp_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    unbracketed
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

pub(crate) fn has_loopback_smtp_override() -> bool {
    resolve_loopback_smtp_override().is_some()
}

fn resolve_loopback_smtp_override() -> Option<(String, u16)> {
    let sink_host = std::env::var("SMTP_HOST").ok()?;
    let sink_port = std::env::var("SMTP_PORT").ok()?.parse::<u16>().ok()?;
    if !is_loopback_smtp_host(&sink_host) {
        eprintln!(
            "[smtp] refusing non-loopback SMTP_HOST override '{sink_host}'; falling back to account TLS SMTP"
        );
        return None;
    }
    Some((sink_host, sink_port))
}

/// Transmit pre-built raw RFC 5322 bytes from the persistent outbox over SMTP, returning a
/// classified outcome that separates definite rejections from indeterminate mid-flight drops.
pub async fn send_raw_eml_classified(
    account: &Account,
    password: &str,
    from: &str,
    recipients: &[String],
    raw_eml: &[u8],
) -> SmtpDeliveryOutcome {
    if let Some((sink_host, sink_port)) = resolve_loopback_smtp_override() {
        return send_raw_eml_to_plaintext_sink_classified(
            &sink_host,
            sink_port,
            from,
            recipients,
            raw_eml,
        )
        .await;
    }

    let envelope = match build_envelope(from, recipients) {
        Ok(env) => env,
        Err(e) => return SmtpDeliveryOutcome::Rejected(e.to_string()),
    };

    let tls_params = match build_smtp_tls_params(&account.smtp_host) {
        Ok(p) => p,
        Err(e) => return SmtpDeliveryOutcome::Rejected(e.to_string()),
    };
    let tls = match account.smtp_tls {
        TlsMode::ImplicitTls => Tls::Wrapper(tls_params),
        TlsMode::StartTls => Tls::Required(tls_params),
    };
    let creds = Credentials::new(account.username.clone(), password.to_string());
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&account.smtp_host)
        .port(account.smtp_port)
        .tls(tls)
        .credentials(creds)
        .timeout(Some(SMTP_SEND_TIMEOUT))
        .build();
    match tokio::time::timeout(SMTP_SEND_TIMEOUT, transport.send_raw(&envelope, raw_eml)).await {
        Err(_) => SmtpDeliveryOutcome::Indeterminate(format!(
            "SMTP delivery timed out after {}s",
            SMTP_SEND_TIMEOUT.as_secs()
        )),
        Ok(Ok(_)) => SmtpDeliveryOutcome::Accepted,
        Ok(Err(e)) => classify_lettre_smtp_error(&e),
    }
}

/// Send an email via `lettre` over pure-Rust `rustls` and return the exact RFC 5322 bytes sent.
/// Honors `SMTP_HOST` / `SMTP_PORT` env override when pointing at `rust-anything --effects smtp` local sink.
pub async fn send_email(
    account: &Account,
    password: &str,
    mail: &OutgoingEmail,
) -> Result<Vec<u8>, SmtpError> {
    if let Some((sink_host, sink_port)) = resolve_loopback_smtp_override() {
        return send_email_to_plaintext_sink(&sink_host, sink_port, mail).await;
    }

    let msg = build_mime_message(mail)?;
    let raw_bytes = msg.formatted();

    let tls_params = build_smtp_tls_params(&account.smtp_host)?;
    let tls = match account.smtp_tls {
        TlsMode::ImplicitTls => Tls::Wrapper(tls_params),
        TlsMode::StartTls => Tls::Required(tls_params),
    };
    let creds = Credentials::new(account.username.clone(), password.to_string());
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&account.smtp_host)
        .port(account.smtp_port)
        .tls(tls)
        .credentials(creds)
        .timeout(Some(SMTP_SEND_TIMEOUT))
        .build();
    match tokio::time::timeout(SMTP_SEND_TIMEOUT, transport.send(msg)).await {
        Err(_) => Err(SmtpError::Transport(format!(
            "SMTP delivery timed out after {}s",
            SMTP_SEND_TIMEOUT.as_secs()
        ))),
        Ok(Err(e)) => Err(SmtpError::Transport(e.to_string())),
        Ok(Ok(_)) => Ok(raw_bytes),
    }
}

const SMTP_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Verify SMTP TLS connectivity and credentials via `NOOP` / `AUTH` without sending any message.
pub async fn probe_smtp_tls(account: &Account, password: &str) -> Result<(), SmtpError> {
    let host = account.smtp_host.trim();
    if host.is_empty() {
        return Err(SmtpError::Transport("SMTP server host is empty".into()));
    }
    let tls_params = build_smtp_tls_params(host)?;
    let tls = match account.smtp_tls {
        TlsMode::ImplicitTls => Tls::Wrapper(tls_params),
        TlsMode::StartTls => Tls::Required(tls_params),
    };
    let creds = Credentials::new(account.username.clone(), password.to_string());
    let transport: AsyncSmtpTransport<Tokio1Executor> =
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
            .port(account.smtp_port)
            .tls(tls)
            .credentials(creds)
            .timeout(Some(SMTP_PROBE_TIMEOUT))
            .build();
    match tokio::time::timeout(SMTP_PROBE_TIMEOUT, transport.test_connection()).await {
        Err(_) => Err(SmtpError::Transport(format!(
            "SMTP connection test timed out after {}s",
            SMTP_PROBE_TIMEOUT.as_secs()
        ))),
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => Err(SmtpError::Transport(
            "SMTP server rejected connection check".into(),
        )),
        Ok(Err(e)) => Err(SmtpError::Transport(e.to_string())),
    }
}

#[cfg(test)]
async fn probe_smtp_plaintext_sink(host: &str, port: u16) -> Result<(), SmtpError> {
    let transport: AsyncSmtpTransport<Tokio1Executor> =
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
            .port(port)
            .timeout(Some(SMTP_PROBE_TIMEOUT))
            .build();
    match tokio::time::timeout(SMTP_PROBE_TIMEOUT, transport.test_connection()).await {
        Err(_) => Err(SmtpError::Transport("timeout".into())),
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => Err(SmtpError::Transport("rejected".into())),
        Ok(Err(e)) => Err(SmtpError::Transport(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::eml::{ParseEmlParams, extract_attachment_bytes, parse_eml_bytes};

    #[test]
    fn builds_utf8_cjk_multipart_alternative_mime() {
        let msg = build_mime_message(&OutgoingEmail {
            from: "Alice <alice@qq.com>".into(),
            to: vec!["Bob <bob@163.com>".into()],
            subject: "2026年财务发票核对".into(),
            text_body: "请查收正文内容。".into(),
            html_body: Some("<p>请查收<b>正文内容</b>。</p>".into()),
            ..OutgoingEmail::default()
        })
        .expect("build mime");
        let raw = String::from_utf8(msg.formatted()).expect("utf8 mime");
        assert!(raw.contains("multipart/alternative"));
        assert!(raw.contains("From: Alice <alice@qq.com>"));
        assert!(raw.contains("To: Bob <bob@163.com>"));
    }

    #[test]
    fn builds_mixed_mime_with_bcc_threading_headers_and_attachments() {
        let msg = build_mime_message(&OutgoingEmail {
            from: "Alice <alice@qq.com>".into(),
            to: vec!["Bob <bob@163.com>".into()],
            cc: vec!["Carol <carol@qq.com>".into()],
            bcc: vec!["Audit <audit@company.com>".into()],
            subject: "Re: 2026 Budget".into(),
            text_body: "Please see attached PDF.".into(),
            html_body: Some("<p>Please see attached PDF.</p>".into()),
            in_reply_to: Some("<root@qq.com>".into()),
            references: vec!["<root@qq.com>".into(), "<prev@163.com>".into()],
            message_id: Some("<reply-99@qq.com>".into()),
            attachments: vec![
                OutgoingAttachment {
                    filename: "budget.pdf".into(),
                    content_type: "application/pdf".into(),
                    bytes: b"%PDF-1.4\n".to_vec(),
                    content_id: None,
                    is_inline: false,
                },
                OutgoingAttachment {
                    filename: "shot.png".into(),
                    content_type: "image/png".into(),
                    bytes: vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
                    content_id: Some("shot1@rustyfox.local".into()),
                    is_inline: true,
                },
            ],
        })
        .expect("build mixed mime");

        // Bcc stays in SMTP envelope, never leaked into MIME headers
        assert!(msg.envelope().to().iter().any(|a| a.to_string() == "audit@company.com"));
        let raw_bytes = msg.formatted();
        let raw_text = String::from_utf8_lossy(&raw_bytes);
        assert!(raw_text.contains("multipart/mixed"));
        assert!(raw_text.contains("multipart/related"));
        assert!(raw_text.contains("multipart/alternative"));
        assert!(raw_text.contains("Content-ID: <shot1@rustyfox.local>") || raw_text.contains("shot1@rustyfox.local"));
        assert!(raw_text.contains("In-Reply-To: <root@qq.com>"));
        assert!(
            raw_text.contains("References: <root@qq.com> <prev@163.com>"),
            "all references must be preserved in a single References header: {raw_text}"
        );
        assert!(!raw_text.contains("audit@company.com"));

        // Plain-text email with an inline-flagged attachment must not silently drop it
        let plain_msg = build_mime_message(&OutgoingEmail {
            from: "alice@qq.com".into(),
            to: vec!["bob@163.com".into()],
            subject: "Plain with inline".into(),
            text_body: "See attachment".into(),
            html_body: None,
            attachments: vec![OutgoingAttachment {
                filename: "chart.png".into(),
                content_type: "image/png".into(),
                bytes: vec![0x89, 0x50, 0x4e, 0x47],
                content_id: Some("chart1@local".into()),
                is_inline: true,
            }],
            ..OutgoingEmail::default()
        })
        .expect("build plain with inline");
        let plain_raw = plain_msg.formatted();
        let plain_parsed = parse_eml_bytes(
            &plain_raw,
            ParseEmlParams {
                id: "m_plain".into(),
                account_id: "acc1",
                folder_id: "sent",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/Sent/2026-12/2_m_plain.eml".into(),
                content_sha256: "sha".into(),
                is_read: true,
                is_starred: false,
            },
        );
        assert_eq!(plain_parsed.attachments.len(), 1);
        assert_eq!(plain_parsed.attachments[0].filename, "chart.png");

        let parsed = parse_eml_bytes(
            &raw_bytes,
            ParseEmlParams {
                id: "m_out".into(),
                account_id: "acc1",
                folder_id: "sent",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/Sent/2026-12/1_m_out.eml".into(),
                content_sha256: "sha".into(),
                is_read: true,
                is_starred: false,
            },
        );
        assert_eq!(parsed.header.rfc_message_id.as_deref(), Some("<reply-99@qq.com>"));
        assert_eq!(parsed.header.in_reply_to.as_deref(), Some("<root@qq.com>"));
        assert!(parsed.attachments.iter().any(|a| a.filename == "budget.pdf"));
        assert!(parsed.attachments.iter().any(|a| a.content_id.as_deref() == Some("shot1@rustyfox.local")));
        let budget_idx = parsed
            .attachments
            .iter()
            .find(|a| a.filename == "budget.pdf")
            .unwrap()
            .part_index;
        let (fname, att_bytes) = extract_attachment_bytes(&raw_bytes, budget_idx).expect("extract att");
        assert_eq!(fname, "budget.pdf");
        assert_eq!(att_bytes, b"%PDF-1.4\n");
    }

    async fn spawn_mock_smtp_server(
        reject_rcpt: Option<&'static str>,
    ) -> (std::net::SocketAddr, tokio::sync::oneshot::Receiver<(Vec<String>, String)>) {
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"220 mock.rustyfox.local ESMTP ready\r\n").await;
            let mut cmds = Vec::new();
            let mut body = String::new();
            let mut in_data = false;
            let mut line = String::new();
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                if in_data {
                    if line == ".\r\n" || line == ".\n" {
                        in_data = false;
                        let _ = wr.write_all(b"250 2.0.0 Ok: queued\r\n").await;
                    } else {
                        body.push_str(&line);
                    }
                    continue;
                }
                let trimmed = line.trim().to_string();
                let upper = trimmed.to_ascii_uppercase();
                cmds.push(trimmed);
                if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                    let _ = wr.write_all(b"250-mock.rustyfox.local\r\n250 8BITMIME\r\n").await;
                } else if upper.starts_with("MAIL FROM:") {
                    let _ = wr.write_all(b"250 2.1.0 Ok\r\n").await;
                } else if upper.starts_with("RCPT TO:") {
                    if let Some(err_msg) = reject_rcpt {
                        let _ = wr.write_all(format!("{err_msg}\r\n").as_bytes()).await;
                    } else {
                        let _ = wr.write_all(b"250 2.1.5 Ok\r\n").await;
                    }
                } else if upper == "DATA" {
                    in_data = true;
                    let _ = wr.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n").await;
                } else if upper == "QUIT" {
                    let _ = wr.write_all(b"221 2.0.0 Bye\r\n").await;
                    break;
                } else {
                    let _ = wr.write_all(b"250 Ok\r\n").await;
                }
            }
            let _ = tx.send((cmds, body));
        });
        (addr, rx)
    }

    #[tokio::test]
    async fn loopback_smtp_delivery_preserves_bcc_in_envelope_only() {
        let (addr, rx) = spawn_mock_smtp_server(None).await;
        let raw = send_email_to_plaintext_sink(
            "127.0.0.1",
            addr.port(),
            &OutgoingEmail {
                from: "Alice <alice@qq.com>".into(),
                to: vec!["Bob <bob@163.com>".into()],
                cc: vec![],
                bcc: vec!["Secret Audit <audit@company.com>".into()],
                subject: "Loopback SMTP 验证".into(),
                text_body: "测试内容".into(),
                ..OutgoingEmail::default()
            },
        )
        .await
        .expect("smtp delivery ok");
        assert!(!raw.is_empty());

        let (cmds, data_body) = rx.await.expect("server transcript");
        assert!(cmds.iter().any(|c| c.contains("bob@163.com")));
        assert!(cmds.iter().any(|c| c.contains("audit@company.com")));
        assert!(!data_body.contains("audit@company.com"));
        assert!(data_body.contains("From: Alice <alice@qq.com>"));
    }

    #[tokio::test]
    async fn loopback_smtp_550_rejection_propagates_transport_error() {
        let (addr, _rx) = spawn_mock_smtp_server(Some("550 5.1.1 User unknown")).await;
        let err = send_email_to_plaintext_sink(
            "127.0.0.1",
            addr.port(),
            &OutgoingEmail {
                from: "Alice <alice@qq.com>".into(),
                to: vec!["missing@example.com".into()],
                subject: "Should fail".into(),
                text_body: "body".into(),
                ..OutgoingEmail::default()
            },
        )
        .await
        .expect_err("550 must return SmtpError::Transport");

        match err {
            SmtpError::Transport(msg) => assert!(msg.contains("550") || msg.contains("User unknown"), "got {msg}"),
            other => panic!("expected Transport error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn loopback_smtp_probe_succeeds_and_closed_port_fails() {
        let (addr, _rx) = spawn_mock_smtp_server(None).await;
        probe_smtp_plaintext_sink("127.0.0.1", addr.port())
            .await
            .expect("mock smtp NOOP should pass test_connection");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(probe_smtp_plaintext_sink("127.0.0.1", closed_port).await.is_err());

        let mut empty_acct = Account::new_local_archive("a", "A");
        empty_acct.smtp_host = String::new();
        assert!(probe_smtp_tls(&empty_acct, "pw").await.is_err());
    }

    #[test]
    fn builds_smtp_tls_params_from_windows_native_roots() {
        let params = build_smtp_tls_params("smtp.example.com").expect("native cert TLS params");
        assert_eq!(params.domain(), "smtp.example.com");
    }

    #[test]
    fn smtp_host_override_accepts_only_loopback() {
        assert!(is_loopback_smtp_host("127.0.0.1"));
        assert!(is_loopback_smtp_host("127.0.0.42"));
        assert!(is_loopback_smtp_host("::1"));
        assert!(is_loopback_smtp_host("[::1]"));
        assert!(is_loopback_smtp_host("localhost"));
        assert!(is_loopback_smtp_host("LOCALHOST"));
        assert!(!is_loopback_smtp_host("evil.example.com"));
        assert!(!is_loopback_smtp_host("192.168.1.10"));
        assert!(!is_loopback_smtp_host("10.0.0.1"));
        assert!(!is_loopback_smtp_host("8.8.8.8"));
        assert!(!is_loopback_smtp_host(""));
    }

    #[test]
    fn rich_business_signature_mime_deduplicates_cid_and_round_trips_cleanly() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&120u32.to_be_bytes());
        png.extend_from_slice(&40u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);

        let cid = "siglogo_abc@rustyfox.local";
        let sig_html = format!(
            r##"<p>Please review the attached schedule.</p><div><table cellpadding="0" cellspacing="0" border="0" bgcolor="#ffffff"><tr><td valign="top"><img src="cid:{cid}" width="120" height="40" alt="Northstar"></td><td style="padding-left:14px; color:#1f2937;"><b>Lin Chen</b><br><a href="https://northstar.example.com">northstar.example.com</a></td></tr></table></div>"##
        );
        let text_body = "Please review the attached schedule.\n\nLin Chen\nnorthstar.example.com";

        // Intentionally pass duplicate inline attachments with same CID (different case/brackets)
        let msg = build_mime_message(&OutgoingEmail {
            from: "Lin Chen <lin@northstar.example.com>".into(),
            to: vec!["Alex Rivera <alex@beacon.example.com>".into()],
            subject: "Q2 Schedule".into(),
            text_body: text_body.into(),
            html_body: Some(sig_html),
            attachments: vec![
                OutgoingAttachment {
                    filename: "logo.png".into(),
                    content_type: "image/png".into(),
                    bytes: png.clone(),
                    content_id: Some(cid.into()),
                    is_inline: true,
                },
                OutgoingAttachment {
                    filename: "logo-dup.png".into(),
                    content_type: "image/png".into(),
                    bytes: png.clone(),
                    content_id: Some(format!("<{}>", cid.to_uppercase())),
                    is_inline: true,
                },
            ],
            ..OutgoingEmail::default()
        })
        .expect("build business signature mime");

        let raw_bytes = msg.formatted();
        let raw_str = String::from_utf8_lossy(&raw_bytes);
        assert!(raw_str.contains("multipart/alternative"));
        assert!(raw_str.contains("multipart/related"));
        assert!(!raw_str.contains("multipart/mixed"));

        let parsed = parse_eml_bytes(
            &raw_bytes,
            ParseEmlParams {
                id: "m_sig_e2e".into(),
                account_id: "acc_sig",
                folder_id: "sent",
                imap_uid: None,
                eml_rel_path: "Mail/acc_sig/Sent/2026-12/sig.eml".into(),
                content_sha256: "sha".into(),
                is_read: true,
                is_starred: false,
            },
        );
        assert!(!parsed.header.has_attachment, "inline logo must not flag has_attachment");
        assert_eq!(parsed.attachments.len(), 1, "duplicate CID logo must be attached once");
        assert!(parsed.attachments[0].is_inline);
        assert_eq!(
            parsed.attachments[0]
                .content_id
                .as_deref()
                .map(|c| c.trim_matches(['<', '>'])),
            Some(cid)
        );
        let (_, extracted_bytes) =
            extract_attachment_bytes(&raw_bytes, parsed.attachments[0].part_index)
                .expect("extract inline png");
        assert_eq!(extracted_bytes, png);

        let parsed_html = parsed.html_body.as_deref().expect("html body");
        assert!(parsed_html.contains(r#"cellpadding="0""#));
        assert!(parsed_html.contains(r#"width="120""#));
        assert!(parsed_html.contains(r#"height="40""#));
        assert!(parsed_html.contains(&format!("cid:{cid}")));
        assert!(parsed_html.contains("https://northstar.example.com"));
        assert!(parsed.text_body.contains("Lin Chen"));
        assert!(parsed.text_body.contains("northstar.example.com"));
    }
}
