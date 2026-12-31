use std::{collections::HashMap, future::Future, time::Duration};

use async_imap::{
    Client, Session,
    types::{Capability, NameAttribute},
};
use rustls::pki_types::ServerName;
use rustyfox_core::{
    mime::{decode_mutf7_folder, infer_folder_role_detailed},
    model::{
        Account, DivergenceResolutionAction, DivergenceResolutionReport, FolderRole,
        MessageSyncState, QUARANTINE_RETENTION_DAYS, TlsMode,
    },
};
use rustyfox_storage::{EmlStore, RolledBackMoveOp, StorageStore};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::{TlsConnector, client::TlsStream};

use crate::tls::{TlsError, build_client_config};

pub type TlsImapStream = Box<TlsStream<TcpStream>>;

pub const MAX_PENDING_IMAP_OP_ATTEMPTS: u32 = 5;
pub const IMAP_IO_TIMEOUT: Duration = Duration::from_secs(30);
pub const IMAP_STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(45);
pub const IMAP_BODY_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
pub const IMAP_STREAM_MAX_TOTAL: Duration = Duration::from_secs(10 * 60);

pub(crate) async fn with_imap_timeout_dur<T, F>(
    ctx: &str,
    dur: Duration,
    fut: F,
) -> Result<T, ImapError>
where
    F: Future<Output = Result<T, ImapError>>,
{
    timeout(dur, fut).await.map_err(|_| {
        ImapError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("{ctx}: timed out after {}s", dur.as_secs()),
        ))
    })?
}

pub(crate) async fn with_imap_timeout<T, F>(ctx: &str, fut: F) -> Result<T, ImapError>
where
    F: Future<Output = Result<T, ImapError>>,
{
    with_imap_timeout_dur(ctx, IMAP_IO_TIMEOUT, fut).await
}

pub(crate) async fn logout_with_timeout<T>(session: &mut Session<T>)
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let _ = timeout(IMAP_IO_TIMEOUT, session.logout()).await;
}

/// Collect an async-imap response stream with an inactivity timeout that resets on every
/// received item, bounded by a generous `max_total` hard cap so multi-megabyte batches on
/// normal links finish cleanly while stalled sockets abort promptly.
pub(crate) async fn collect_stream_with_idle_timeout<S, T>(
    ctx: &str,
    stream: S,
    per_item_timeout: Duration,
    max_total: Duration,
) -> Result<Vec<T>, ImapError>
where
    S: futures_util::Stream<Item = Result<T, async_imap::error::Error>>,
{
    let mut never = crate::sync::SyncCancelReceiver::never();
    collect_stream_with_idle_timeout_cancellable(ctx, stream, per_item_timeout, max_total, &mut never)
        .await
}

pub(crate) async fn collect_stream_with_idle_timeout_cancellable<S, T>(
    ctx: &str,
    stream: S,
    per_item_timeout: Duration,
    max_total: Duration,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<Vec<T>, ImapError>
where
    S: futures_util::Stream<Item = Result<T, async_imap::error::Error>>,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let mut stream = std::pin::pin!(stream);
    let started = tokio::time::Instant::now();
    let mut items = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let remaining = max_total.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(ImapError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("{ctx}: exceeded total stream cap of {}s", max_total.as_secs()),
            )));
        }
        let step_timeout = per_item_timeout.min(remaining);
        let step = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ImapError::Cancelled),
            res = timeout(step_timeout, futures_util::StreamExt::next(&mut stream)) => res,
        };
        match step {
            Err(_) => {
                return Err(ImapError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "{ctx}: stalled without data for {}s",
                        step_timeout.as_secs()
                    ),
                )));
            }
            Ok(None) => break,
            Ok(Some(Ok(v))) => items.push(v),
            Ok(Some(Err(e))) => return Err(map_imap_err(ctx, e)),
        }
    }
    Ok(items)
}

pub(crate) fn format_capability(cap: &Capability) -> String {
    match cap {
        Capability::Atom(a) => a.to_string(),
        Capability::Auth(a) => format!("AUTH={a}"),
        other => format!("{other:?}"),
    }
}

pub(crate) fn name_attributes_to_rfc_strings(attrs: &[NameAttribute<'_>]) -> Vec<String> {
    attrs
        .iter()
        .map(|a| match a {
            NameAttribute::NoSelect => "\\Noselect".to_string(),
            NameAttribute::NoInferiors => "\\Noinferiors".to_string(),
            NameAttribute::Marked => "\\Marked".to_string(),
            NameAttribute::Unmarked => "\\Unmarked".to_string(),
            NameAttribute::All => "\\All".to_string(),
            NameAttribute::Archive => "\\Archive".to_string(),
            NameAttribute::Drafts => "\\Drafts".to_string(),
            NameAttribute::Flagged => "\\Flagged".to_string(),
            NameAttribute::Junk => "\\Junk".to_string(),
            NameAttribute::Sent => "\\Sent".to_string(),
            NameAttribute::Trash => "\\Trash".to_string(),
            NameAttribute::Extension(c) => {
                if c.starts_with('\\') {
                    c.to_string()
                } else {
                    format!("\\{c}")
                }
            }
            other => format!("\\{other:?}"),
        })
        .collect()
}

pub(crate) fn map_imap_err(ctx: &str, err: async_imap::error::Error) -> ImapError {
    match err {
        async_imap::error::Error::Io(io) => ImapError::Io(io),
        async_imap::error::Error::ConnectionLost => ImapError::Io(std::io::Error::new(
            std::io::ErrorKind::ConnectionReset,
            format!("{ctx}: connection lost"),
        )),
        other => ImapError::Protocol(format!("{ctx}: {other}")),
    }
}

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
    #[error("operation cancelled")]
    Cancelled,
}

impl ImapError {
    /// Returns true for transient transport/network errors (TCP drop, timeout, DNS, TLS IO)
    /// that should back off without burning permanent retry attempts.
    pub fn is_transient_network(&self) -> bool {
        matches!(self, ImapError::Io(_) | ImapError::Tls(_))
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, ImapError::Cancelled)
    }

    /// Returns true when the server returned an explicit permanent rejection (RFC 5530
    /// `[CANNOT]`, `[OVERQUOTA]`, `[READ-ONLY]`, `[NOPERM]`, or mailbox/folder limit reached)
    /// that must roll back immediately without waiting for retry exhaustion.
    pub fn is_permanent_rejection(&self) -> bool {
        let ImapError::Protocol(msg) = self else {
            return false;
        };
        let lower = msg.to_ascii_lowercase();
        lower.contains("cannot")
            || lower.contains("overquota")
            || lower.contains("over quota")
            || lower.contains("quota exceeded")
            || lower.contains("mailbox full")
            || lower.contains("exceeded storage")
            || lower.contains("read-only")
            || lower.contains("readonly")
            || lower.contains("read only")
            || lower.contains("noperm")
            || lower.contains("permission denied")
            || lower.contains("access denied")
            || lower.contains("not allowed")
            || lower.contains("not permitted")
            || lower.contains("too many mailboxes")
            || lower.contains("too many folders")
            || lower.contains("max mailbox")
            || lower.contains("max folder")
            || lower.contains("mailbox limit")
            || lower.contains("folder limit")
            || lower.contains("maximum number of")
            || msg.contains("容量已满")
            || msg.contains("超过配额")
            || msg.contains("超出配额")
            || msg.contains("无权限")
            || msg.contains("只读")
            || msg.contains("文件夹数量已达上限")
            || msg.contains("目录数已达上限")
            || msg.contains("文件夹数达到上限")
    }
}

#[derive(Debug, Clone)]
pub enum MoveAndResolveOutcome {
    Moved {
        resolved_uids: HashMap<String, u32>,
        target_created: bool,
    },
    /// Explicit permanent server rejection (`CANNOT`, `OVERQUOTA`, `READ-ONLY`, `NOPERM`, etc.).
    /// `existing_source_uids` records which source UIDs were confirmed still present in the
    /// source folder on the server (`Some(set)` -> roll back only UIDs still in `set`;
    /// `None` -> source folder could not be verified non-transitionally, skip local rollback).
    PermanentRejection {
        reason: String,
        existing_source_uids: Option<std::collections::HashSet<u32>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalNamespace {
    pub prefix: String,
    pub delimiter: Option<String>,
}

fn parse_imap_quoted_or_nil(input: &str) -> Option<(Option<String>, &str)> {
    let s = input.trim_start();
    if let Some(after_q) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = after_q.char_indices();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\\' => {
                    let (_, esc) = chars.next()?;
                    out.push(esc);
                }
                '"' => {
                    return Some((Some(out), &after_q[idx + 1..]));
                }
                _ => out.push(ch),
            }
        }
        None
    } else if s.len() >= 3
        && s[..3].eq_ignore_ascii_case("NIL")
        && s[3..]
            .chars()
            .next()
            .is_none_or(|c| c.is_ascii_whitespace() || c == ')')
    {
        Some((None, &s[3..]))
    } else {
        None
    }
}

/// Parse an untagged RFC 2342 `* NAMESPACE <personal> <other> <shared>` line and extract
/// the first personal namespace `(prefix, delimiter)`.
pub fn parse_imap_namespace_response(line: &str) -> Option<PersonalNamespace> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix('*')?.trim_start();
    if rest.len() < 9 || !rest[..9].eq_ignore_ascii_case("NAMESPACE") {
        return None;
    }
    let after_kw = rest[9..].trim_start();
    if after_kw.len() >= 3
        && after_kw[..3].eq_ignore_ascii_case("NIL")
        && after_kw[3..]
            .chars()
            .next()
            .is_none_or(|c| c.is_ascii_whitespace() || c == ')')
    {
        return None;
    }
    let after_outer = after_kw.strip_prefix('(')?.trim_start();
    let after_inner = after_outer.strip_prefix('(')?.trim_start();
    let (prefix_opt, after_prefix) = parse_imap_quoted_or_nil(after_inner)?;
    let prefix = prefix_opt?;
    let (delim_opt, _) = parse_imap_quoted_or_nil(after_prefix)?;
    let delimiter = delim_opt.filter(|d| !d.is_empty());
    Some(PersonalNamespace { prefix, delimiter })
}

/// Issue an RFC 2342 `NAMESPACE` command over the live IMAP stream when the server
/// advertises `NAMESPACE`. Reads line-by-line without a read-ahead buffer so `async-imap`'s
/// internal stream buffer stays aligned for subsequent commands.
pub async fn query_personal_namespace_on_session<T>(
    session: &mut Session<T>,
) -> Result<Option<PersonalNamespace>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    Box::pin(async move {
        const TAG: &str = "RFNS1";
        const MAX_LINES: usize = 32;
        const MAX_LINE_BYTES: usize = 16 * 1024;

        let stream = session.get_mut();
        with_imap_timeout("IMAP NAMESPACE write", async {
            stream.write_all(b"RFNS1 NAMESPACE\r\n").await?;
            stream.flush().await?;
            Ok(())
        })
        .await?;

        let mut parsed: Option<PersonalNamespace> = None;
        for _ in 0..MAX_LINES {
            let line_bytes = with_imap_timeout("IMAP NAMESPACE read", async {
                let mut buf = Vec::with_capacity(128);
                loop {
                    let b = stream.read_u8().await?;
                    buf.push(b);
                    if b == b'\n' {
                        break;
                    }
                    if buf.len() > MAX_LINE_BYTES {
                        return Err(ImapError::Protocol(
                            "NAMESPACE response line exceeds 16 KB limit".into(),
                        ));
                    }
                }
                Ok(buf)
            })
            .await?;

            let line = String::from_utf8_lossy(&line_bytes);
            let trimmed = line.trim();
            if trimmed.len() > TAG.len()
                && trimmed[..TAG.len()].eq_ignore_ascii_case(TAG)
                && trimmed.as_bytes()[TAG.len()] == b' '
            {
                let status = trimmed[TAG.len() + 1..].trim_start();
                if status
                    .get(..2)
                    .is_some_and(|s| s.eq_ignore_ascii_case("OK"))
                {
                    return Ok(parsed);
                }
                return Ok(None);
            }
            if parsed.is_none()
                && let Some(ns) = parse_imap_namespace_response(trimmed)
            {
                parsed = Some(ns);
            }
        }
        Ok(parsed)
    })
    .await
}

/// Check which UIDs from `uids` still exist in `folder_imap_name` on the live IMAP session
/// (`SELECT` + `UID FETCH <uids> (UID)`). Used before rolling back a rejected move so messages
/// already gone on the server are never locally resurrected as duplicates.
pub async fn imap_existing_uids_in_folder_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    uids: &[u32],
) -> Result<std::collections::HashSet<u32>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    Box::pin(async move {
        if uids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }
        with_imap_timeout("IMAP SELECT source existence check", async {
            session
                .select(folder_imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))?;
            Ok(())
        })
        .await?;
        let uid_set = format_uid_set(uids);
        let fetches = {
            let stream = with_imap_timeout("IMAP UID FETCH source existence check", async {
                session
                    .uid_fetch(&uid_set, "UID")
                    .await
                    .map_err(|e| {
                        map_imap_err(
                            &format!("UID FETCH {uid_set} (UID) in '{folder_imap_name}' failed"),
                            e,
                        )
                    })
            })
            .await?;
            collect_stream_with_idle_timeout(
                "IMAP UID FETCH source existence check",
                stream,
                IMAP_STREAM_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
            )
            .await?
        };
        let mut found = std::collections::HashSet::with_capacity(fetches.len());
        for fetch in fetches {
            if let Some(u) = fetch.uid {
                found.insert(u);
            }
        }
        Ok(found)
    })
    .await
}

