use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType},
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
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
    for reference in &mail.references {
        if !reference.trim().is_empty() {
            builder = builder.references(reference.trim().to_string());
        }
    }
    if let Some(ref mid) = mail.message_id
        && !mid.trim().is_empty()
    {
        builder = builder.message_id(Some(mid.trim().to_string()));
    }

    let (inline_atts, regular_atts): (Vec<&OutgoingAttachment>, Vec<&OutgoingAttachment>) = mail
        .attachments
        .iter()
        .partition(|att| att.is_inline && att.content_id.as_deref().is_some_and(|c| !c.trim().is_empty()));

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
            let alt = MultiPart::alternative()
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_PLAIN)
                        .body(mail.text_body.clone()),
                )
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_HTML)
                        .body(html.clone()),
                );
            let mut related = MultiPart::related().multipart(alt);
            for att in &inline_atts {
                let ct = ContentType::parse(&att.content_type).unwrap_or_else(|_| {
                    ContentType::parse("application/octet-stream").expect("fallback ct")
                });
                let cid = att
                    .content_id
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['<', '>'])
                    .to_string();
                let part = Attachment::new_inline(cid).body(att.bytes.clone(), ct);
                related = related.singlepart(part);
            }
            Some(related)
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

/// Send an email via `lettre` over pure-Rust `rustls` and return the exact RFC 5322 bytes sent.
/// Honors `SMTP_HOST` / `SMTP_PORT` env override when pointing at `rust-anything --effects smtp` local sink.
pub async fn send_email(
    account: &Account,
    password: &str,
    mail: &OutgoingEmail,
) -> Result<Vec<u8>, SmtpError> {
    let msg = build_mime_message(mail)?;
    let raw_bytes = msg.formatted();

    if let (Ok(sink_host), Ok(sink_port_str)) = (std::env::var("SMTP_HOST"), std::env::var("SMTP_PORT"))
        && let Ok(sink_port) = sink_port_str.parse::<u16>()
    {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&sink_host)
            .port(sink_port)
            .build();
        transport
            .send(msg)
            .await
            .map_err(|e| SmtpError::Transport(e.to_string()))?;
        return Ok(raw_bytes);
    }

    let tls_params = TlsParameters::new(account.smtp_host.clone())
        .map_err(|e| SmtpError::Transport(e.to_string()))?;
    let tls = match account.smtp_tls {
        TlsMode::ImplicitTls => Tls::Wrapper(tls_params),
        TlsMode::StartTls => Tls::Required(tls_params),
    };
    let creds = Credentials::new(account.username.clone(), password.to_string());
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&account.smtp_host)
        .port(account.smtp_port)
        .tls(tls)
        .credentials(creds)
        .build();
    transport
        .send(msg)
        .await
        .map_err(|e| SmtpError::Transport(e.to_string()))?;
    Ok(raw_bytes)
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
        assert!(raw_text.contains("References:"));
        assert!(raw_text.contains("<root@qq.com>"));
        assert!(raw_text.contains("<prev@163.com>"));
        assert!(!raw_text.contains("audit@company.com"));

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
}
