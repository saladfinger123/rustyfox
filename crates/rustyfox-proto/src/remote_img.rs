use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    time::Duration,
};

use base64::Engine;
use futures_util::stream::{self, StreamExt};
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
                || (oct[0] == 192 && oct[1] == 0 && oct[2] == 0) // IETF Protocol Assignments 192.0.0.0/24
                || (oct[0] == 198 && (18..=19).contains(&oct[1])) // Benchmarking / local TUN 198.18.0.0/15
                || oct[0] >= 240 // Reserved 240.0.0.0/4
                || oct[0] == 0)
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let seg = v6.segments();
            // Allow only IANA Global Unicast (2000::/3), blocking NAT64 (64:ff9b::/96),
            // IPv4-compatible (::/96), ULA (fc00::/7), link-local (fe80::/10), site-local (fec0::/10), etc.
            if (seg[0] & 0xe000) != 0x2000 {
                return false;
            }
            let is_doc = seg[0] == 0x2001 && seg[1] == 0x0db8; // 2001:db8::/32
            let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000; // 2001::/32
            let is_6to4 = seg[0] == 0x2002; // 2002::/16 (embeds IPv4)
            let is_bench = seg[0] == 0x2001 && seg[1] == 0x0002 && seg[2] == 0x0000; // 2001:2::/48
            let is_orchid = seg[0] == 0x2001
                && ((seg[1] & 0xfff0) == 0x0010 || (seg[1] & 0xfff0) == 0x0020); // 2001:10::/28, 2001:20::/28
            !(is_doc || is_teredo || is_6to4 || is_bench || is_orchid)
        }
    }
}

pub(crate) struct ParsedHttpUrl {
    pub(crate) is_https: bool,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) path_and_query: String,
    pub(crate) host_header: String,
}

pub(crate) fn has_ctl_or_space(s: &str) -> bool {
    s.bytes().any(|b| b <= 0x20 || b == 0x7f)
}

fn sniff_raster_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub(crate) fn parse_http_url(raw: &str) -> Result<ParsedHttpUrl, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_ctl_or_space(trimmed) {
        return Err("Remote image URL is empty or contains control/whitespace characters".to_string());
    }
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else if trimmed
        .as_bytes()
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"https://"))
    {
        (true, &trimmed[8..])
    } else if trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"http://"))
    {
        (false, &trimmed[7..])
    } else {
        return Err("Only http:// and https:// remote images are supported".to_string());
    };

    let rest = rest.split('#').next().unwrap_or(rest);
    let slash_idx = rest.find('/');
    let query_idx = rest.find('?');
    let (authority, path_and_query) = match (slash_idx, query_idx) {
        (Some(si), Some(qi)) if qi < si => (&rest[..qi], format!("/{}", &rest[qi..])),
        (Some(si), _) => (&rest[..si], rest[si..].to_string()),
        (None, Some(qi)) => (&rest[..qi], format!("/{}", &rest[qi..])),
        (None, None) => (rest, "/".to_string()),
    };
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || has_ctl_or_space(authority)
    {
        return Err("Invalid remote image URL authority".to_string());
    }
    if !path_and_query.starts_with('/') || has_ctl_or_space(&path_and_query) {
        return Err("Invalid remote image URL path".to_string());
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
        path_and_query,
        host_header: authority.to_string(),
    })
}

fn has_explicit_scheme(loc: &str) -> bool {
    let before_delim = loc.split(['/', '?', '#']).next().unwrap_or("");
    let Some((scheme, _)) = before_delim.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn normalize_relative_path(base_path: &str, rel_path: &str) -> String {
    let (rel_only, rel_query) = match rel_path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rel_path, None),
    };
    let dir = match base_path.rfind('/') {
        Some(idx) => &base_path[..=idx],
        None => "/",
    };
    let mut segments: Vec<&str> = Vec::new();
    for seg in dir.split('/').chain(rel_only.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = if segments.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", segments.join("/"))
    };
    if rel_only.ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    if let Some(q) = rel_query {
        out.push('?');
        out.push_str(q);
    }
    out
}