#[derive(Debug, Clone, Default)]
pub struct FlushPendingOpsReport {
    pub flushed: usize,
    pub created_folders: Vec<String>,
    pub rolled_back_moves: Vec<RolledBackMoveOp>,
}

/// Returns true when a server `CREATE` error indicates the mailbox already exists
/// (RFC 5530 `[ALREADYEXISTS]` or common server wording), which must be treated as success.
pub fn is_mailbox_already_exists_error(err: &ImapError) -> bool {
    let ImapError::Protocol(msg) = err else {
        return false;
    };
    let lower = msg.to_ascii_lowercase();
    lower.contains("alreadyexists")
        || lower.contains("already exists")
        || lower.contains("mailbox exists")
        || lower.contains("folder exists")
        || lower.contains("duplicate folder")
        || msg.contains("已存在")
}

/// Ensure `imap_name` exists on the server via `CREATE`.
/// Returns `Ok(true)` if newly created, `Ok(false)` if the server reported it already exists,
/// or `Err(e)` for transient network failures or explicit server rejections.
pub async fn imap_ensure_folder_on_session<T>(
    session: &mut Session<T>,
    imap_name: &str,
) -> Result<bool, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if imap_name.trim().is_empty() || imap_name.eq_ignore_ascii_case("INBOX") {
        return Ok(false);
    }
    match imap_create_folder_on_session(session, imap_name).await {
        Ok(()) => Ok(true),
        Err(e) if is_mailbox_already_exists_error(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredFolder {
    pub imap_name: String,
    pub display_name: String,
    pub role: FolderRole,
    pub from_special_use: bool,
    pub is_all_mail: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapProbeReport {
    pub capabilities: Vec<String>,
    pub id_handshake_sent: bool,
    pub folders: Vec<DiscoveredFolder>,
    pub idle_supported: bool,
    pub delimiter: Option<String>,
    pub namespace_prefix: Option<String>,
}

pub(crate) fn is_non_selectable_mailbox_attr(attr: &str) -> bool {
    let lower = attr.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "\\noselect" | "noselect" | "\\nonexistent" | "nonexistent"
    )
}

/// Infer an IMAP personal namespace prefix (such as `"INBOX."` on Cyrus/Courier servers)
/// from the selectable folder list and hierarchy delimiter when `NAMESPACE` is unavailable.
pub(crate) fn infer_namespace_prefix_from_folders(
    folders: &[DiscoveredFolder],
    delimiter: Option<&str>,
) -> Option<String> {
    let delim = delimiter.map(str::trim).filter(|s| !s.is_empty())?;
    let mut non_inbox = folders
        .iter()
        .filter(|f| !f.imap_name.eq_ignore_ascii_case("INBOX"))
        .peekable();
    non_inbox.peek()?;
    let expected_lower = format!("inbox{delim}");
    let mut detected: Option<String> = None;
    for f in non_inbox {
        let lower = f.imap_name.to_ascii_lowercase();
        if !lower.starts_with(&expected_lower) {
            return None;
        }
        if detected.is_none() {
            detected = Some(f.imap_name[..expected_lower.len()].to_string());
        }
    }
    detected
}

/// Parse raw IMAP `LIST` responses into deduplicated, selectable `DiscoveredFolder`s,
/// filtering `\Noselect` and `\NonExistent`, extracting the server hierarchy delimiter,
/// inferring `INBOX<delim>` namespace prefix, and mapping `\All` to `FolderRole::Archive`
/// only when the server does not advertise an explicit `\Archive` folder.
pub(crate) fn parse_imap_list_names(
    raw_folders: Vec<async_imap::types::Name>,
) -> (Vec<DiscoveredFolder>, Option<String>, Option<String>) {
    let mut detected_delimiter: Option<String> = None;
    let mut selectable: Vec<(String, String, Vec<String>)> = Vec::with_capacity(raw_folders.len());
    let mut seen_imap: std::collections::HashSet<String> = std::collections::HashSet::new();

    for mbox in raw_folders {
        if detected_delimiter.is_none()
            && let Some(d) = mbox.delimiter()
            && !d.trim().is_empty()
        {
            detected_delimiter = Some(d.to_string());
        }
        let attr_strs = name_attributes_to_rfc_strings(mbox.attributes());
        if attr_strs.iter().any(|a| is_non_selectable_mailbox_attr(a)) {
            continue;
        }
        let imap_name = mbox.name().to_string();
        if !seen_imap.insert(imap_name.clone()) {
            continue;
        }
        let display_name = decode_mutf7_folder(&imap_name);
        selectable.push((imap_name, display_name, attr_strs));
    }

    let has_explicit_archive = selectable.iter().any(|(_, _, attrs)| {
        attrs
            .iter()
            .any(|a| a.eq_ignore_ascii_case("\\archive"))
    });
    let allow_all_as_archive = !has_explicit_archive;

    let mut folders = Vec::with_capacity(selectable.len());
    for (imap_name, display_name, attr_strs) in selectable {
        let attr_refs: Vec<&str> = attr_strs.iter().map(String::as_str).collect();
        let inferred = infer_folder_role_detailed(&display_name, &attr_refs, allow_all_as_archive);
        folders.push(DiscoveredFolder {
            imap_name,
            display_name,
            role: inferred.role,
            from_special_use: inferred.from_special_use,
            is_all_mail: inferred.is_all_mail,
        });
    }

    let namespace_prefix =
        infer_namespace_prefix_from_folders(&folders, detected_delimiter.as_deref());
    (folders, detected_delimiter, namespace_prefix)
}

async fn read_bounded_plaintext_line<S>(
    reader: &mut BufReader<S>,
    line: &mut String,
) -> Result<usize, ImapError>
where
    S: AsyncRead + Unpin,
{
    const MAX_LINE_BYTES: usize = 8 * 1024;
    line.clear();
    let mut raw = Vec::new();
    let n = timeout(
        IMAP_IO_TIMEOUT,
        reader.take((MAX_LINE_BYTES + 1) as u64).read_until(b'\n', &mut raw),
    )
    .await
    .map_err(|_| {
        ImapError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "STARTTLS plaintext read timed out",
        ))
    })??;
    if raw.len() > MAX_LINE_BYTES {
        return Err(ImapError::Protocol(
            "STARTTLS plaintext line exceeds 8 KB limit".into(),
        ));
    }
    *line = String::from_utf8_lossy(&raw).into_owned();
    Ok(n)
}

/// Execute plaintext IMAP greeting + `STARTTLS` negotiation before upgrading to TLS.
/// Rejects pipelined buffered data after `A000 OK` to prevent STARTTLS response injection.
pub async fn perform_starttls_on_stream<S>(stream: S) -> Result<S, ImapError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    const MAX_UNTAGGED_LINES: usize = 64;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let n = read_bounded_plaintext_line(&mut reader, &mut line).await?;
    if n == 0 {
        return Err(ImapError::Protocol("EOF waiting for IMAP greeting".into()));
    }
    let upper_greet = line.trim_start().to_ascii_uppercase();
    if !upper_greet.starts_with("* OK") && !upper_greet.starts_with("* PREAUTH") {
        return Err(ImapError::Protocol(format!(
            "unexpected IMAP greeting before STARTTLS: {}",
            line.trim()
        )));
    }

    with_imap_timeout("STARTTLS write", async {
        reader.get_mut().write_all(b"A000 STARTTLS\r\n").await?;
        reader.get_mut().flush().await?;
        Ok(())
    })
    .await?;

    let mut untagged_count = 0usize;
    loop {
        let n = read_bounded_plaintext_line(&mut reader, &mut line).await?;
        if n == 0 {
            return Err(ImapError::Protocol("EOF waiting for STARTTLS response".into()));
        }
        let trimmed = line.trim();
        let upper = trimmed.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix("A000 ") {
            if rest.starts_with("OK") {
                break;
            }
            return Err(ImapError::Protocol(format!("STARTTLS rejected: {trimmed}")));
        }
        untagged_count += 1;
        if untagged_count > MAX_UNTAGGED_LINES {
            return Err(ImapError::Protocol(
                "too many untagged lines before STARTTLS response".into(),
            ));
        }
    }

    if !reader.buffer().is_empty() {
        return Err(ImapError::Protocol(
            "unexpected trailing plaintext bytes buffered after STARTTLS OK".into(),
        ));
    }

    Ok(reader.into_inner())
}

/// Connect to an IMAP server supporting both `TlsMode::ImplicitTls` and `TlsMode::StartTls`,
/// consuming the initial greeting so the returned `Client` is ready for `.login(...)`.
pub async fn connect_imap_tls(account: &Account) -> Result<Client<TlsImapStream>, ImapError> {
    Box::pin(async move {
        let tls_cfg = build_client_config()?;
        let tcp = with_imap_timeout("IMAP TCP connect", async {
            Ok(TcpStream::connect((account.imap_host.as_str(), account.imap_port)).await?)
        })
        .await?;
        let server_name = ServerName::try_from(account.imap_host.clone())
            .map_err(|_| ImapError::InvalidServerName(account.imap_host.clone()))?;

        match account.imap_tls {
            TlsMode::StartTls => {
                let upgraded_tcp = perform_starttls_on_stream(tcp).await?;
                let tls_stream = with_imap_timeout("IMAP STARTTLS handshake", async {
                    Ok(TlsConnector::from(tls_cfg)
                        .connect(server_name, upgraded_tcp)
                        .await?)
                })
                .await?;
                Ok(Client::new(Box::new(tls_stream)))
            }
            TlsMode::ImplicitTls => {
                let tls_stream = with_imap_timeout("IMAP TLS handshake", async {
                    Ok(TlsConnector::from(tls_cfg).connect(server_name, tcp).await?)
                })
                .await?;
                let mut client = Client::new(Box::new(tls_stream));
                let _greeting = with_imap_timeout("IMAP greeting", async {
                    client
                        .read_response()
                        .await
                        .map_err(ImapError::Io)
                })
                .await?;
                Ok(client)
            }
        }
    })
    .await
}

pub async fn login_and_prepare_session<T>(
    client: Client<T>,
    username: &str,
    password: &str,
    send_imap_id: bool,
) -> Result<(Session<T>, Vec<String>), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    Box::pin(async move {
        let mut session = with_imap_timeout("IMAP LOGIN", async {
            client
                .login(username, password)
                .await
                .map_err(|(e, _)| map_imap_err("login failed", e))
        })
        .await?;

        let caps = with_imap_timeout("IMAP CAPABILITY", async {
            session
                .capabilities()
                .await
                .map_err(|e| map_imap_err("capability failed", e))
        })
        .await?;
        let capabilities: Vec<String> = caps.iter().map(format_capability).collect();

        if send_imap_id || has_cap(&capabilities, "ID") {
            let id_res = with_imap_timeout("IMAP ID", async {
                session
                    .id([
                        ("name", Some("RustyFox")),
                        ("version", Some(env!("CARGO_PKG_VERSION"))),
                        ("vendor", Some("RustyFox")),
                    ])
                    .await
                    .map_err(|e| map_imap_err("RFC 2971 ID failed", e))
            })
            .await;
            match id_res {
                Ok(_) => {}
                Err(err) if send_imap_id || matches!(err, ImapError::Io(_) | ImapError::Tls(_)) => {
                    return Err(err);
                }
                Err(err) => {
                    eprintln!("[imap] optional RFC 2971 ID rejected, continuing login: {err}");
                }
            }
        }

        Ok((session, capabilities))
    })
    .await
}

pub(crate) fn has_cap(caps: &[String], needle: &str) -> bool {
    caps.iter().any(|c| c.eq_ignore_ascii_case(needle))
}

pub fn format_uid_set(uids: &[u32]) -> String {
    if uids.is_empty() {
        return String::new();
    }
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();

    let mut ranges = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &u in &sorted[1..] {
        if u == prev.saturating_add(1) {
            prev = u;
        } else {
            if start == prev {
                ranges.push(start.to_string());
            } else {
                ranges.push(format!("{start}:{prev}"));
            }
            start = u;
            prev = u;
        }
    }
    if start == prev {
        ranges.push(start.to_string());
    } else {
        ranges.push(format!("{start}:{prev}"));
    }
    ranges.join(",")
}

/// Probe a live IMAP server (Implicit TLS or STARTTLS) verifying pure-Rust TLS,
/// RFC 2971 ID handshake, Modified UTF-7 folder listing, and IDLE capability.
pub async fn probe_imap_tls(account: &Account, password: &str) -> Result<ImapProbeReport, ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        run_probe_on_prepared_client(client, &account.username, password, account.send_imap_id).await
    })
    .await
}

