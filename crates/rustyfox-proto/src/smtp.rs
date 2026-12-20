use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, MultiPart, SinglePart, header::ContentType},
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

#[derive(Debug, Clone)]
pub struct OutgoingEmail {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub text_body: String,
    pub html_body: Option<String>,
}

pub fn build_mime_message(mail: &OutgoingEmail) -> Result<Message, SmtpError> {
    let from_mb: Mailbox = mail
        .from
        .parse()
        .map_err(|e: lettre::address::AddressError| SmtpError::InvalidMailbox(mail.from.clone(), e.to_string()))?;
    let mut builder = Message::builder().from(from_mb).subject(&mail.subject);
    for rcpt in &mail.to {
        let mb: Mailbox = rcpt
            .parse()
            .map_err(|e: lettre::address::AddressError| SmtpError::InvalidMailbox(rcpt.clone(), e.to_string()))?;
        builder = builder.to(mb);
    }
    for rcpt in &mail.cc {
        let mb: Mailbox = rcpt
            .parse()
            .map_err(|e: lettre::address::AddressError| SmtpError::InvalidMailbox(rcpt.clone(), e.to_string()))?;
        builder = builder.cc(mb);
    }

    match &mail.html_body {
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
    }
}

/// Send an email via `lettre` over pure-Rust `rustls`.
/// Honors `SMTP_HOST` / `SMTP_PORT` env override when pointing at `rust-anything --effects smtp` local sink.
pub async fn send_email(
    account: &Account,
    password: &str,
    mail: &OutgoingEmail,
) -> Result<(), SmtpError> {
    let msg = build_mime_message(mail)?;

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
        return Ok(());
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_utf8_cjk_multipart_alternative_mime() {
        let msg = build_mime_message(&OutgoingEmail {
            from: "Alice <alice@qq.com>".into(),
            to: vec!["Bob <bob@163.com>".into()],
            cc: vec![],
            subject: "2026年财务发票核对".into(),
            text_body: "请查收正文内容。".into(),
            html_body: Some("<p>请查收<b>正文内容</b>。</p>".into()),
        })
        .expect("build mime");
        let raw = String::from_utf8(msg.formatted()).expect("utf8 mime");
        assert!(raw.contains("multipart/alternative"));
        assert!(raw.contains("From: Alice <alice@qq.com>"));
        assert!(raw.contains("To: Bob <bob@163.com>"));
    }
}
