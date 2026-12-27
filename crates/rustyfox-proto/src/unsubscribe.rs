use std::{net::IpAddr, time::Duration};

use rustls::pki_types::ServerName;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_rustls::TlsConnector;

use crate::{
    remote_img::{is_public_ip, parse_http_url},
    tls::build_client_config,
};

const UNSUBSCRIBE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
const ONE_CLICK_BODY: &str = "List-Unsubscribe=One-Click";

/// Extract the validated lowercase host for an `https://` RFC 8058 unsubscribe URL.
pub fn extract_https_domain(raw_url: &str) -> Option<String> {
    let parsed = parse_http_url(raw_url).ok()?;
    if !parsed.is_https {
        return None;
    }
    Some(parsed.host.to_ascii_lowercase())
}

async fn send_one_click_unsubscribe_with_ip_guard<F>(
    raw_url: &str,
    ip_allowed: F,
    require_https: bool,
) -> Result<u16, String>
where
    F: Fn(IpAddr) -> bool,
{
    let parsed = parse_http_url(raw_url)?;
    if require_https && !parsed.is_https {
        return Err("RFC 8058 one-click unsubscribe requires https://".to_string());
    }

    let addrs: Vec<_> = timeout(
        UNSUBSCRIBE_TIMEOUT,
        lookup_host((parsed.host.as_str(), parsed.port)),
    )
    .await
    .map_err(|_| "DNS lookup timed out".to_string())?
    .map_err(|e| format!("DNS lookup failed: {e}"))?
    .collect();

    let target_addr = addrs
        .into_iter()
        .find(|sa| ip_allowed(sa.ip()))
        .ok_or_else(|| format!("Blocked non-public unsubscribe host: {}", parsed.host))?;

    let tcp = timeout(UNSUBSCRIBE_TIMEOUT, TcpStream::connect(target_addr))
        .await
        .map_err(|_| "Unsubscribe connect timed out".to_string())?
        .map_err(|e| format!("Connect failed: {e}"))?;

    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: RustyFox/0.1\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        parsed.path_and_query,
        parsed.host_header,
        ONE_CLICK_BODY.len(),
        ONE_CLICK_BODY
    );

    let mut buf = Vec::new();
    if parsed.is_https {
        let tls_cfg = build_client_config().map_err(|e| e.to_string())?;
        let server_name = ServerName::try_from(parsed.host.clone())
            .map_err(|_| format!("Invalid TLS SNI host: {}", parsed.host))?;
        let mut tls = timeout(UNSUBSCRIBE_TIMEOUT, TlsConnector::from(tls_cfg).connect(server_name, tcp))
            .await
            .map_err(|_| "TLS handshake timed out".to_string())?
            .map_err(|e| format!("TLS failed: {e}"))?;
        tls.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        tls.flush().await.map_err(|e| e.to_string())?;
        let mut limited = tls.take(MAX_RESPONSE_BYTES);
        match timeout(UNSUBSCRIBE_TIMEOUT, limited.read_to_end(&mut buf))
            .await
            .map_err(|_| "Unsubscribe response timed out".to_string())?
        {
            Ok(_) => {}
            // Tolerate HTTPS servers that close TCP without sending TLS `close_notify`.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && buf.contains(&b'\n') => {}
            Err(e) => return Err(e.to_string()),
        }
    } else {
        let mut tcp = tcp;
        tcp.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        tcp.flush().await.map_err(|e| e.to_string())?;
        let mut limited = tcp.take(MAX_RESPONSE_BYTES);
        timeout(UNSUBSCRIBE_TIMEOUT, limited.read_to_end(&mut buf))
            .await
            .map_err(|_| "Unsubscribe response timed out".to_string())?
            .map_err(|e| e.to_string())?;
    }

    let first_line = buf
        .split(|&b| b == b'\n')
        .next()
        .map(String::from_utf8_lossy)
        .unwrap_or_default();
    let status: u16 = first_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "Malformed HTTP response".to_string())?;

    // Strictly do NOT follow redirects per RFC 8058 safety boundary.
    if (200..300).contains(&status) {
        Ok(status)
    } else {
        Err(format!("Unsubscribe request rejected with HTTP {status}"))
    }
}

/// Send a single RFC 8058 One-Click `POST` over pure-Rust `rustls` with SSRF blocking,
/// strict `https://` enforcement, and zero redirect following. Succeeds only on HTTP `2xx`.
pub async fn send_one_click_unsubscribe(raw_url: &str) -> Result<u16, String> {
    send_one_click_unsubscribe_with_ip_guard(raw_url, is_public_ip, true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn extract_https_domain_requires_https() {
        assert_eq!(
            extract_https_domain("https://Mail.Example.COM/unsub?t=1").as_deref(),
            Some("mail.example.com")
        );
        assert!(extract_https_domain("http://example.com/unsub").is_none());
        assert!(extract_https_domain("mailto:unsub@example.com").is_none());
    }

    #[tokio::test]
    async fn enforces_https_ssrf_post_body_no_redirect_and_2xx_only() {
        assert!(send_one_click_unsubscribe("http://example.com/unsub").await.is_err());
        let ssrf_err = send_one_click_unsubscribe("https://127.0.0.1:443/unsub")
            .await
            .unwrap_err();
        assert!(ssrf_err.contains("Blocked non-public"));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut seen_requests = Vec::new();
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                seen_requests.push(req.clone());
                let resp = match path {
                    "/ok" => "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    "/redir" => "HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    _ => "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                };
                let _ = socket.write_all(resp.as_bytes()).await;
            }
            seen_requests
        });

        let ok = send_one_click_unsubscribe_with_ip_guard(
            &format!("http://{addr}/ok"),
            |_| true,
            false,
        )
        .await
        .expect("200 should succeed");
        assert_eq!(ok, 200);

        let redir_err = send_one_click_unsubscribe_with_ip_guard(
            &format!("http://{addr}/redir"),
            |_| true,
            false,
        )
        .await
        .unwrap_err();
        assert!(redir_err.contains("302"));

        let err500 = send_one_click_unsubscribe_with_ip_guard(
            &format!("http://{addr}/fail"),
            |_| true,
            false,
        )
        .await
        .unwrap_err();
        assert!(err500.contains("500"));

        let reqs = server.await.unwrap();
        assert_eq!(reqs.len(), 3, "must not follow 302 redirect");
        assert!(reqs[0].starts_with("POST /ok HTTP/1.1\r\n"));
        assert!(reqs[0].to_ascii_lowercase().contains("content-type: application/x-www-form-urlencoded"));
        assert!(reqs[0].ends_with("List-Unsubscribe=One-Click"));
    }
}