/// Probe over any async stream (greeting NOT yet consumed; used by loopback integration tests).
#[cfg(test)]
pub(crate) async fn run_probe_on_client<T>(
    mut client: Client<T>,
    username: &str,
    password: &str,
    send_imap_id: bool,
) -> Result<ImapProbeReport, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let _greeting = client
        .read_response()
        .await
        .map_err(|e| ImapError::Protocol(format!("greeting failed: {e}")))?;
    run_probe_on_prepared_client(client, username, password, send_imap_id).await
}

async fn run_probe_on_prepared_client<T>(
    client: Client<T>,
    username: &str,
    password: &str,
    send_imap_id: bool,
) -> Result<ImapProbeReport, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let (mut session, capabilities) =
        login_and_prepare_session(client, username, password, send_imap_id).await?;
    let idle_supported = has_cap(&capabilities, "IDLE");
    let id_handshake_sent = send_imap_id || has_cap(&capabilities, "ID");

    let queried_ns = if has_cap(&capabilities, "NAMESPACE") {
        match query_personal_namespace_on_session(&mut session).await {
            Ok(ns) => ns,
            Err(e) if e.is_transient_network() => return Err(e),
            Err(e) => {
                eprintln!("[imap] NAMESPACE probe failed, falling back to LIST inference: {e}");
                None
            }
        }
    } else {
        None
    };

    let raw_folders: Vec<_> = {
        let stream = with_imap_timeout("IMAP LIST probe", async {
            session
                .list(Some(""), Some("*"))
                .await
                .map_err(|e| ImapError::Protocol(format!("LIST failed: {e}")))
        })
        .await?;
        collect_stream_with_idle_timeout(
            "IMAP LIST probe",
            stream,
            IMAP_STREAM_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
        )
        .await?
    };

    let (folders, list_delimiter, inferred_ns_prefix) = parse_imap_list_names(raw_folders);
    let (delimiter, namespace_prefix) = match queried_ns {
        Some(ns) => (ns.delimiter.or(list_delimiter), Some(ns.prefix)),
        None => (list_delimiter, inferred_ns_prefix),
    };

    logout_with_timeout(&mut session).await;

    Ok(ImapProbeReport {
        capabilities,
        id_handshake_sent,
        folders,
        idle_supported,
        delimiter,
        namespace_prefix,
    })
}

pub async fn imap_set_flags_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    uids: &[u32],
    is_read: Option<bool>,
    is_starred: Option<bool>,
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if uids.is_empty() || (is_read.is_none() && is_starred.is_none()) {
        return Ok(());
    }
    with_imap_timeout("IMAP SELECT set_flags", async {
        session
            .select(folder_imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))
    })
    .await?;
    let uid_set = format_uid_set(uids);

    if let Some(read) = is_read {
        let query = if read {
            "+FLAGS.SILENT (\\Seen)"
        } else {
            "-FLAGS.SILENT (\\Seen)"
        };
        with_imap_timeout("IMAP UID STORE Seen", async {
            session
                .run_command_and_check_ok(&format!("UID STORE {uid_set} {query}"))
                .await
                .map_err(|e| map_imap_err("UID STORE Seen failed", e))
        })
        .await?;
    }
    if let Some(starred) = is_starred {
        let query = if starred {
            "+FLAGS.SILENT (\\Flagged)"
        } else {
            "-FLAGS.SILENT (\\Flagged)"
        };
        with_imap_timeout("IMAP UID STORE Flagged", async {
            session
                .run_command_and_check_ok(&format!("UID STORE {uid_set} {query}"))
                .await
                .map_err(|e| map_imap_err("UID STORE Flagged failed", e))
        })
        .await?;
    }
    Ok(())
}

pub async fn imap_move_messages_on_session<T>(
    session: &mut Session<T>,
    caps: &[String],
    src_folder: &str,
    target_folder: &str,
    uids: &[u32],
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if uids.is_empty() || src_folder == target_folder {
        return Ok(());
    }
    with_imap_timeout("IMAP SELECT move", async {
        session
            .select(src_folder)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{src_folder}' failed"), e))
    })
    .await?;
    let uid_set = format_uid_set(uids);

    if has_cap(caps, "MOVE") {
        with_imap_timeout("IMAP UID MOVE", async {
            session
                .uid_mv(&uid_set, target_folder)
                .await
                .map_err(|e| map_imap_err("UID MOVE failed", e))
        })
        .await?;
        return Ok(());
    }

    if !has_cap(caps, "UIDPLUS") {
        return Err(ImapError::Protocol(
            "Server supports neither MOVE nor UIDPLUS; refusing unsafe mailbox-wide EXPUNGE".into(),
        ));
    }

    with_imap_timeout("IMAP UID COPY", async {
        session
            .uid_copy(&uid_set, target_folder)
            .await
            .map_err(|e| map_imap_err("UID COPY failed", e))
    })
    .await?;
    with_imap_timeout("IMAP UID STORE Deleted", async {
        session
            .run_command_and_check_ok(&format!("UID STORE {uid_set} +FLAGS.SILENT (\\Deleted)"))
            .await
            .map_err(|e| map_imap_err("UID STORE Deleted failed", e))
    })
    .await?;

    let exp_stream = with_imap_timeout("IMAP UID EXPUNGE", async {
        session
            .uid_expunge(&uid_set)
            .await
            .map_err(|e| map_imap_err("UID EXPUNGE failed", e))
    })
    .await?;
    let _: Vec<_> = collect_stream_with_idle_timeout(
        "IMAP UID EXPUNGE stream",
        exp_stream,
        IMAP_STREAM_IDLE_TIMEOUT,
        IMAP_STREAM_MAX_TOTAL,
    )
    .await?;
    Ok(())
}

pub async fn imap_delete_permanently_on_session<T>(
    session: &mut Session<T>,
    caps: &[String],
    folder_imap_name: &str,
    uids: &[u32],
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if uids.is_empty() {
        return Ok(());
    }
    if !has_cap(caps, "UIDPLUS") {
        return Err(ImapError::Protocol(
            "Server lacks UIDPLUS; refusing unsafe mailbox-wide EXPUNGE".into(),
        ));
    }
    with_imap_timeout("IMAP SELECT delete_permanent", async {
        session
            .select(folder_imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))
    })
    .await?;
    let uid_set = format_uid_set(uids);

    with_imap_timeout("IMAP UID STORE Deleted", async {
        session
            .run_command_and_check_ok(&format!("UID STORE {uid_set} +FLAGS.SILENT (\\Deleted)"))
            .await
            .map_err(|e| map_imap_err("UID STORE Deleted failed", e))
    })
    .await?;

    let exp_stream = with_imap_timeout("IMAP UID EXPUNGE", async {
        session
            .uid_expunge(&uid_set)
            .await
            .map_err(|e| map_imap_err("UID EXPUNGE failed", e))
    })
    .await?;
    let _: Vec<_> = collect_stream_with_idle_timeout(
        "IMAP UID EXPUNGE stream",
        exp_stream,
        IMAP_STREAM_IDLE_TIMEOUT,
        IMAP_STREAM_MAX_TOTAL,
    )
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendOutcome {
    Appended,
    AlreadyPresent,
}

fn sanitize_imap_search_atom(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
        .collect()
}

pub fn format_imap_internaldate(date_ts: i64) -> Option<String> {
    use chrono::{Datelike, Timelike};
    if date_ts <= 0 {
        return None;
    }
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp(date_ts, 0)?;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.get(dt.month0() as usize)?;
    Some(format!(
        "\"{:2}-{}-{:04} {:02}:{:02}:{:02} +0000\"",
        dt.day(),
        month,
        dt.year(),
        dt.hour(),
        dt.minute(),
        dt.second()
    ))
}

pub fn format_imap_append_flags(seen: bool, flagged: bool) -> Option<String> {
    match (seen, flagged) {
        (true, true) => Some("(\\Seen \\Flagged)".to_string()),
        (true, false) => Some("(\\Seen)".to_string()),
        (false, true) => Some("(\\Flagged)".to_string()),
        (false, false) => None,
    }
}

pub async fn imap_append_message_with_meta_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    raw_eml: &[u8],
    seen: bool,
    flagged: bool,
    date_ts: i64,
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let flags = format_imap_append_flags(seen, flagged);
    let internaldate = format_imap_internaldate(date_ts);
    let append_secs = ((raw_eml.len() as u64) / (64 * 1024)).clamp(60, 600);
    with_imap_timeout_dur("IMAP APPEND", Duration::from_secs(append_secs), async {
        session
            .append(
                folder_imap_name,
                flags.as_deref(),
                internaldate.as_deref(),
                raw_eml,
            )
            .await
            .map_err(|e| map_imap_err(&format!("APPEND '{folder_imap_name}' failed"), e))
    })
    .await
}

pub async fn imap_append_message_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    raw_eml: &[u8],
    seen: bool,
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    imap_append_message_with_meta_on_session(session, folder_imap_name, raw_eml, seen, false, 0)
        .await
}

/// Execute `UID SEARCH <query>` and strictly verify the server's tagged response is `OK`.
///
/// `async-imap 0.11.3`'s `Session::uid_search` stops on any tagged `Done` response without
/// checking `status`, silently returning `Ok(empty)` on tagged `NO`/`BAD`. Inspecting the
/// tagged `Response::Done` ensures `NO`/`BAD`/EOF always return `Err` (R5).
pub(crate) async fn uid_search_strict<T>(
    session: &mut Session<T>,
    query: &str,
) -> Result<std::collections::HashSet<u32>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    use async_imap::imap_proto::{MailboxDatum, Response, Status};

    let req_id = session
        .run_command(format!("UID SEARCH {query}"))
        .await
        .map_err(|e| map_imap_err("UID SEARCH write failed", e))?;
    let mut ids = std::collections::HashSet::new();
    loop {
        let Some(resp) = session
            .read_response()
            .await
            .map_err(|e| ImapError::Protocol(format!("UID SEARCH read failed: {e}")))?
        else {
            return Err(ImapError::Protocol(
                "UID SEARCH connection closed before tagged response".to_string(),
            ));
        };
        match resp.parsed() {
            Response::MailboxData(MailboxDatum::Search(nums)) => {
                for n in nums {
                    ids.insert(*n);
                }
            }
            Response::Done {
                tag,
                status,
                information,
                ..
            } if *tag == req_id => match status {
                Status::Ok => return Ok(ids),
                Status::No => {
                    let info = information.as_deref().unwrap_or("NO");
                    return Err(ImapError::Protocol(format!(
                        "UID SEARCH rejected (NO): {info}"
                    )));
                }
                Status::Bad => {
                    let info = information.as_deref().unwrap_or("BAD");
                    return Err(ImapError::Protocol(format!(
                        "UID SEARCH rejected (BAD): {info}"
                    )));
                }
                other => {
                    return Err(ImapError::Protocol(format!(
                        "UID SEARCH unexpected status {other:?}"
                    )));
                }
            },
            _ => {}
        }
    }
}