fn resolve_redirect_url(base: &ParsedHttpUrl, location: &str) -> Result<String, String> {
    let loc = location.trim();
    if loc.is_empty() || has_ctl_or_space(loc) {
        return Err("Redirect Location header is empty or contains invalid characters".to_string());
    }
    let loc = loc.split('#').next().unwrap_or(loc);
    if loc.is_empty() {
        return Err("Redirect Location header is empty".to_string());
    }

    let scheme = if base.is_https { "https" } else { "http" };
    if loc
        .as_bytes()
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"https://"))
    {
        return Ok(loc.to_string());
    }
    if loc
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"http://"))
    {
        if base.is_https {
            return Err("Refusing HTTPS to HTTP redirect downgrade".to_string());
        }
        return Ok(loc.to_string());
    }
    if loc.starts_with("//") {
        return Ok(format!("{scheme}:{loc}"));
    }
    if has_explicit_scheme(loc) {
        // Return verbatim so parse_http_url rejects unsupported schemes consistently.
        return Ok(loc.to_string());
    }
    if loc.starts_with('/') {
        return Ok(format!("{scheme}://{}{loc}", base.host_header));
    }
    let base_path = base
        .path_and_query
        .split('?')
        .next()
        .unwrap_or("/");
    if loc.starts_with('?') {
        return Ok(format!("{scheme}://{}{base_path}{loc}", base.host_header));
    }
    let normalized = normalize_relative_path(base_path, loc);
    Ok(format!("{scheme}://{}{normalized}", base.host_header))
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
        if chunk_len > MAX_REMOTE_IMAGE_BYTES.saturating_sub(out.len())
            || chunk_len > raw.len().saturating_sub(pos)
        {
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

async fn fetch_remote_image_with_ip_guard<F>(raw_url: &str, ip_allowed: F) -> Result<String, String>
where
    F: Fn(IpAddr) -> bool,
{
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
            .find(|sa| ip_allowed(sa.ip()))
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
            match timeout(REMOTE_TIMEOUT, limited.read_to_end(&mut buf))
                .await
                .map_err(|_| "Remote image read timed out".to_string())?
            {
                Ok(_) => {}
                // Many HTTPS servers close TCP without TLS `close_notify` after sending `Connection: close`.
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && buf.windows(4).any(|w| w == b"\r\n\r\n") => {}
                Err(e) => return Err(e.to_string()),
            }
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
            current_url = resolve_redirect_url(&parsed, &loc)?;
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

        let raw_body = &buf[sep + 4..];
        let body = if is_chunked {
            decode_chunked_body(raw_body)?
        } else {
            raw_body.to_vec()
        };
        if body.is_empty() || body.len() > MAX_REMOTE_IMAGE_BYTES {
            return Err("Remote image empty or exceeds 5 MB limit".to_string());
        }

        let resolved_ct = if matches!(
            content_type.as_str(),
            "image/png"
                | "image/jpeg"
                | "image/jpg"
                | "image/gif"
                | "image/webp"
                | "image/bmp"
                | "image/avif"
                | "image/x-icon"
                | "image/vnd.microsoft.icon"
        ) {
            content_type.as_str()
        } else if content_type == "application/octet-stream" || content_type == "binary/octet-stream" {
            sniff_raster_image_mime(&body).ok_or_else(|| {
                format!("Rejected non-raster image Content-Type: {content_type}")
            })?
        } else {
            return Err(format!("Rejected non-raster image Content-Type: {content_type}"));
        };

        let encoded = base64::engine::general_purpose::STANDARD.encode(&body);
        return Ok(format!("data:{resolved_ct};base64,{encoded}"));
    }

    Err("Too many HTTP redirects".to_string())
}

/// Fetch an external `http(s)` image over pure-Rust `rustls` with SSRF private-IP blocking
/// and strict `image/*` validation (blocking `image/svg+xml`), returning a `data:` URI.
pub async fn fetch_remote_image_data_uri(raw_url: &str) -> Result<String, String> {
    fetch_remote_image_with_ip_guard(raw_url, is_public_ip).await
}

