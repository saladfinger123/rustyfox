use std::time::Duration;

use async_imap::Client;
use futures_util::TryStreamExt;
use rustls::pki_types::ServerName;
use rustyfox_core::{
    mime::{decode_mutf7_folder, infer_folder_role},
    model::{Account, FolderRole},
};
use thiserror::Error;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::tls::{TlsError, build_client_config};

#[derive(Debug, Error)]
pub enum ImapError {
    #[error("tls error: {0}")]
    Tls(#[from] TlsError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid server name '{0}'")]
    InvalidServerName(String),
    #[error("imap protocol error: {0}")]
    Protocol(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredFolder {
    pub imap_name: String,
    pub display_name: String,
    pub role: FolderRole,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapProbeReport {
    pub capabilities: Vec<String>,
    pub id_handshake_sent: bool,
    pub folders: Vec<DiscoveredFolder>,
    pub idle_supported: bool,
}

/// Probe a live implicit-TLS IMAP server (e.g., imap.qq.com:993, imap.163.com:993, imap.gmail.com:993)
/// verifying pure-Rust TLS, RFC 2971 ID handshake, Modified UTF-7 folder listing, and IDLE capability.
pub async fn probe_imap_tls(account: &Account, password: &str) -> Result<ImapProbeReport, ImapError> {
    let tls_cfg = build_client_config()?;
    let tcp = TcpStream::connect((account.imap_host.as_str(), account.imap_port)).await?;
    let server_name = ServerName::try_from(account.imap_host.clone())
        .map_err(|_| ImapError::InvalidServerName(account.imap_host.clone()))?;
    let tls_stream = TlsConnector::from(tls_cfg)
        .connect(server_name, tcp)
        .await?;
    let client = Client::new(tls_stream);
    run_probe_on_client(client, &account.username, password, account.send_imap_id).await
}

/// Probe over any async stream (used both by live TLS connections and loopback integration tests).
pub async fn run_probe_on_client<T>(
    mut client: Client<T>,
    username: &str,
    password: &str,
    send_imap_id: bool,
) -> Result<ImapProbeReport, ImapError>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let _greeting = client
        .read_response()
        .await
        .map_err(|e| ImapError::Protocol(format!("greeting failed: {e}")))?;

    let mut session = client
        .login(username, password)
        .await
        .map_err(|(e, _)| ImapError::Protocol(format!("login failed: {e}")))?;

    let caps = session
        .capabilities()
        .await
        .map_err(|e| ImapError::Protocol(format!("capability failed: {e}")))?;
    let capabilities: Vec<String> = caps.iter().map(|c| format!("{c:?}")).collect();
    let idle_supported = caps.has_str("IDLE");

    let mut id_handshake_sent = false;
    if send_imap_id || caps.has_str("ID") {
        let _ = session
            .id([
                ("name", Some("RustyFox")),
                ("version", Some("0.1.0")),
                ("vendor", Some("RustyFox")),
            ])
            .await
            .map_err(|e| ImapError::Protocol(format!("RFC 2971 ID failed: {e}")))?;
        id_handshake_sent = true;
    }

    let raw_folders: Vec<_> = {
        let stream = session
            .list(Some(""), Some("*"))
            .await
            .map_err(|e| ImapError::Protocol(format!("LIST failed: {e}")))?;
        stream
            .try_collect()
            .await
            .map_err(|e| ImapError::Protocol(format!("LIST collect failed: {e}")))?
    };

    let mut folders = Vec::with_capacity(raw_folders.len());
    for name in raw_folders {
        let imap_name = name.name().to_string();
        let display_name = decode_mutf7_folder(&imap_name);
        let attr_strs: Vec<String> = name.attributes().iter().map(|a| format!("{a:?}")).collect();
        let attr_refs: Vec<&str> = attr_strs.iter().map(String::as_str).collect();
        let role = infer_folder_role(&display_name, &attr_refs);
        folders.push(DiscoveredFolder {
            imap_name,
            display_name,
            role,
        });
    }

    let _ = session.logout().await;

    Ok(ImapProbeReport {
        capabilities,
        id_handshake_sent,
        folders,
        idle_supported,
    })
}

/// Verify IMAP IDLE round-trip (enter IDLE, wait for server push or timeout, send DONE, recover session).
pub async fn probe_idle_once<T>(
    mut client: Client<T>,
    username: &str,
    password: &str,
    send_imap_id: bool,
    wait_timeout: Duration,
) -> Result<bool, ImapError>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let _ = client
        .read_response()
        .await
        .map_err(|e| ImapError::Protocol(format!("greeting failed: {e}")))?;
    let mut session = client
        .login(username, password)
        .await
        .map_err(|(e, _)| ImapError::Protocol(format!("login failed: {e}")))?;

    if send_imap_id {
        let _ = session
            .id([("name", Some("RustyFox")), ("version", Some("0.1.0"))])
            .await
            .map_err(|e| ImapError::Protocol(format!("ID failed: {e}")))?;
    }

    session
        .select("INBOX")
        .await
        .map_err(|e| ImapError::Protocol(format!("SELECT INBOX failed: {e}")))?;

    let mut idle = session.idle();
    idle.init()
        .await
        .map_err(|e| ImapError::Protocol(format!("IDLE init failed: {e}")))?;

    let (idle_wait, _interrupt) = idle.wait_with_timeout(wait_timeout);
    let outcome = idle_wait
        .await
        .map_err(|e| ImapError::Protocol(format!("IDLE wait failed: {e}")))?;
    let got_update = matches!(outcome, async_imap::extensions::idle::IdleResponse::NewData(_));

    let mut session = idle
        .done()
        .await
        .map_err(|e| ImapError::Protocol(format!("IDLE DONE failed: {e}")))?;
    let _ = session.logout().await;
    Ok(got_update)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    /// Loopback mock IMAP server enforcing NetEase-style RFC 2971 ID before SELECT/LIST,
    /// returning Modified UTF-7 Chinese folders, and pushing an IDLE update.
    async fn spawn_mock_imap_server(push_idle_exists: bool) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr
                .write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE ID] RustyFox Mock IMAP ready\r\n")
                .await;

            let mut id_received = false;
            let mut line = String::new();
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                let mut parts = trimmed.splitn(3, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();

                match cmd.as_str() {
                    "LOGIN" => {
                        let _ = wr.write_all(format!("{tag} OK LOGIN completed\r\n").as_bytes()).await;
                    }
                    "CAPABILITY" => {
                        let _ = wr
                            .write_all(
                                format!("* CAPABILITY IMAP4rev1 IDLE ID\r\n{tag} OK CAPABILITY completed\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    }
                    "ID" => {
                        id_received = true;
                        let _ = wr
                            .write_all(
                                format!("* ID (\"name\" \"Mock163\")\r\n{tag} OK ID completed\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    }
                    "LIST" => {
                        if !id_received {
                            let _ = wr
                                .write_all(format!("{tag} NO Unsafe Login. Please send ID first\r\n").as_bytes())
                                .await;
                            continue;
                        }
                        let resp = format!(
                            "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
                             * LIST (\\HasNoChildren \\Sent) \"/\" \"&XfJT0ZAB-\"\r\n\
                             * LIST (\\HasNoChildren \\Drafts) \"/\" \"&g0l6P3ux-\"\r\n\
                             * LIST (\\HasNoChildren \\Trash) \"/\" \"&XfJSIJZk-\"\r\n\
                             {tag} OK LIST completed\r\n"
                        );
                        let _ = wr.write_all(resp.as_bytes()).await;
                    }
                    "SELECT" => {
                        if !id_received {
                            let _ = wr
                                .write_all(format!("{tag} NO Unsafe Login\r\n").as_bytes())
                                .await;
                            continue;
                        }
                        let resp = format!(
                            "* 1 EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY 42] UIDs valid\r\n{tag} OK [READ-WRITE] SELECT completed\r\n"
                        );
                        let _ = wr.write_all(resp.as_bytes()).await;
                    }
                    "IDLE" => {
                        let _ = wr.write_all(b"+ idling\r\n").await;
                        if push_idle_exists {
                            tokio::time::sleep(Duration::from_millis(30)).await;
                            let _ = wr.write_all(b"* 2 EXISTS\r\n").await;
                        }
                        // Wait for DONE
                        let mut done_line = String::new();
                        let _ = reader.read_line(&mut done_line).await;
                        let _ = wr
                            .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
                            .await;
                    }
                    "LOGOUT" => {
                        let _ = wr
                            .write_all(format!("* BYE logging out\r\n{tag} OK LOGOUT completed\r\n").as_bytes())
                            .await;
                        break;
                    }
                    _ => {
                        let _ = wr.write_all(format!("{tag} OK ignored\r\n").as_bytes()).await;
                    }
                }
            }
        });
        addr
    }

    #[tokio::test]
    async fn verifies_rfc2971_id_and_mutf7_folders() {
        let addr = spawn_mock_imap_server(false).await;
        let stream = TcpStream::connect(addr).await.expect("connect");
        let client = Client::new(stream);
        let report = run_probe_on_client(client, "user@163.com", "secret", true)
            .await
            .expect("probe ok");

        assert!(report.id_handshake_sent);
        assert!(report.idle_supported);
        assert_eq!(report.folders.len(), 4);
        assert_eq!(report.folders[0].display_name, "INBOX");
        assert_eq!(report.folders[1].display_name, "已发送");
        assert_eq!(report.folders[1].role, FolderRole::Sent);
        assert_eq!(report.folders[2].display_name, "草稿箱");
        assert_eq!(report.folders[2].role, FolderRole::Drafts);
        assert_eq!(report.folders[3].display_name, "已删除");
        assert_eq!(report.folders[3].role, FolderRole::Trash);
    }

    #[tokio::test]
    async fn verifies_imap_idle_push_and_done_recovery() {
        let addr = spawn_mock_imap_server(true).await;
        let stream = TcpStream::connect(addr).await.expect("connect");
        let client = Client::new(stream);
        let got_push = probe_idle_once(client, "user@163.com", "secret", true, Duration::from_secs(2))
            .await
            .expect("idle probe");
        assert!(got_push);
    }

    #[test]
    fn builds_windows_native_rustls_client_config() {
        let cfg = build_client_config().expect("windows native rustls root store");
        assert!(!cfg.alpn_protocols.contains(&b"invalid".to_vec()));
    }
}