/// B3: Resumable, deduplicated merge upload for a diverged folder on an open IMAP session.
/// - Creates the folder on server first if it no longer exists (`folder_vanished`).
/// - Deduplicates by `HEADER Message-ID` before each `APPEND` so retries/resumes never create duplicates.
/// - Preserves original `INTERNALDATE` and `\Seen`/`\Flagged` flags.
/// - Skips `headers_only` / missing-eml messages without deleting them locally.
/// - Stops immediately on permanent server rejections (`OVERQUOTA`, `NOPERM`, `CANNOT`, `READ-ONLY`),
///   network drop, or cancellation, reporting exact counts while leaving un-uploaded mail on disk.
/// - NEVER issues any delete command (`STORE \Deleted`, `EXPUNGE`, `MOVE`, `DELETE`).
pub async fn merge_upload_divergence_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    session: &mut Session<T>,
    folder_id: &str,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<DivergenceResolutionReport, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    Box::pin(async move {
        let Some(div) = store
            .get_folder_sync_divergence(folder_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
        else {
            return Ok(DivergenceResolutionReport {
                folder_id: folder_id.to_string(),
                action: DivergenceResolutionAction::MergeUpload,
                resolved: true,
                processed_count: 0,
                skipped_headers_only_count: 0,
                deduplicated_count: 0,
                remaining_count: 0,
                quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                archive_account_id: None,
                archive_folder_id: None,
                stopped_reason: None,
            });
        };

        let target_imap = div.folder_imap_name.clone();
        // Ensure target folder exists on server (creates vanished folder first).
        let mut examined = match cancel
            .run(with_imap_timeout("IMAP EXAMINE before merge upload", async {
                session
                    .examine(&target_imap)
                    .await
                    .map_err(|e| map_imap_err(&format!("EXAMINE '{target_imap}' failed"), e))
            }))
            .await
        {
            Ok(_) => true,
            Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
            Err(e) if e.is_transient_network() => return Err(e),
            Err(_) => {
                match cancel
                    .run(imap_ensure_folder_on_session(session, &target_imap))
                    .await
                {
                    Ok(_) => match cancel
                        .run(with_imap_timeout("IMAP EXAMINE created folder", async {
                            session
                                .examine(&target_imap)
                                .await
                                .map_err(|e| map_imap_err(&format!("EXAMINE '{target_imap}' failed"), e))
                        }))
                        .await
                    {
                        Ok(_) => true,
                        Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                        Err(ex_err) => {
                            return Ok(DivergenceResolutionReport {
                                folder_id: folder_id.to_string(),
                                action: DivergenceResolutionAction::MergeUpload,
                                resolved: false,
                                processed_count: 0,
                                skipped_headers_only_count: 0,
                                deduplicated_count: 0,
                                remaining_count: div.missing_count,
                                quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                                archive_account_id: None,
                                archive_folder_id: None,
                                stopped_reason: Some(ex_err.to_string()),
                            });
                        }
                    },
                    Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                    Err(ce) if ce.is_permanent_rejection() => {
                        return Ok(DivergenceResolutionReport {
                            folder_id: folder_id.to_string(),
                            action: DivergenceResolutionAction::MergeUpload,
                            resolved: false,
                            processed_count: 0,
                            skipped_headers_only_count: 0,
                            deduplicated_count: 0,
                            remaining_count: div.missing_count,
                            quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                            archive_account_id: None,
                            archive_folder_id: None,
                            stopped_reason: Some(ce.to_string()),
                        });
                    }
                    Err(ce) => return Err(ce),
                }
            }
        };

        let candidates = store
            .list_divergence_upload_candidates(folder_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;

        let mut uploaded_count = 0u32;
        let mut deduplicated_count = 0u32;
        let mut skipped_headers_only_count = 0u32;
        let mut skipped_ids: Vec<String> = Vec::new();
        let mut stopped_reason: Option<String> = None;

        for cand in &candidates {
            if cancel.is_cancelled() {
                stopped_reason = Some("cancelled".to_string());
                break;
            }
            if cand.sync_state == MessageSyncState::HeadersOnly || cand.eml_rel_path.trim().is_empty() {
                skipped_headers_only_count += 1;
                skipped_ids.push(cand.message_id.clone());
                continue;
            }
            let raw_eml = match eml_store.read_eml(&cand.eml_rel_path) {
                Ok(b) if !b.is_empty() => b,
                _ => {
                    skipped_headers_only_count += 1;
                    skipped_ids.push(cand.message_id.clone());
                    continue;
                }
            };

            let clean_mid = cand
                .rfc_message_id
                .as_deref()
                .map(sanitize_imap_search_atom)
                .unwrap_or_default();

            // 1. Deduplicate on server by HEADER Message-ID before APPEND.
            // R5: Never fall through to APPEND if EXAMINE or UID SEARCH fails (NO/BAD/timeout/network);
            // stop immediately and report the error so the user can resume without creating duplicates.
            if !clean_mid.is_empty() {
                if !examined {
                    match cancel
                        .run(with_imap_timeout("IMAP EXAMINE dedup", async {
                            session
                                .examine(&target_imap)
                                .await
                                .map_err(|e| map_imap_err(&format!("EXAMINE '{target_imap}' failed"), e))
                        }))
                        .await
                    {
                        Ok(_) => examined = true,
                        Err(ImapError::Cancelled) => {
                            stopped_reason = Some("cancelled".to_string());
                            break;
                        }
                        Err(e) => {
                            stopped_reason = Some(e.to_string());
                            break;
                        }
                    }
                }
                let query = format!("HEADER Message-ID \"{clean_mid}\"");
                match cancel
                    .run(with_imap_timeout("IMAP UID SEARCH merge dedup", async {
                        uid_search_strict(session, &query).await
                    }))
                    .await
                {
                    Ok(uids) if !uids.is_empty() => {
                        let matched_uid = uids.iter().max().copied();
                        let _ = store.mark_divergence_message_uploaded(
                            folder_id,
                            &cand.message_id,
                            matched_uid,
                        );
                        deduplicated_count += 1;
                        continue;
                    }
                    Ok(_) => {}
                    Err(ImapError::Cancelled) => {
                        stopped_reason = Some("cancelled".to_string());
                        break;
                    }
                    Err(e) => {
                        stopped_reason = Some(e.to_string());
                        break;
                    }
                }
            }

            // 2. APPEND preserving original date & read/starred flags.
            match cancel
                .run(imap_append_message_with_meta_on_session(
                    session,
                    &target_imap,
                    &raw_eml,
                    cand.is_read,
                    cand.is_starred,
                    cand.date_ts,
                ))
                .await
            {
                Ok(()) => {
                    // Best-effort resolve new server UID for the uploaded message.
                    let mut resolved_uid: Option<u32> = None;
                    if !clean_mid.is_empty() {
                        let ex_ok = cancel
                            .run(with_imap_timeout("IMAP EXAMINE post-append", async {
                                session
                                    .examine(&target_imap)
                                    .await
                                    .map_err(|e| map_imap_err("EXAMINE post-append failed", e))
                            }))
                            .await
                            .is_ok();
                        examined = ex_ok;
                        if ex_ok {
                            let query = format!("HEADER Message-ID \"{clean_mid}\"");
                            if let Ok(uids) = cancel
                                .run(with_imap_timeout("IMAP UID SEARCH post-append", async {
                                    uid_search_strict(session, &query).await
                                }))
                                .await
                            {
                                resolved_uid = uids.iter().max().copied();
                            }
                        }
                    } else {
                        examined = false;
                    }
                    let _ = store.mark_divergence_message_uploaded(
                        folder_id,
                        &cand.message_id,
                        resolved_uid,
                    );
                    uploaded_count += 1;
                }
                Err(ImapError::Cancelled) => {
                    stopped_reason = Some("cancelled".to_string());
                    break;
                }
                Err(e) => {
                    // Stop immediately on permanent rejection (OVERQUOTA/NOPERM/etc.) or network failure;
                    // all un-uploaded messages remain safely on local disk for resume.
                    stopped_reason = Some(e.to_string());
                    break;
                }
            }
        }

        if stopped_reason.is_none() {
            let _ = store.finalize_divergence_merge_skipped_headers(folder_id, &skipped_ids);
            Ok(DivergenceResolutionReport {
                folder_id: folder_id.to_string(),
                action: DivergenceResolutionAction::MergeUpload,
                resolved: true,
                processed_count: uploaded_count,
                skipped_headers_only_count,
                deduplicated_count,
                remaining_count: 0,
                quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                archive_account_id: None,
                archive_folder_id: None,
                stopped_reason: None,
            })
        } else {
            let remaining_total = store
                .list_divergence_message_ids(folder_id)
                .map(|s| s.len() as u32)
                .unwrap_or(0);
            Ok(DivergenceResolutionReport {
                folder_id: folder_id.to_string(),
                action: DivergenceResolutionAction::MergeUpload,
                resolved: false,
                processed_count: uploaded_count,
                skipped_headers_only_count,
                deduplicated_count,
                remaining_count: remaining_total,
                quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                archive_account_id: None,
                archive_folder_id: None,
                stopped_reason,
            })
        }
    })
    .await
}

/// Connect over TLS and run B3 resumable merge upload for `folder_id`.
pub async fn merge_upload_divergence_cancellable(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    folder_id: &str,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<DivergenceResolutionReport, ImapError> {
    Box::pin(async move {
        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, _) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let res =
            merge_upload_divergence_on_session(store, eml_store, &mut session, folder_id, cancel)
                .await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

/// Check `folder_imap_name` by `HEADER Message-ID` before calling `APPEND` so retries after crashes
/// never create duplicate copies in the server's Sent folder.
pub async fn imap_append_message_dedup_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    rfc_message_id: &str,
    raw_eml: &[u8],
    seen: bool,
) -> Result<AppendOutcome, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let clean_id = sanitize_imap_search_atom(rfc_message_id);
    if !clean_id.is_empty() {
        match with_imap_timeout("IMAP EXAMINE before APPEND dedup", async {
            session
                .examine(folder_imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("EXAMINE '{folder_imap_name}' failed"), e))
        })
        .await
        {
            Ok(_) => {
                let query = format!("HEADER Message-ID \"{clean_id}\"");
                match with_imap_timeout("IMAP UID SEARCH Message-ID", async {
                    session
                        .uid_search(&query)
                        .await
                        .map_err(|e| map_imap_err("UID SEARCH Message-ID failed", e))
                })
                .await
                {
                    Ok(uids) if !uids.is_empty() => return Ok(AppendOutcome::AlreadyPresent),
                    Ok(_) => {}
                    // Abort immediately on timeout/IO error: the stream is desynchronized and must not be reused.
                    Err(e) if e.is_transient_network() => return Err(e),
                    Err(_) => {}
                }
            }
            Err(e) if e.is_transient_network() => return Err(e),
            Err(_) => {
                // Target Sent folder may not exist yet on the server; try idempotent CREATE before APPEND.
                match imap_ensure_folder_on_session(session, folder_imap_name).await {
                    Ok(_) => {}
                    Err(ce) if ce.is_transient_network() => return Err(ce),
                    Err(_) => {}
                }
            }
        }
    }
    imap_append_message_on_session(session, folder_imap_name, raw_eml, seen).await?;
    Ok(AppendOutcome::Appended)
}

pub async fn imap_append_message_dedup(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    rfc_message_id: &str,
    raw_eml: &[u8],
    seen: bool,
) -> Result<AppendOutcome, ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, _) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_append_message_dedup_on_session(
            &mut session,
            folder_imap_name,
            rfc_message_id,
            raw_eml,
            seen,
        )
        .await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn imap_set_flags(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    uids: &[u32],
    is_read: Option<bool>,
    is_starred: Option<bool>,
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, _) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_set_flags_on_session(&mut session, folder_imap_name, uids, is_read, is_starred).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn imap_move_messages(
    account: &Account,
    password: &str,
    src_folder: &str,
    target_folder: &str,
    uids: &[u32],
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, caps) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_move_messages_on_session(&mut session, &caps, src_folder, target_folder, uids).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

/// Move `uids` from `src_folder` to `target_folder` and best-effort resolve the newly assigned
/// UIDs in `target_folder` using `UID SEARCH HEADER Message-ID` on the same session so immediate
/// undo or subsequent flag/move/delete actions sync cleanly to IMAP.
pub async fn imap_move_messages_and_resolve_uids(
    account: &Account,
    password: &str,
    src_folder: &str,
    target_folder: &str,
    uids: &[u32],
    msg_rfc_ids: &[(String, String)],
) -> Result<std::collections::HashMap<String, u32>, ImapError> {
    match imap_move_messages_and_resolve_uids_with_ensure(
        account,
        password,
        src_folder,
        target_folder,
        uids,
        msg_rfc_ids,
        false,
    )
    .await?
    {
        MoveAndResolveOutcome::Moved { resolved_uids, .. } => Ok(resolved_uids),
        MoveAndResolveOutcome::PermanentRejection { reason, .. } => Err(ImapError::Protocol(reason)),
    }
}

/// Move `uids` from `src_folder` to `target_folder`, optionally ensuring `target_folder` exists
/// via `CREATE` (treating ALREADYEXISTS as success) strictly BEFORE issuing `MOVE`.
/// On explicit permanent server rejection, probes `src_folder` on the same session to verify
/// which source UIDs still exist before returning `MoveAndResolveOutcome::PermanentRejection`.
pub async fn imap_move_messages_and_resolve_uids_with_ensure(
    account: &Account,
    password: &str,
    src_folder: &str,
    target_folder: &str,
    uids: &[u32],
    msg_rfc_ids: &[(String, String)],
    ensure_target_folder: bool,
) -> Result<MoveAndResolveOutcome, ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, caps) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id)
                .await?;
        let mut target_created = false;
        let op_err: Option<ImapError> = if ensure_target_folder && src_folder != target_folder {
            match imap_ensure_folder_on_session(&mut session, target_folder).await {
                Ok(created) => {
                    target_created = created;
                    None
                }
                Err(e) => Some(e),
            }
        } else {
            None
        };
        let move_res = match op_err {
            Some(e) => Err(e),
            None => {
                imap_move_messages_on_session(&mut session, &caps, src_folder, target_folder, uids)
                    .await
            }
        };
        if let Err(err) = move_res {
            if err.is_permanent_rejection() {
                let reason = err.to_string();
                let check =
                    imap_existing_uids_in_folder_on_session(&mut session, src_folder, uids).await;
                logout_with_timeout(&mut session).await;
                return match check {
                    Ok(existing) => Ok(MoveAndResolveOutcome::PermanentRejection {
                        reason,
                        existing_source_uids: Some(existing),
                    }),
                    Err(check_err) if check_err.is_transient_network() => Err(check_err),
                    Err(_) => Ok(MoveAndResolveOutcome::PermanentRejection {
                        reason,
                        existing_source_uids: None,
                    }),
                };
            }
            logout_with_timeout(&mut session).await;
            return Err(err);
        }
        let mut resolved = std::collections::HashMap::new();
        if !msg_rfc_ids.is_empty() && src_folder != target_folder {
            let examined = with_imap_timeout("IMAP EXAMINE after MOVE", async {
                session
                    .examine(target_folder)
                    .await
                    .map_err(|e| map_imap_err(&format!("EXAMINE '{target_folder}' failed"), e))
            })
            .await;
            if examined.is_ok() {
                for (msg_id, rfc_id) in msg_rfc_ids {
                    let clean = sanitize_imap_search_atom(rfc_id);
                    if clean.is_empty() {
                        continue;
                    }
                    let query = format!("HEADER Message-ID \"{clean}\"");
                    match with_imap_timeout("IMAP UID SEARCH moved Message-ID", async {
                        session
                            .uid_search(&query)
                            .await
                            .map_err(|e| map_imap_err("UID SEARCH moved Message-ID failed", e))
                    })
                    .await
                    {
                        Ok(found) => {
                            if let Some(&new_uid) = found.iter().max() {
                                resolved.insert(msg_id.clone(), new_uid);
                            }
                        }
                        Err(e) if e.is_transient_network() => break,
                        Err(_) => {}
                    }
                }
            }
        }
        logout_with_timeout(&mut session).await;
        Ok(MoveAndResolveOutcome::Moved {
            resolved_uids: resolved,
            target_created,
        })
    })
    .await
}

