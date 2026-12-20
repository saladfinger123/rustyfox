use std::{net::IpAddr, time::Duration};

use base64::Engine;
use rustls::pki_types::ServerName;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_rustls::TlsConnector;

use crate::tls::build_client_config;

const MAX_REMOTE_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const REMOTE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 3;

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_documentation()
                || (oct[0] == 100 && (64..=127).contains(&oct[1])) // CGNAT 100.64.0.0/10
                || oct[0] == 0)
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 Unique Local
                || (seg0 & 0xffc0) == 0xfe80) // fe80::/10 Link-Local
        }
    }
}

struct ParsedHttpUrl {
    is_https: bool,
    host: String,
    port: u16,
    path_and_query: String,
    host_header: String,
}

fn parse_http_url(raw: &str) -> Result<ParsedHttpUrl, String> {
    let trimmed = raw.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
        (true, &trimmed[8..])
    } else if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        (false, &trimmed[7..])
    } else {
        return Err("Only http:// and https:// remote images are supported".to_string());
    };

    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') || authority.chars().any(char::is_whitespace) {
        return Err("Invalid remote image URL authority".to_string());
    }

    let (host, port) = if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            return Err("Malformed IPv6 host".to_string());
        };
        let host_part = &authority[1..end];
        let after = &authority[end + 1..];
        let port = if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>().map_err(|_| "Invalid port")?
        } else if after.is_empty() {
            if is_https { 443 } else { 80 }
        } else {
            return Err("Invalid authority suffix".to_string());
        };
        (host_part.to_string(), port)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let port = p_str.parse::<u16>().map_err(|_| "Invalid port")?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), if is_https { 443 } else { 80 })
    };

    if host.is_empty() {
        return Err("Missing remote host".to_string());
    }
    Ok(ParsedHttpUrl {
        is_https,
        host,
        port,
        path_and_query: path_and_query.to_string(),
        host_header: authority.to_string(),
    })
}

fn decode_chunked_body(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let Some(rel_crlf) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Err("Malformed chunked HTTP body".to_string());
        };
        let size_line = std::str::from_utf8(&raw[pos..pos + rel_crlf])
            .map_err(|_| "Non-UTF8 chunk size")?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let chunk_len = usize::from_str_radix(size_line, 16)
            .map_err(|_| "Invalid chunk size".to_string())?;
        pos += rel_crlf + 2;
        if chunk_len == 0 {
            break;
        }
        if pos + chunk_len > raw.len() || out.len() + chunk_len > MAX_REMOTE_IMAGE_BYTES {
            return Err("Chunked remote image exceeds size cap or truncated".to_string());
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
        if raw.get(pos..pos + 2) == Some(b"\r\n") {
            pos += 2;
        }
    }
    Ok(out)
}

/// Fetch an external `http(s)` image over pure-Rust `rustls` with SSRF private-IP blocking
/// and strict `image/*` validation (blocking `image/svg+xml`), returning a `data:` URI.
pub async fn fetch_remote_image_data_uri(raw_url: &str) -> Result<String, String> {
    let mut current_url = raw_url.trim().to_string();

    for _ in 0..=MAX_REDIRECTS {
        let parsed = parse_http_url(&current_url)?;
        let addrs: Vec<_> = timeout(
            REMOTE_TIMEOUT,
            lookup_host((parsed.host.as_str(), parsed.port)),
        )
        .await
        .map_err(|_| "DNS lookup timed out".to_string())?
        .map_err(|e| format!("DNS lookup failed: {e}"))?
        .collect();

        let target_addr = addrs
            .into_iter()
            .find(|sa| is_public_ip(sa.ip()))
            .ok_or_else(|| format!("Blocked non-public remote host: {}", parsed.host))?;

        let tcp = timeout(REMOTE_TIMEOUT, TcpStream::connect(target_addr))
            .await
            .map_err(|_| "Remote image connect timed out".to_string())?
            .map_err(|e| format!("Connect failed: {e}"))?;

        let req = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: RustyFox/0.1\r\nAccept: image/png,image/jpeg,image/gif,image/webp,image/*;q=0.8\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n",
            parsed.path_and_query, parsed.host_header
        );

        let mut buf = Vec::new();
        if parsed.is_https {
            let tls_cfg = build_client_config().map_err(|e| e.to_string())?;
            let server_name = ServerName::try_from(parsed.host.clone())
                .map_err(|_| format!("Invalid TLS SNI host: {}", parsed.host))?;
            let mut tls = timeout(REMOTE_TIMEOUT, TlsConnector::from(tls_cfg).connect(server_name, tcp))
                .await
                .map_err(|_| "TLS handshake timed out".to_string())?
                .map_err(|e| format!("TLS failed: {e}"))?;
            tls.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
            tls.flush().await.map_err(|e| e.to_string())?;
            let mut limited = tls.take((MAX_REMOTE_IMAGE_BYTES + 64 * 1024) as u64);
            timeout(REMOTE_TIMEOUT, limited.read_to_end(&mut buf))
                .await
                .map_err(|_| "Remote image read timed out".to_string())?
                .map_err(|e| e.to_string())?;
        } else {
            let mut tcp = tcp;
            tcp.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
            tcp.flush().await.map_err(|e| e.to_string())?;
            let mut limited = tcp.take((MAX_REMOTE_IMAGE_BYTES + 64 * 1024) as u64);
            timeout(REMOTE_TIMEOUT, limited.read_to_end(&mut buf))
                .await
                .map_err(|_| "Remote image read timed out".to_string())?
                .map_err(|e| e.to_string())?;
        }

        let Some(sep) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return Err("Malformed HTTP response".to_string());
        };
        let header_str = String::from_utf8_lossy(&buf[..sep]);
        let status: u16 = header_str
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = header_str
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.trim().eq_ignore_ascii_case("location") {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                })
                .ok_or_else(|| "Redirect missing Location header".to_string())?;
            current_url = loc;
            continue;
        }
        if status != 200 {
            return Err(format!("Remote image returned HTTP {status}"));
        }

        let mut content_type = "application/octet-stream".to_string();
        let mut is_chunked = false;
        for line in header_str.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-type") {
                    content_type = v.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
                } else if k.trim().eq_ignore_ascii_case("transfer-encoding")
                    && v.to_ascii_lowercase().contains("chunked")
                {
                    is_chunked = true;
                }
            }
        }

        if !content_type.starts_with("image/") || content_type == "image/svg+xml" {
            return Err(format!("Rejected non-raster image Content-Type: {content_type}"));
        }

        let raw_body = &buf[sep + 4..];
        let body = if is_chunked {
            decode_chunked_body(raw_body)?
        } else {
            raw_body.to_vec()
        };
        if body.is_empty() || body.len() > MAX_REMOTE_IMAGE_BYTES {
            return Err("Remote image empty or exceeds 5 MB limit".to_string());
        }

        let encoded = base64::engine::general_purpose::STANDARD.encode(&body);
        return Ok(format!("data:{content_type};base64,{encoded}"));
    }

    Err("Too many HTTP redirects".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn ssrf_guard_blocks_loopback_private_link_local_and_allows_public() {
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(172, 16, 1, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
        assert!(!is_public_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!is_public_ip(IpAddr::V6("fc00::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("fe80::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("::ffff:127.0.0.1".parse().unwrap())));

        assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
        assert!(is_public_ip(IpAddr::V6("2606:2800:220:1:248:1893:25c8:1946".parse().unwrap())));
    }
}