async fn fetch_remote_images_with_ip_guard<F>(
    urls: Vec<String>,
    max_concurrency: usize,
    ip_allowed: F,
) -> HashMap<String, String>
where
    F: Fn(IpAddr) -> bool + Copy,
{
    let mut seen = HashSet::new();
    let unique_urls: Vec<String> = urls
        .into_iter()
        .filter(|u| seen.insert(u.clone()))
        .take(80)
        .collect();
    let concurrency = max_concurrency.clamp(1, 8);
    stream::iter(unique_urls)
        .map(|raw| async move {
            fetch_remote_image_with_ip_guard(&raw, ip_allowed)
                .await
                .ok()
                .map(|uri| (raw, uri))
        })
        .buffer_unordered(concurrency)
        .filter_map(|item| async move { item })
        .collect()
        .await
}

/// Fetch up to 30 unique external `http(s)` images concurrently with bounded parallelism.
pub async fn fetch_remote_images_data_uris(
    urls: Vec<String>,
    max_concurrency: usize,
) -> HashMap<String, String> {
    fetch_remote_images_with_ip_guard(urls, max_concurrency, is_public_ip).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::net::TcpListener;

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

    #[test]
    fn rejects_crlf_whitespace_and_invalid_urls() {
        assert!(parse_http_url("https://example.com/a.png\r\nX-Injected: 1").is_err());
        assert!(parse_http_url("https://example.com/a.png\nGET /evil").is_err());
        assert!(parse_http_url("https://example.com/a b.png").is_err());
        assert!(parse_http_url("https://example.com/a\tb.png").is_err());
        assert!(parse_http_url("https://example.com/a\0b.png").is_err());
        assert!(parse_http_url("https://example.com/a\x7fb.png").is_err());
        assert!(parse_http_url("https://example.com\\evil/a.png").is_err());
        assert!(parse_http_url("file:///C:/Windows/win.ini").is_err());

        let parsed = parse_http_url("https://example.com?img=1#frag").unwrap();
        assert_eq!(parsed.host, "example.com");
        assert_eq!(parsed.port, 443);
        assert_eq!(parsed.path_and_query, "/?img=1");
    }

    #[test]
    fn resolves_relative_and_protocol_relative_redirects_safely() {
        let base = parse_http_url("https://cdn.example.com:8443/mail/assets/hero.png?v=1").unwrap();
        assert_eq!(
            resolve_redirect_url(&base, "/cdn/a.png").unwrap(),
            "https://cdn.example.com:8443/cdn/a.png"
        );
        assert_eq!(
            resolve_redirect_url(&base, "//img.example.org/pic.webp").unwrap(),
            "https://img.example.org/pic.webp"
        );
        assert_eq!(
            resolve_redirect_url(&base, "../other.png?size=2").unwrap(),
            "https://cdn.example.com:8443/mail/other.png?size=2"
        );
        assert_eq!(
            resolve_redirect_url(&base, "?v=2").unwrap(),
            "https://cdn.example.com:8443/mail/assets/hero.png?v=2"
        );
        assert!(resolve_redirect_url(&base, "/evil\r\nSet-Cookie: a=1").is_err());
        let file_redir = resolve_redirect_url(&base, "file:///etc/passwd").unwrap();
        assert!(parse_http_url(&file_redir).is_err());
    }

    #[tokio::test]
    async fn follows_relative_redirect_enforces_ssrf_and_caps_concurrency() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));

        let active_s = active.clone();
        let peak_s = peak.clone();
        tokio::spawn(async move {
            let png_bytes: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
            while let Ok((socket, _)) = listener.accept().await {
                let active_c = active_s.clone();
                let peak_c = peak_s.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                    if path == "/start" {
                        let resp = "HTTP/1.1 302 Found\r\nLocation: /img/ok.png\r\nConnection: close\r\n\r\n";
                        let _ = wr.write_all(resp.as_bytes()).await;
                    } else if path == "/redir-to-loopback" {
                        let resp = format!(
                            "HTTP/1.1 302 Found\r\nLocation: //127.0.0.1:{}/img/ok.png\r\nConnection: close\r\n\r\n",
                            addr.port()
                        );
                        let _ = wr.write_all(resp.as_bytes()).await;
                    } else if path.starts_with("/slow/") {
                        let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
                        peak_c.fetch_max(cur, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(45)).await;
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png_bytes.len()
                        );
                        let _ = wr.write_all(head.as_bytes()).await;
                        let _ = wr.write_all(png_bytes).await;
                        active_c.fetch_sub(1, Ordering::SeqCst);
                    } else {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png_bytes.len()
                        );
                        let _ = wr.write_all(head.as_bytes()).await;
                        let _ = wr.write_all(png_bytes).await;
                    }
                });
            }
        });

        // Production SSRF guard blocks loopback directly
        let start_url = format!("http://{addr}/start");
        let ssrf_err = fetch_remote_image_data_uri(&start_url).await.unwrap_err();
        assert!(ssrf_err.contains("Blocked non-public"));

        // Relative redirect 302 -> /img/ok.png resolves and succeeds
        let data_uri = fetch_remote_image_with_ip_guard(&start_url, |_| true)
            .await
            .expect("relative redirect should succeed");
        assert!(data_uri.starts_with("data:image/png;base64,"));

        // Redirect onto a blocked IP must fail SSRF re-check
        let redir_url = format!("http://localhost:{}/redir-to-loopback", addr.port());
        let blocked_redir = fetch_remote_image_with_ip_guard(&redir_url, |ip| !ip.is_loopback()).await;
        assert!(blocked_redir.is_err());

        // Bounded concurrency <= 4 across 10 unique URLs
        let urls: Vec<String> = (0..10)
            .map(|i| format!("http://{addr}/slow/{i}"))
            .collect();
        let results = fetch_remote_images_with_ip_guard(urls, 4, |_| true).await;
        assert_eq!(results.len(), 10);
        assert!(peak.load(Ordering::SeqCst) <= 4);
        assert!(peak.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn ssrf_guard_blocks_all_special_ipv4_and_ipv6_ranges() {
        // IPv4 special ranges & CGNAT exact boundaries
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(0, 1, 2, 3))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(255, 255, 255, 255))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1))));
        assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 63, 255, 255))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 127, 255, 255))));
        assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 128, 0, 0))));

        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(192, 0, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(198, 18, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(198, 19, 255, 254))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(240, 0, 0, 1))));

        // IPv6 special ranges, NAT64, IPv4-compat, 6to4, Teredo, site-local, and IPv4-mapped
        assert!(!is_public_ip(IpAddr::V6(Ipv6Addr::UNSPECIFIED)));
        assert!(!is_public_ip(IpAddr::V6("ff02::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("fdff::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("fbff::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("febf::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("fec0::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("::127.0.0.1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("64:ff9b::169.254.169.254".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("2002:7f00:0001::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("2001::1".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("2001:db8::1".parse().unwrap())));
        assert!(is_public_ip(IpAddr::V6("2606:2800:220:1:248:1893:25c8:1946".parse().unwrap())));
        assert!(!is_public_ip(IpAddr::V6("::ffff:10.0.0.1".parse().unwrap())));
        assert!(is_public_ip(IpAddr::V6("::ffff:93.184.216.34".parse().unwrap())));
    }

    #[test]
    fn url_and_chunked_parsers_enforce_security_boundaries() {
        // Userinfo (@), malformed IPv6, missing host, uppercase schemes
        assert!(parse_http_url("https://good.com@127.0.0.1/a.png").is_err());
        assert!(parse_http_url("http://[::1/a.png").is_err());
        assert!(parse_http_url("http://[::1]junk/a.png").is_err());
        assert!(parse_http_url("https:///a.png").is_err());
        assert!(parse_http_url("http://:80/a.png").is_err());
        // Regression: multi-byte UTF-8 crossing byte indices 7/8 must return Err, never panic
        assert!(parse_http_url("𐀀0ࠀ").is_err());
        assert!(parse_http_url("中文图片链接测试").is_err());
        let base = parse_http_url("https://example.com/a/b.png").unwrap();
        assert!(resolve_redirect_url(&base, "𐀀0ࠀ").is_ok());
        let upper = parse_http_url("HTTPS://EXAMPLE.COM/pic.png").unwrap();
        assert!(upper.is_https);
        assert_eq!(upper.port, 443);
        let ipv6 = parse_http_url("http://[2606:2800:220:1:248:1893:25c8:1946]:8080/a.png").unwrap();
        assert_eq!(ipv6.port, 8080);
        assert_eq!(ipv6.host, "2606:2800:220:1:248:1893:25c8:1946");

        // Chunked transfer decoding
        let decoded = decode_chunked_body(b"4;ext=1\r\nrust\r\n3\r\nfox\r\n0\r\n\r\n").unwrap();
        assert_eq!(decoded, b"rustfox");
        assert!(decode_chunked_body(b"not-hex\r\nabc\r\n0\r\n\r\n").is_err());
        assert!(decode_chunked_body(b"10\r\ntruncated").is_err());
        assert!(decode_chunked_body(b"no-crlf").is_err());
        // Regression: 64-bit hex overflow must return Err, never wrap or panic
        assert!(
            decode_chunked_body(b"1\r\nA\r\nffffffffffffffff\r\n012345678901234567890123456789")
                .is_err()
        );
    }

    #[tokio::test]
    async fn blocks_svg_non_image_empty_404_and_redirect_loops_and_decodes_chunked() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                    let resp: Vec<u8> = match path {
                        "/svg" => b"HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: 11\r\nConnection: close\r\n\r\n<svg></svg>".to_vec(),
                        "/html" => b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 9\r\nConnection: close\r\n\r\n<h1>x</h1>".to_vec(),
                        "/empty" => b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/missing" => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/loop" => b"HTTP/1.1 302 Found\r\nLocation: /loop\r\nConnection: close\r\n\r\n".to_vec(),
                        "/chunked" => b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\n\x89PNG\r\n4\r\n\r\n\x1a\n\r\n0\r\n\r\n".to_vec(),
                        _ => b"HTTP/1.1 404 Not Found\r\n\r\n".to_vec(),
                    };
                    let _ = wr.write_all(&resp).await;
                });
            }
        });

        let svg_err = fetch_remote_image_with_ip_guard(&format!("http://{addr}/svg"), |_| true)
            .await
            .unwrap_err();
        assert!(svg_err.contains("non-raster"));

        let html_err = fetch_remote_image_with_ip_guard(&format!("http://{addr}/html"), |_| true)
            .await
            .unwrap_err();
        assert!(html_err.contains("non-raster"));

        assert!(
            fetch_remote_image_with_ip_guard(&format!("http://{addr}/empty"), |_| true)
                .await
                .is_err()
        );
        assert!(
            fetch_remote_image_with_ip_guard(&format!("http://{addr}/missing"), |_| true)
                .await
                .is_err()
        );
        let loop_err = fetch_remote_image_with_ip_guard(&format!("http://{addr}/loop"), |_| true)
            .await
            .unwrap_err();
        assert!(loop_err.contains("Too many HTTP redirects"));

        let chunked = fetch_remote_image_with_ip_guard(&format!("http://{addr}/chunked"), |_| true)
            .await
            .expect("chunked png should decode");
        assert!(chunked.starts_with("data:image/png;base64,"));

        // Ensure octet-stream sniffing rejects HTML/non-raster payloads while sniffing real PNGs
        assert_eq!(
            sniff_raster_image_mime(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
            Some("image/png")
        );
        assert_eq!(sniff_raster_image_mime(b"<svg></svg>"), None);
    }

    proptest::proptest! {
        #[test]
        fn prop_url_and_chunked_parsers_never_panic(
            raw_url in ".{0,128}",
            raw_location in ".{0,128}",
            raw_chunked in proptest::collection::vec(proptest::arbitrary::any::<u8>(), 0..256),
        ) {
            if let Ok(parsed) = parse_http_url(&raw_url) {
                proptest::prop_assert!(!parsed.host.is_empty());
                proptest::prop_assert!(!parsed.host_header.contains('@'));
                proptest::prop_assert!(parsed.path_and_query.starts_with('/'));
                proptest::prop_assert!(!has_ctl_or_space(&parsed.host_header));
                proptest::prop_assert!(!has_ctl_or_space(&parsed.path_and_query));
            }
            let base = parse_http_url("https://example.com/mail/img.png").unwrap();
            let _ = resolve_redirect_url(&base, &raw_location);
            let _ = decode_chunked_body(&raw_chunked);
        }
    }
}