pub async fn imap_delete_permanently(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    uids: &[u32],
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, caps) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_delete_permanently_on_session(&mut session, &caps, folder_imap_name, uids).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn imap_append_message(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    raw_eml: &[u8],
    seen: bool,
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, _) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_append_message_on_session(&mut session, folder_imap_name, raw_eml, seen).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn imap_create_folder_on_session<T>(
    session: &mut Session<T>,
    imap_name: &str,
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    with_imap_timeout("IMAP CREATE", async {
        session
            .create(imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("CREATE '{imap_name}' failed"), e))
    })
    .await
}

pub async fn imap_rename_folder_on_session<T>(
    session: &mut Session<T>,
    old_imap_name: &str,
    new_imap_name: &str,
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    with_imap_timeout("IMAP RENAME", async {
        session
            .rename(old_imap_name, new_imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("RENAME '{old_imap_name}' -> '{new_imap_name}' failed"), e))
    })
    .await
}

pub async fn imap_delete_folder_on_session<T>(
    session: &mut Session<T>,
    imap_name: &str,
) -> Result<(), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    with_imap_timeout("IMAP DELETE", async {
        session
            .delete(imap_name)
            .await
            .map_err(|e| map_imap_err(&format!("DELETE '{imap_name}' failed"), e))
    })
    .await
}

pub async fn imap_create_folder(
    account: &Account,
    password: &str,
    imap_name: &str,
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, _) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_create_folder_on_session(&mut session, imap_name).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn imap_rename_folder(
    account: &Account,
    password: &str,
    old_imap_name: &str,
    new_imap_name: &str,
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, _) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_rename_folder_on_session(&mut session, old_imap_name, new_imap_name).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn imap_delete_folder(
    account: &Account,
    password: &str,
    imap_name: &str,
) -> Result<(), ImapError> {
    Box::pin(async move {
        let client = connect_imap_tls(account).await?;
        let (mut session, _) =
            login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
        let res = imap_delete_folder_on_session(&mut session, imap_name).await;
        logout_with_timeout(&mut session).await;
        res
    })
    .await
}

pub async fn flush_pending_imap_ops_on_session<T>(
    store: &StorageStore,
    session: &mut Session<T>,
    caps: &[String],
    account_id: &str,
) -> Result<usize, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut never = crate::sync::SyncCancelReceiver::never();
    flush_pending_imap_ops_on_session_cancellable(store, session, caps, account_id, &mut never)
        .await
        .map(|r| r.flushed)
}

pub async fn flush_pending_imap_ops_on_session_cancellable<T>(
    store: &StorageStore,
    session: &mut Session<T>,
    caps: &[String],
    account_id: &str,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<FlushPendingOpsReport, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let mut ops = store
        .list_pending_imap_ops(account_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    if ops.is_empty() {
        return Ok(FlushPendingOpsReport::default());
    }
    // Always run `set_flags` before `move`/`delete_permanent` for the same `(folder, uid)`
    // so flag updates queued after a local offline move land before the UID leaves its origin folder.
    ops.sort_by_key(|op| {
        let kind_rank = match op.op_kind.as_str() {
            "set_flags" => 0u8,
            "move" => 1u8,
            "delete_permanent" => 2u8,
            _ => 3u8,
        };
        (kind_rank, op.id)
    });
    let stored_uid_validities: HashMap<String, Option<u32>> = store
        .list_folders(account_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .into_iter()
        .map(|f| (f.imap_name, f.uid_validity))
        .collect();
    // Cache per-folder UIDVALIDITY verification so we check SELECT before any destructive op.
    let mut folder_uidvalidity_ok: HashMap<String, bool> = HashMap::new();
    let mut failed_flag_uids: std::collections::HashSet<(String, u32)> =
        std::collections::HashSet::new();
    let mut ensured_targets: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut report = FlushPendingOpsReport::default();
    for op in ops {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        if op.attempts >= MAX_PENDING_IMAP_OP_ATTEMPTS {
            // Keep dead-lettered non-move ops in `imap_pending_ops`; move ops are rolled back
            // as soon as they reach MAX_PENDING_IMAP_OP_ATTEMPTS.
            continue;
        }
        if op.op_kind == "append_sent" {
            let payload: serde_json::Value =
                serde_json::from_str(&op.payload_json).unwrap_or_default();
            let rel_path = payload
                .get("eml_rel_path")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let target = op
                .target_folder_imap
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&op.src_folder_imap);
            if !ensured_targets.contains(target) && store.folder_needs_remote_create(account_id, target) {
                match cancel
                    .run(imap_ensure_folder_on_session(session, target))
                    .await
                {
                    Ok(created) => {
                        ensured_targets.insert(target.to_string());
                        if created && !report.created_folders.iter().any(|f| f == target) {
                            report.created_folders.push(target.to_string());
                        }
                    }
                    Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                    Err(e) => {
                        let err_msg = e.to_string();
                        if e.is_transient_network() {
                            let _ = store.record_pending_imap_op_transient_error(op.id, &err_msg);
                            return Err(e);
                        }
                        let _ = store.mark_pending_imap_op_failed(op.id, &err_msg);
                        continue;
                    }
                }
            }
            match store.read_eml_bytes(rel_path) {
                Ok(Some(raw_eml)) => {
                    match cancel
                        .run(imap_append_message_on_session(session, target, &raw_eml, true))
                        .await
                    {
                        Ok(()) => {
                            let _ = store.delete_pending_imap_op(op.id);
                            report.flushed += 1;
                        }
                        Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                        Err(e) => {
                            let err_msg = e.to_string();
                            if e.is_transient_network() {
                                let _ = store.record_pending_imap_op_transient_error(op.id, &err_msg);
                                return Err(e);
                            }
                            let _ = store.mark_pending_imap_op_failed(op.id, &err_msg);
                            if op.attempts.saturating_add(1) >= MAX_PENDING_IMAP_OP_ATTEMPTS {
                                eprintln!(
                                    "[imap] dead-lettered pending append_sent op {} (folder={}) after reaching max attempts ({}): {}",
                                    op.id, target, MAX_PENDING_IMAP_OP_ATTEMPTS, err_msg
                                );
                            }
                        }
                    }
                }
                Ok(None) => {
                    let _ = store.delete_pending_imap_op(op.id);
                }
                Err(e) => {
                    let _ = store.mark_pending_imap_op_failed(op.id, &e.to_string());
                }
            }
            continue;
        }
        if op.op_kind == "move"
            && failed_flag_uids.contains(&(op.src_folder_imap.clone(), op.uid))
        {
            continue;
        }
        let valid_folder = match folder_uidvalidity_ok.get(&op.src_folder_imap).copied() {
            Some(v) => v,
            None => {
                let mailbox = cancel
                    .run(with_imap_timeout("IMAP SELECT pending op folder", async {
                        session
                            .select(&op.src_folder_imap)
                            .await
                            .map_err(|e| map_imap_err(&format!("SELECT '{}' failed", op.src_folder_imap), e))
                    }))
                    .await;
                let ok = match mailbox {
                    Ok(mb) => {
                        let local_uv = stored_uid_validities.get(&op.src_folder_imap).copied().flatten();
                        let changed = local_uv.is_some()
                            && mb.uid_validity.is_some()
                            && local_uv != mb.uid_validity;
                        if changed {
                            eprintln!(
                                "[imap] UIDVALIDITY changed for '{}' ({:?} -> {:?}); dropping stale queued ops",
                                op.src_folder_imap, local_uv, mb.uid_validity
                            );
                        }
                        !changed
                    }
                    Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                    Err(e) => {
                        let err_msg = e.to_string();
                        if e.is_transient_network() {
                            let _ = store.record_pending_imap_op_transient_error(op.id, &err_msg);
                            return Err(e);
                        }
                        if let Ok(Some(rb)) = store.mark_pending_imap_op_failed_or_rollback(
                            op.id,
                            &err_msg,
                            MAX_PENDING_IMAP_OP_ATTEMPTS,
                        ) {
                            report.rolled_back_moves.push(rb);
                        }
                        continue;
                    }
                };
                folder_uidvalidity_ok.insert(op.src_folder_imap.clone(), ok);
                ok
            }
        };
        if !valid_folder {
            let _ = store.delete_pending_imap_op(op.id);
            continue;
        }

        // Inner helpers enforce per-command timeouts; avoid wrapping multi-step ops in an outer 30s timeout.
        let res = match op.op_kind.as_str() {
            "set_flags" => {
                let payload: serde_json::Value =
                    serde_json::from_str(&op.payload_json).unwrap_or_default();
                let is_read = payload.get("is_read").and_then(serde_json::Value::as_bool);
                let is_starred = payload.get("is_starred").and_then(serde_json::Value::as_bool);
                cancel
                    .run(imap_set_flags_on_session(
                        session,
                        &op.src_folder_imap,
                        &[op.uid],
                        is_read,
                        is_starred,
                    ))
                    .await
            }
            "move" => {
                let target = op.target_folder_imap.as_deref().unwrap_or("Archive");
                let payload: serde_json::Value =
                    serde_json::from_str(&op.payload_json).unwrap_or_default();
                let ensure_target = payload
                    .get("ensure_target_folder")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false)
                    || store.folder_needs_remote_create(account_id, target);
                let ensure_res = if ensure_target
                    && target != op.src_folder_imap
                    && !ensured_targets.contains(target)
                {
                    match cancel
                        .run(imap_ensure_folder_on_session(session, target))
                        .await
                    {
                        Ok(created) => {
                            ensured_targets.insert(target.to_string());
                            if created && !report.created_folders.iter().any(|f| f == target) {
                                report.created_folders.push(target.to_string());
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    Ok(())
                };
                match ensure_res {
                    Ok(()) => {
                        cancel
                            .run(imap_move_messages_on_session(
                                session,
                                caps,
                                &op.src_folder_imap,
                                target,
                                &[op.uid],
                            ))
                            .await
                    }
                    Err(e) => Err(e),
                }
            }
            "delete_permanent" => {
                cancel
                    .run(imap_delete_permanently_on_session(
                        session,
                        caps,
                        &op.src_folder_imap,
                        &[op.uid],
                    ))
                    .await
            }
            _ => Ok(()),
        };
        match res {
            Ok(()) => {
                let _ = store.delete_pending_imap_op(op.id);
                report.flushed += 1;
            }
            Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
            Err(e) => {
                let err_msg = e.to_string();
                if op.op_kind == "set_flags" {
                    failed_flag_uids.insert((op.src_folder_imap.clone(), op.uid));
                }
                if e.is_transient_network() {
                    let _ = store.record_pending_imap_op_transient_error(op.id, &err_msg);
                    return Err(e);
                }
                if op.op_kind == "move" {
                    let permanent = e.is_permanent_rejection();
                    let exhausted = op.attempts.saturating_add(1) >= MAX_PENDING_IMAP_OP_ATTEMPTS;
                    if permanent || exhausted {
                        match cancel
                            .run(imap_existing_uids_in_folder_on_session(
                                session,
                                &op.src_folder_imap,
                                &[op.uid],
                            ))
                            .await
                        {
                            Ok(existing) if existing.contains(&op.uid) => {
                                match store.rollback_pending_move_op_now(op.id, &err_msg) {
                                    Ok(Some(rb)) => {
                                        eprintln!(
                                            "[imap] rolled back pending move op {} (msg={}, {} -> {}, uid={}, permanent={}): {}",
                                            op.id, rb.message_id, rb.src_folder_imap, rb.target_folder_imap, rb.uid, permanent, err_msg
                                        );
                                        report.rolled_back_moves.push(rb);
                                    }
                                    Ok(None) => {}
                                    Err(db_err) => {
                                        eprintln!("[imap] failed to roll back pending move op {}: {db_err}", op.id);
                                    }
                                }
                            }
                            Ok(_) => {
                                eprintln!(
                                    "[imap] move op {} rejected ({}) but source uid {} no longer exists in '{}'; dropping pending op without local rollback",
                                    op.id, err_msg, op.uid, op.src_folder_imap
                                );
                                let _ = store.delete_pending_imap_op(op.id);
                            }
                            Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                            Err(check_err) if check_err.is_transient_network() => {
                                let _ = store.record_pending_imap_op_transient_error(
                                    op.id,
                                    &check_err.to_string(),
                                );
                                return Err(check_err);
                            }
                            Err(check_err) => {
                                eprintln!(
                                    "[imap] move op {} rejected ({}) and source folder '{}' check failed ({}); dropping pending op without local rollback",
                                    op.id, err_msg, op.src_folder_imap, check_err
                                );
                                let _ = store.delete_pending_imap_op(op.id);
                            }
                        }
                    } else {
                        let _ = store.mark_pending_imap_op_failed(op.id, &err_msg);
                    }
                    continue;
                }
                match store.mark_pending_imap_op_failed_or_rollback(
                    op.id,
                    &err_msg,
                    MAX_PENDING_IMAP_OP_ATTEMPTS,
                ) {
                    Ok(Some(rb)) => {
                        eprintln!(
                            "[imap] rolled back pending move op {} (msg={}, {} -> {}, uid={}) after reaching max attempts ({}): {}",
                            op.id, rb.message_id, rb.src_folder_imap, rb.target_folder_imap, rb.uid, MAX_PENDING_IMAP_OP_ATTEMPTS, err_msg
                        );
                        report.rolled_back_moves.push(rb);
                    }
                    Ok(None) => {
                        if op.attempts.saturating_add(1) >= MAX_PENDING_IMAP_OP_ATTEMPTS {
                            eprintln!(
                                "[imap] dead-lettered pending op {} (kind={}, folder={}, uid={}) after reaching max attempts ({}): {}",
                                op.id, op.op_kind, op.src_folder_imap, op.uid, MAX_PENDING_IMAP_OP_ATTEMPTS, err_msg
                            );
                        }
                    }
                    Err(db_err) => {
                        eprintln!("[imap] failed to record/rollback pending op {}: {db_err}", op.id);
                    }
                }
                // Protocol errors (NO/BAD) affect only this op; continue flushing remaining ops.
            }
        }
    }
    Ok(report)
}

/// Connect to the account's IMAP server and flush queued pending operations.
pub async fn flush_pending_imap_ops(
    store: &StorageStore,
    account: &Account,
    password: &str,
) -> Result<usize, ImapError> {
    let mut never = crate::sync::SyncCancelReceiver::never();
    flush_pending_imap_ops_cancellable_report(store, account, password, &mut never)
        .await
        .map(|r| r.flushed)
}

pub async fn flush_pending_imap_ops_cancellable(
    store: &StorageStore,
    account: &Account,
    password: &str,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<usize, ImapError> {
    flush_pending_imap_ops_cancellable_report(store, account, password, cancel)
        .await
        .map(|r| r.flushed)
}

pub async fn flush_pending_imap_ops_cancellable_report(
    store: &StorageStore,
    account: &Account,
    password: &str,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<FlushPendingOpsReport, ImapError> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, caps) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let res = flush_pending_imap_ops_on_session_cancellable(
            store,
            &mut session,
            &caps,
            &account.id,
            cancel,
        )
        .await;
        if !cancel.is_cancelled() && !matches!(res, Err(ImapError::Cancelled)) {
            logout_with_timeout(&mut session).await;
        }
        res
    })
    .await
}

/// Verify IMAP IDLE round-trip (enter IDLE, wait for server push or timeout, send DONE, recover session).
#[cfg(test)]
pub(crate) async fn probe_idle_once<T>(
    mut client: Client<T>,
    username: &str,
    password: &str,
    send_imap_id: bool,
    wait_timeout: Duration,
) -> Result<bool, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let _ = client
        .read_response()
        .await
        .map_err(|e| ImapError::Protocol(format!("greeting failed: {e}")))?;
    let (mut session, _) =
        login_and_prepare_session(client, username, password, send_imap_id).await?;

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
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    /// Loopback mock IMAP server enforcing NetEase-style RFC 2971 ID before SELECT/LIST,
    /// returning Modified UTF-7 Chinese folders, recording commands, and pushing an IDLE update.
    async fn spawn_mock_imap_server(
        push_idle_exists: bool,
        caps_line: &'static str,
        recorded_cmds: Arc<Mutex<Vec<String>>>,
    ) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr
                .write_all(format!("* OK [CAPABILITY {caps_line}] RustyFox Mock IMAP ready\r\n").as_bytes())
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
                recorded_cmds.lock().unwrap().push(trimmed.to_string());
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
                                format!("* CAPABILITY {caps_line}\r\n{tag} OK CAPABILITY completed\r\n")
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
                    "UID" => {
                        let _ = wr.write_all(format!("{tag} OK UID completed\r\n").as_bytes()).await;
                    }
                    "EXPUNGE" => {
                        let _ = wr.write_all(format!("{tag} OK EXPUNGE completed\r\n").as_bytes()).await;
                    }
                    "CREATE" => {
                        let _ = wr.write_all(format!("{tag} OK CREATE completed\r\n").as_bytes()).await;
                    }
                    "RENAME" => {
                        let _ = wr.write_all(format!("{tag} OK RENAME completed\r\n").as_bytes()).await;
                    }
                    "DELETE" => {
                        let _ = wr.write_all(format!("{tag} OK DELETE completed\r\n").as_bytes()).await;
                    }
                    "APPEND" => {
                        // Read `{N}` literal length
                        if let Some(open) = trimmed.rfind('{')
                            && let Some(close) = trimmed.rfind('}')
                            && let Ok(len) = trimmed[open + 1..close].parse::<usize>()
                        {
                            let _ = wr.write_all(b"+ Ready for literal data\r\n").await;
                            let mut buf = vec![0u8; len + 2];
                            let _ = tokio::io::AsyncReadExt::read_exact(&mut reader, &mut buf).await;
                        }
                        let _ = wr.write_all(format!("{tag} OK APPEND completed\r\n").as_bytes()).await;
                    }
                    "IDLE" => {
                        let _ = wr.write_all(b"+ idling\r\n").await;
                        if push_idle_exists {
                            tokio::time::sleep(Duration::from_millis(30)).await;
                            let _ = wr.write_all(b"* 2 EXISTS\r\n").await;
                        }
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
        let cmds = Arc::new(Mutex::new(Vec::new()));
        let addr = spawn_mock_imap_server(false, "IMAP4rev1 IDLE ID", cmds).await;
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
        let cmds = Arc::new(Mutex::new(Vec::new()));
        let addr = spawn_mock_imap_server(true, "IMAP4rev1 IDLE ID", cmds).await;
        let stream = TcpStream::connect(addr).await.expect("connect");
        let client = Client::new(stream);
        let got_push = probe_idle_once(client, "user@163.com", "secret", true, Duration::from_secs(2))
            .await
            .expect("idle probe");
        assert!(got_push);
    }

    #[tokio::test]
    async fn starttls_negotiates_cleanly_and_rejects_injected_pipelining() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            s.write_all(b"* OK IMAP4rev1 STARTTLS ready\r\n").await.unwrap();
            let mut buf = [0u8; 256];
            let n = tokio::io::AsyncReadExt::read(&mut s, &mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"A000 STARTTLS\r\n");
            s.write_all(b"A000 OK Begin TLS negotiation\r\n").await.unwrap();
            // Wait for client's post-STARTTLS marker (simulating ClientHello) before replying
            let mut ch = [0u8; 12];
            tokio::io::AsyncReadExt::read_exact(&mut s, &mut ch).await.unwrap();
            assert_eq!(&ch, b"CLIENT_HELLO");
            s.write_all(b"TLS_HANDSHAKE_MARKER").await.unwrap();
        });

        let stream = TcpStream::connect(addr).await.unwrap();
        let mut raw = perform_starttls_on_stream(stream).await.expect("starttls ok");
        raw.write_all(b"CLIENT_HELLO").await.unwrap();
        let mut marker = [0u8; 20];
        tokio::io::AsyncReadExt::read_exact(&mut raw, &mut marker).await.unwrap();
        assert_eq!(&marker, b"TLS_HANDSHAKE_MARKER");
        server.await.unwrap();

        // Now verify injected response after STARTTLS OK is rejected
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener2.accept().await.unwrap();
            s.write_all(b"* OK ready\r\n").await.unwrap();
            let mut buf = [0u8; 128];
            let _ = tokio::io::AsyncReadExt::read(&mut s, &mut buf).await;
            s.write_all(b"A000 OK Begin TLS\r\n* PREAUTH injected\r\n").await.unwrap();
        });
        let s2 = TcpStream::connect(addr2).await.unwrap();
        let err = perform_starttls_on_stream(s2).await.unwrap_err();
        assert!(err.to_string().contains("unexpected trailing plaintext"));
    }

    #[tokio::test]
    async fn writeback_helpers_send_store_move_copy_expunge_and_append() {
        // 1. Server supporting MOVE
        let cmds1 = Arc::new(Mutex::new(Vec::new()));
        let addr1 = spawn_mock_imap_server(false, "IMAP4rev1 ID MOVE UIDPLUS", cmds1.clone()).await;
        let mut client1 = Client::new(TcpStream::connect(addr1).await.unwrap());
        let _ = client1.read_response().await.unwrap();
        let (mut sess1, caps1) = login_and_prepare_session(client1, "u", "p", true).await.unwrap();
        imap_set_flags_on_session(&mut sess1, "INBOX", &[1, 2, 3, 5], Some(true), Some(true))
            .await
            .unwrap();
        imap_move_messages_on_session(&mut sess1, &caps1, "INBOX", "Archive", &[1, 2])
            .await
            .unwrap();
        imap_append_message_on_session(&mut sess1, "Sent", b"Subject: Hi\r\n\r\nBody", true)
            .await
            .unwrap();
        let _ = sess1.logout().await;

        let log1 = cmds1.lock().unwrap().join("\n");
        assert!(log1.contains("UID STORE 1:3,5 +FLAGS.SILENT (\\Seen)"));
        assert!(log1.contains("UID STORE 1:3,5 +FLAGS.SILENT (\\Flagged)"));
        assert!(log1.contains("UID MOVE 1:2 \"Archive\"") || log1.contains("UID MOVE 1:2 Archive"));
        assert!(log1.contains("APPEND \"Sent\" (\\Seen)") || log1.contains("APPEND Sent (\\Seen)"));

        // 2. Server WITHOUT MOVE but WITH UIDPLUS -> falls back to UID COPY + Deleted + UID EXPUNGE
        let cmds2 = Arc::new(Mutex::new(Vec::new()));
        let addr2 = spawn_mock_imap_server(false, "IMAP4rev1 ID UIDPLUS", cmds2.clone()).await;
        let mut client2 = Client::new(TcpStream::connect(addr2).await.unwrap());
        let _ = client2.read_response().await.unwrap();
        let (mut sess2, caps2) = login_and_prepare_session(client2, "u", "p", true).await.unwrap();
        imap_move_messages_on_session(&mut sess2, &caps2, "INBOX", "Trash", &[7])
            .await
            .unwrap();
        imap_delete_permanently_on_session(&mut sess2, &caps2, "Trash", &[7])
            .await
            .unwrap();
        let _ = sess2.logout().await;

        let log2 = cmds2.lock().unwrap().join("\n");
        assert!(log2.contains("UID COPY 7 \"Trash\"") || log2.contains("UID COPY 7 Trash"));
        assert!(log2.contains("UID STORE 7 +FLAGS.SILENT (\\Deleted)"));
        assert!(log2.contains("UID EXPUNGE 7"));

        // 3. Server with NEITHER MOVE NOR UIDPLUS -> refuses mailbox-wide EXPUNGE and skips UID COPY.
        let cmds3 = Arc::new(Mutex::new(Vec::new()));
        let addr3 = spawn_mock_imap_server(false, "IMAP4rev1 ID", cmds3.clone()).await;
        let mut client3 = Client::new(TcpStream::connect(addr3).await.unwrap());
        let _ = client3.read_response().await.unwrap();
        let (mut sess3, caps3) = login_and_prepare_session(client3, "u", "p", true).await.unwrap();
        assert!(
            imap_move_messages_on_session(&mut sess3, &caps3, "INBOX", "Trash", &[9])
                .await
                .is_err()
        );
        assert!(
            imap_delete_permanently_on_session(&mut sess3, &caps3, "Trash", &[9])
                .await
                .is_err()
        );
        let _ = sess3.logout().await;
        let log3 = cmds3.lock().unwrap().join("\n");
        assert!(!log3.contains("EXPUNGE"));
        assert!(!log3.contains("UID COPY"));
    }

    #[tokio::test]
    async fn a1_probe_filters_noselect_nonexistent_returns_delimiter_and_handles_gmail_and_inbox_prefix() {
        // Custom mock server returning configurable LIST lines.
        async fn spawn_list_server(list_lines: &'static str) -> std::net::SocketAddr {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local_addr");
            tokio::spawn(async move {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                let (rd, mut wr) = socket.into_split();
                let mut reader = BufReader::new(rd);
                let _ = wr
                    .write_all(b"* OK [CAPABILITY IMAP4rev1 SPECIAL-USE] Mock Ready\r\n")
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    let mut parts = line.trim().splitn(3, ' ');
                    let tag = parts.next().unwrap_or("");
                    let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                    match cmd.as_str() {
                        "LOGIN" => {
                            let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                        }
                        "CAPABILITY" => {
                            let _ = wr
                                .write_all(format!("* CAPABILITY IMAP4rev1 SPECIAL-USE\r\n{tag} OK\r\n").as_bytes())
                                .await;
                        }
                        "LIST" => {
                            let _ = wr
                                .write_all(format!("{list_lines}{tag} OK LIST\r\n").as_bytes())
                                .await;
                        }
                        "LOGOUT" => {
                            let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await;
                            break;
                        }
                        _ => {
                            let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                        }
                    }
                }
            });
            addr
        }

        // 1. Gmail-style LIST: \Noselect container + \NonExistent ghost + \All without \Archive.
        let gmail_addr = spawn_list_server(
            "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
             * LIST (\\HasChildren \\Noselect) \"/\" \"[Gmail]\"\r\n\
             * LIST (\\NonExistent) \"/\" \"[Gmail]/OldGhost\"\r\n\
             * LIST (\\HasNoChildren \\All) \"/\" \"[Gmail]/All Mail\"\r\n\
             * LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/Sent Mail\"\r\n\
             * LIST (\\HasNoChildren \\Drafts) \"/\" \"[Gmail]/Drafts\"\r\n\
             * LIST (\\HasNoChildren \\Trash) \"/\" \"[Gmail]/Trash\"\r\n\
             * LIST (\\HasNoChildren \\Junk) \"/\" \"[Gmail]/Spam\"\r\n",
        )
        .await;
        let client = Client::new(TcpStream::connect(gmail_addr).await.unwrap());
        let report = run_probe_on_client(client, "u@gmail.com", "p", false).await.unwrap();
        assert_eq!(report.delimiter.as_deref(), Some("/"));
        assert_eq!(report.namespace_prefix, None);
        assert!(
            !report.folders.iter().any(|f| f.imap_name == "[Gmail]" || f.imap_name == "[Gmail]/OldGhost"),
            "\\Noselect and \\NonExistent must be filtered out"
        );
        let all_mail = report.folders.iter().find(|f| f.imap_name == "[Gmail]/All Mail").unwrap();
        assert_eq!(all_mail.role, FolderRole::Archive);
        assert!(all_mail.is_all_mail);

        // 2. Server with BOTH \Archive and \All -> \All must NOT become Archive.
        let both_addr = spawn_list_server(
            "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
             * LIST (\\HasNoChildren \\Archive) \"/\" \"Archive\"\r\n\
             * LIST (\\HasNoChildren \\All) \"/\" \"All Mail\"\r\n",
        )
        .await;
        let client2 = Client::new(TcpStream::connect(both_addr).await.unwrap());
        let rep2 = run_probe_on_client(client2, "u@example.com", "p", false).await.unwrap();
        assert_eq!(
            rep2.folders.iter().find(|f| f.imap_name == "Archive").unwrap().role,
            FolderRole::Archive
        );
        let all2 = rep2.folders.iter().find(|f| f.imap_name == "All Mail").unwrap();
        assert_eq!(all2.role, FolderRole::Custom);
        assert!(all2.is_all_mail);

        // 3. INBOX. dot-delimited namespace server (Cyrus/Courier style).
        let dot_addr = spawn_list_server(
            "* LIST (\\HasChildren) \".\" \"INBOX\"\r\n\
             * LIST (\\HasNoChildren \\Sent) \".\" \"INBOX.Sent\"\r\n\
             * LIST (\\HasNoChildren \\Drafts) \".\" \"INBOX.Drafts\"\r\n\
             * LIST (\\HasNoChildren \\Trash) \".\" \"INBOX.Trash\"\r\n",
        )
        .await;
        let client3 = Client::new(TcpStream::connect(dot_addr).await.unwrap());
        let rep3 = run_probe_on_client(client3, "u@example.com", "p", false).await.unwrap();
        assert_eq!(rep3.delimiter.as_deref(), Some("."));
        assert_eq!(rep3.namespace_prefix.as_deref(), Some("INBOX."));
    }

    #[test]
    fn builds_windows_native_rustls_client_config() {
        let cfg = build_client_config().expect("windows native rustls root store");
        assert!(!cfg.alpn_protocols.contains(&b"invalid".to_vec()));
    }

    #[test]
    fn exact_capability_and_rfc6154_special_use_matching() {
        use rustyfox_core::mime::infer_folder_role;
        let caps = vec!["IMAP4rev1".to_string(), "IDLE".to_string(), "UIDPLUS".to_string(), "X-MOVE".to_string()];
        assert!(has_cap(&caps, "IDLE"));
        assert!(!has_cap(&caps, "ID"), "IDLE/UIDPLUS must not falsely match ID");
        assert!(!has_cap(&caps, "MOVE"), "X-MOVE must not falsely match MOVE");

        let sent_attrs = name_attributes_to_rfc_strings(&[NameAttribute::Sent]);
        let sent_refs: Vec<&str> = sent_attrs.iter().map(String::as_str).collect();
        assert_eq!(infer_folder_role("Sent Items", &sent_refs), FolderRole::Sent);

        let bin_attrs = name_attributes_to_rfc_strings(&[NameAttribute::Trash]);
        let bin_refs: Vec<&str> = bin_attrs.iter().map(String::as_str).collect();
        assert_eq!(infer_folder_role("[Gmail]/Bin", &bin_refs), FolderRole::Trash);
    }

    #[tokio::test]
    async fn folder_crud_helpers_send_create_rename_delete_with_mutf7() {
        use rustyfox_core::mime::encode_mutf7_folder;

        let cmds = Arc::new(Mutex::new(Vec::new()));
        let addr = spawn_mock_imap_server(false, "IMAP4rev1 ID", cmds.clone()).await;
        let mut client = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = client.read_response().await.unwrap();
        let (mut sess, _) = login_and_prepare_session(client, "u", "p", true).await.unwrap();

        let created = encode_mutf7_folder("项目归档");
        let renamed = encode_mutf7_folder("历史归档");
        imap_create_folder_on_session(&mut sess, &created).await.unwrap();
        imap_rename_folder_on_session(&mut sess, &created, &renamed).await.unwrap();
        imap_delete_folder_on_session(&mut sess, &renamed).await.unwrap();
        let _ = sess.logout().await;

        let log = cmds.lock().unwrap().join("\n");
        assert!(log.contains(&format!("CREATE \"{created}\"")) || log.contains(&format!("CREATE {created}")));
        assert!(log.contains(&format!("RENAME \"{created}\" \"{renamed}\"")) || log.contains(&format!("RENAME {created} {renamed}")));
        assert!(log.contains(&format!("DELETE \"{renamed}\"")) || log.contains(&format!("DELETE {renamed}")));
    }

    #[tokio::test]
    async fn collect_stream_with_idle_timeout_resets_per_item_and_rejects_stalls() {
        use futures_util::stream;

        // 4 items * 45ms = 180ms total, exceeding per_item_timeout (80ms) while each gap stays under 80ms.
        let paced = stream::unfold(0usize, |idx| async move {
            if idx >= 4 {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(45)).await;
            Some((Ok::<usize, async_imap::error::Error>(idx), idx + 1))
        });
        let collected = collect_stream_with_idle_timeout(
            "paced stream",
            paced,
            Duration::from_millis(80),
            Duration::from_secs(2),
        )
        .await
        .expect("per-item reset allows total duration > per_item_timeout");
        assert_eq!(collected, vec![0, 1, 2, 3]);

        // Stalling longer than per_item_timeout triggers TimedOut.
        let stalled = stream::unfold(0usize, |idx| async move {
            if idx == 0 {
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            Some((Ok::<usize, async_imap::error::Error>(idx), idx + 1))
        });
        let err = collect_stream_with_idle_timeout(
            "stalled stream",
            stalled,
            Duration::from_millis(40),
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ImapError::Io(ref io) if io.kind() == std::io::ErrorKind::TimedOut));

        // Healthy items exceeding max_total hits total cap.
        let capped = stream::unfold(0usize, |idx| async move {
            tokio::time::sleep(Duration::from_millis(35)).await;
            Some((Ok::<usize, async_imap::error::Error>(idx), idx + 1))
        });
        let cap_err = collect_stream_with_idle_timeout(
            "capped stream",
            capped,
            Duration::from_millis(100),
            Duration::from_millis(80),
        )
        .await
        .unwrap_err();
        assert!(matches!(cap_err, ImapError::Io(ref io) if io.kind() == std::io::ErrorKind::TimedOut));
    }

    #[tokio::test]
    async fn flush_pending_ops_survives_ten_network_failures_and_dead_letters_after_five_server_rejections() {
        let store = StorageStore::open_in_memory().expect("in-memory db");
        let acct = Account {
            id: "acc_retry".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "retry@example.com".into(),
            display_name: "Retry".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: 143,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "retry@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let mut inbox = store
            .get_or_create_folder(&acct.id, "INBOX", FolderRole::Inbox)
            .unwrap();
        inbox.uid_validity = Some(42);
        store.upsert_folder(&inbox).unwrap();

        let op_id = store
            .enqueue_imap_op(
                &acct.id,
                "set_flags",
                "INBOX",
                None,
                7,
                r#"{"is_read":true,"is_starred":null}"#,
                "",
            )
            .unwrap();

        // Spawn a mock IMAP server that drops the TCP connection during UID STORE for the first 10 connections,
        // then succeeds on connection #11.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let conn_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let conn_count_srv = Arc::clone(&conn_count);
        let srv = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let n = conn_count_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr
                        .write_all(b"* OK [CAPABILITY IMAP4rev1 UIDPLUS] Ready\r\n")
                        .await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(read) = reader.read_line(&mut line).await else {
                            break;
                        };
                        if read == 0 {
                            break;
                        }
                        let trimmed = line.trim();
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        match cmd.as_str() {
                            "LOGIN" => {
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr
                                    .write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                                    .await;
                            }
                            "SELECT" => {
                                let _ = wr
                                    .write_all(format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 42] ok\r\n{tag} OK SELECT\r\n").as_bytes())
                                    .await;
                            }
                            "UID" => {
                                if n < 10 {
                                    // Simulate network disconnect during writeback
                                    break;
                                }
                                let _ = wr.write_all(format!("{tag} OK UID STORE\r\n").as_bytes()).await;
                            }
                            "LOGOUT" => {
                                let _ = wr.write_all(format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes()).await;
                                break;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });

        for attempt in 0..10 {
            let mut client = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = client.read_response().await.unwrap();
            let (mut sess, caps) = login_and_prepare_session(client, "u", "p", false)
                .await
                .unwrap();
            let res = flush_pending_imap_ops_on_session(&store, &mut sess, &caps, &acct.id).await;
            assert!(
                res.is_err(),
                "attempt {attempt}: network drop should return Err"
            );
            let pending = store.list_pending_imap_ops(&acct.id).unwrap();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].id, op_id);
            assert_eq!(
                pending[0].attempts, 0,
                "network error must not consume permanent retry attempts"
            );
            assert!(!pending[0].last_error.is_empty());
        }

        // 11th attempt: network recovered -> op flushes cleanly!
        let mut client = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = client.read_response().await.unwrap();
        let (mut sess, caps) = login_and_prepare_session(client, "u", "p", false)
            .await
            .unwrap();
        let flushed = flush_pending_imap_ops_on_session(&store, &mut sess, &caps, &acct.id)
            .await
            .expect("flush succeeds once network recovers");
        assert_eq!(flushed, 1);
        assert!(store.list_pending_imap_ops(&acct.id).unwrap().is_empty());
        srv.abort();

        // Now verify explicit server NO rejections DO count toward MAX_PENDING_IMAP_OP_ATTEMPTS (5),
        // dead-letter at 5, and succeed again once reset_pending_imap_op_attempts is called.
        let rej_id = store
            .enqueue_imap_op(
                &acct.id,
                "set_flags",
                "INBOX",
                None,
                9,
                r#"{"is_read":true,"is_starred":null}"#,
                "",
            )
            .unwrap();
        let reject_mode = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let reject_mode_srv = Arc::clone(&reject_mode);
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let srv2 = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener2.accept().await else {
                    break;
                };
                let rej_flag = Arc::clone(&reject_mode_srv);
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr
                        .write_all(b"* OK [CAPABILITY IMAP4rev1 UIDPLUS] Ready\r\n")
                        .await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(read) = reader.read_line(&mut line).await else {
                            break;
                        };
                        if read == 0 {
                            break;
                        }
                        let mut parts = line.trim().splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        match cmd.as_str() {
                            "LOGIN" => {
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr
                                    .write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                                    .await;
                            }
                            "SELECT" => {
                                let _ = wr
                                    .write_all(format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 42] ok\r\n{tag} OK SELECT\r\n").as_bytes())
                                    .await;
                            }
                            "UID" => {
                                if rej_flag.load(std::sync::atomic::Ordering::SeqCst) {
                                    let _ = wr
                                        .write_all(format!("{tag} NO [CANNOT] readonly mailbox\r\n").as_bytes())
                                        .await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK UID STORE\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => {
                                let _ = wr.write_all(format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes()).await;
                                break;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });

        for expected in 1..=MAX_PENDING_IMAP_OP_ATTEMPTS {
            let mut c = Client::new(TcpStream::connect(addr2).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, caps) = login_and_prepare_session(c, "u", "p", false).await.unwrap();
            let n = flush_pending_imap_ops_on_session(&store, &mut s, &caps, &acct.id)
                .await
                .expect("protocol error continues without aborting session");
            assert_eq!(n, 0);
            let op = store.get_pending_imap_op(rej_id).unwrap().expect("op kept");
            assert_eq!(op.attempts, expected);
        }

        // Server now accepts, but dead-lettered op is skipped until reset.
        reject_mode.store(false, std::sync::atomic::Ordering::SeqCst);
        {
            let mut c = Client::new(TcpStream::connect(addr2).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, caps) = login_and_prepare_session(c, "u", "p", false).await.unwrap();
            let n = flush_pending_imap_ops_on_session(&store, &mut s, &caps, &acct.id)
                .await
                .unwrap();
            assert_eq!(n, 0, "dead-lettered op must remain skipped until explicitly retried");
        }
        assert!(store.reset_pending_imap_op_attempts(rej_id).unwrap());
        {
            let mut c = Client::new(TcpStream::connect(addr2).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, caps) = login_and_prepare_session(c, "u", "p", false).await.unwrap();
            let n = flush_pending_imap_ops_on_session(&store, &mut s, &caps, &acct.id)
                .await
                .unwrap();
            assert_eq!(n, 1, "reset op flushes cleanly");
        }
        assert!(store.list_pending_imap_ops(&acct.id).unwrap().is_empty());
        srv2.abort();
    }

    #[tokio::test]
    async fn p0_append_dedup_aborts_on_network_drop_instead_of_reusing_desynced_session() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let append_seen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let append_seen_srv = append_seen.clone();
        let srv = tokio::spawn(async move {
            let Ok((sock, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = sock.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] ready\r\n").await;
            let mut line = String::new();
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                let mut parts = line.trim().splitn(3, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                match cmd.as_str() {
                    "LOGIN" => {
                        let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                    }
                    "CAPABILITY" => {
                        let _ = wr
                            .write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                            .await;
                    }
                    "EXAMINE" => {
                        // Drop TCP socket abruptly during EXAMINE!
                        drop(wr);
                        break;
                    }
                    "APPEND" => {
                        append_seen_srv.store(true, std::sync::atomic::Ordering::SeqCst);
                        break;
                    }
                    _ => {
                        let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                    }
                }
            }
        });

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, _) = login_and_prepare_session(c, "u", "p", false).await.unwrap();
        let err = imap_append_message_dedup_on_session(
            &mut s,
            "Sent",
            "<mid@example.com>",
            b"From: a@example.com\r\n\r\nhi\r\n",
            true,
        )
        .await
        .expect_err("network drop during EXAMINE must abort immediately");
        assert!(err.is_transient_network(), "expected transient network error, got: {err:?}");
        assert!(!append_seen.load(std::sync::atomic::Ordering::SeqCst));
        srv.abort();
    }

    #[test]
    fn a4_parse_imap_namespace_and_permanent_rejection_classification() {
        assert_eq!(
            parse_imap_namespace_response(r#"* NAMESPACE (("INBOX." ".")) NIL NIL"#),
            Some(PersonalNamespace {
                prefix: "INBOX.".into(),
                delimiter: Some(".".into()),
            })
        );
        assert_eq!(
            parse_imap_namespace_response(r#"* NAMESPACE (("" "/")) (("Other Users/" "/")) NIL"#),
            Some(PersonalNamespace {
                prefix: String::new(),
                delimiter: Some("/".into()),
            })
        );
        assert_eq!(
            parse_imap_namespace_response(r#"* NAMESPACE (("" "\\")) NIL NIL"#),
            Some(PersonalNamespace {
                prefix: String::new(),
                delimiter: Some("\\".into()),
            })
        );
        assert_eq!(
            parse_imap_namespace_response(r#"* NAMESPACE (("INBOX." NIL)) NIL NIL"#),
            Some(PersonalNamespace {
                prefix: "INBOX.".into(),
                delimiter: None,
            })
        );
        assert_eq!(parse_imap_namespace_response("* NAMESPACE NIL NIL NIL"), None);

        // Permanent rejections vs transient/retryable errors.
        for msg in [
            "CREATE 'Archive' failed: no response: [CANNOT] cannot create",
            "MOVE failed: [OVERQUOTA] Quota exceeded",
            "SELECT failed: [READ-ONLY] Mailbox is read-only",
            "CREATE failed: [NOPERM] Permission denied",
            "CREATE failed: Too many mailboxes (folder limit reached)",
        ] {
            assert!(
                ImapError::Protocol(msg.into()).is_permanent_rejection(),
                "expected permanent rejection for: {msg}"
            );
        }
        assert!(!ImapError::Io(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset")).is_permanent_rejection());
        assert!(!ImapError::Protocol("MOVE failed: [TRYCREATE] try again".into()).is_permanent_rejection());
        assert!(!ImapError::Protocol("MOVE failed: temporary server busy".into()).is_permanent_rejection());
    }

    #[tokio::test]
    async fn a4_probe_uses_rfc2342_namespace_and_falls_back_when_unsupported() {
        // Server A: advertises NAMESPACE and returns INBOX. prefix even when LIST only has INBOX.
        let listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_a = listener_a.local_addr().unwrap();
        let srv_a = tokio::spawn(async move {
            let Ok((sock, _)) = listener_a.accept().await else { return };
            let (rd, mut wr) = sock.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 NAMESPACE] ready\r\n").await;
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                let mut parts = line.trim().splitn(3, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                match cmd.as_str() {
                    "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                    "CAPABILITY" => {
                        let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 NAMESPACE\r\n{tag} OK\r\n").as_bytes()).await;
                    }
                    "NAMESPACE" => {
                        let _ = wr.write_all(format!("* NAMESPACE ((\"INBOX.\" \".\")) NIL NIL\r\n{tag} OK NAMESPACE\r\n").as_bytes()).await;
                    }
                    "LIST" => {
                        let _ = wr.write_all(format!("* LIST () \".\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await;
                    }
                    "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                    _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                }
            }
        });
        let client_a = Client::new(TcpStream::connect(addr_a).await.unwrap());
        let rep_a = run_probe_on_client(client_a, "u", "p", false).await.unwrap();
        assert_eq!(rep_a.namespace_prefix.as_deref(), Some("INBOX."));
        assert_eq!(rep_a.delimiter.as_deref(), Some("."));
        srv_a.abort();

        // Server B: NO NAMESPACE capability -> falls back cleanly to infer_namespace_prefix_from_folders.
        let listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_b = listener_b.local_addr().unwrap();
        let srv_b = tokio::spawn(async move {
            let Ok((sock, _)) = listener_b.accept().await else { return };
            let (rd, mut wr) = sock.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] ready\r\n").await;
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                let mut parts = line.trim().splitn(3, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                match cmd.as_str() {
                    "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                    "CAPABILITY" => {
                        let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await;
                    }
                    "LIST" => {
                        let _ = wr.write_all(
                            format!(
                                "* LIST () \".\" \"INBOX\"\r\n* LIST (\\Sent) \".\" \"INBOX.Sent\"\r\n{tag} OK LIST\r\n"
                            ).as_bytes(),
                        ).await;
                    }
                    "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                    _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                }
            }
        });
        let client_b = Client::new(TcpStream::connect(addr_b).await.unwrap());
        let rep_b = run_probe_on_client(client_b, "u", "p", false).await.unwrap();
        assert_eq!(rep_b.namespace_prefix.as_deref(), Some("INBOX."));
        assert_eq!(rep_b.delimiter.as_deref(), Some("."));
        srv_b.abort();
    }

    #[tokio::test]
    async fn a4_permanent_rejection_rolls_back_immediately_when_source_exists_and_skips_when_gone() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // Server rejects MOVE with [OVERQUOTA]; UID 10 STILL exists in INBOX, UID 20 is ALREADY GONE!
        let srv = tokio::spawn(async move {
            let Ok((sock, _)) = listener.accept().await else { return };
            let (rd, mut wr) = sock.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 MOVE] ready\r\n").await;
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                let mut parts = line.trim().splitn(3, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                let rest = parts.next().unwrap_or("");
                match cmd.as_str() {
                    "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                    "CAPABILITY" => {
                        let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 MOVE\r\n{tag} OK\r\n").as_bytes()).await;
                    }
                    "SELECT" => {
                        let _ = wr.write_all(format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n{tag} OK SELECT\r\n").as_bytes()).await;
                    }
                    "UID" => {
                        let upper = rest.to_ascii_uppercase();
                        if upper.starts_with("MOVE") {
                            let _ = wr.write_all(format!("{tag} NO [OVERQUOTA] Mailbox quota exceeded\r\n").as_bytes()).await;
                        } else if upper.starts_with("FETCH 10") {
                            let _ = wr.write_all(format!("* 1 FETCH (UID 10)\r\n{tag} OK FETCH\r\n").as_bytes()).await;
                        } else if upper.starts_with("FETCH 20") {
                            // UID 20 no longer exists on server!
                            let _ = wr.write_all(format!("{tag} OK FETCH\r\n").as_bytes()).await;
                        } else {
                            let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                        }
                    }
                    "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                    _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                }
            }
        });

        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account {
            id: "acc_perm".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "p@example.com".into(),
            display_name: "P".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "p@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&rustyfox_core::model::Folder {
                id: "fld_in".into(),
                account_id: acct.id.clone(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(7),
                last_uid: 20,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&rustyfox_core::model::Folder {
                id: "fld_ar".into(),
                account_id: acct.id.clone(),
                imap_name: "Archive".into(),
                display_name: "Archive".into(),
                role: FolderRole::Archive,
                uid_validity: Some(8),
                last_uid: 1,
                unread_count: 0,
            })
            .unwrap();
        for (mid, uid) in [("m_still_there", 10u32), ("m_already_gone", 20u32)] {
            store
                .insert_message(&rustyfox_core::model::MessageDetail {
                    header: rustyfox_core::model::MessageHeader {
                        id: mid.into(),
                        account_id: acct.id.clone(),
                        folder_id: "fld_ar".into(),
                        imap_uid: None,
                        rfc_message_id: Some(format!("<{mid}@example.com>")),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("t_{mid}"),
                        subject: mid.into(),
                        from_name: None,
                        from_addr: "a@example.com".into(),
                        to_addrs: "p@example.com".into(),
                        cc_addrs: String::new(),
                        date_ts: 1_700_000_000,
                        snippet: "hi".into(),
                        is_read: true,
                        is_starred: false,
                        has_attachment: false,
                        size_bytes: 50,
                        eml_rel_path: String::new(),
                        content_sha256: mid.into(),
                        sync_state: rustyfox_core::model::MessageSyncState::Full,
                        sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                    },
                    text_body: "hi".into(),
                    html_body: None,
                    attachments: vec![],
                })
                .unwrap();
            store
                .enqueue_imap_op_for_message(&acct.id, "move", "INBOX", Some("Archive"), uid, "{}", "", Some(mid))
                .unwrap();
        }

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "p@example.com", "pw", false).await.unwrap();
        let mut never = crate::sync::SyncCancelReceiver::never();
        let rep = flush_pending_imap_ops_on_session_cancellable(&store, &mut s, &caps, &acct.id, &mut never)
            .await
            .unwrap();
        let _ = s.logout().await;

        // First attempt immediately rolled back ONLY m_still_there (UID 10); m_already_gone (UID 20)
        // was dropped without rolling back into INBOX so it won't resurrect as a duplicate.
        assert_eq!(rep.rolled_back_moves.len(), 1);
        assert_eq!(rep.rolled_back_moves[0].message_id, "m_still_there");
        assert!(rep.rolled_back_moves[0].reason.contains("OVERQUOTA"));

        let d_still = store.get_message_detail("m_still_there").unwrap().unwrap();
        assert_eq!(d_still.header.folder_id, "fld_in");
        assert_eq!(d_still.header.imap_uid, Some(10));

        let d_gone = store.get_message_detail("m_already_gone").unwrap().unwrap();
        assert_eq!(d_gone.header.folder_id, "fld_ar", "must not roll back when source UID is gone");
        assert!(store.list_pending_imap_ops(&acct.id).unwrap().is_empty());
        srv.abort();
    }
}
