use crate::bodystructure::{find_encoding_for_section, section_str_to_mime_path};

use super::*;

/// On-demand download of a single uncached attachment part via `BODY.PEEK[<section>]`.
pub async fn fetch_imap_attachment_section(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
) -> Result<Vec<u8>, ImapError> {
    fetch_imap_attachment_section_cancellable(
        account,
        password,
        folder_imap_name,
        expected_uid_validity,
        uid,
        imap_section,
        SyncCancelReceiver::never(),
    )
    .await
}

pub async fn fetch_imap_attachment_section_cancellable(
    account: &Account,
    password: &str,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
    mut cancel: SyncCancelReceiver,
) -> Result<Vec<u8>, ImapError> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, _caps) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let mut reconnector = TlsAccountReconnector { account, password };
        let res = fetch_imap_attachment_section_with_reconnect_cancellable(
            &mut session,
            folder_imap_name,
            expected_uid_validity,
            uid,
            imap_section,
            Some(&mut reconnector),
            &mut cancel,
        )
        .await;
        if !cancel.is_cancelled() && !matches!(res, Err(ImapError::Cancelled)) {
            logout_with_timeout(&mut session).await;
        }
        res
    })
    .await
}

#[allow(dead_code)]
pub(super) async fn fetch_imap_attachment_section_with_reconnect<T, R>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
    reconnector: Option<&mut R>,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    let mut never = SyncCancelReceiver::never();
    fetch_imap_attachment_section_with_reconnect_cancellable(
        session,
        folder_imap_name,
        expected_uid_validity,
        uid,
        imap_section,
        reconnector,
        &mut never,
    )
    .await
}

pub(super) async fn fetch_imap_attachment_section_with_reconnect_cancellable<T, R>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
    mut reconnector: Option<&mut R>,
    cancel: &mut SyncCancelReceiver,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    match fetch_imap_attachment_section_on_session_cancellable(
        session,
        folder_imap_name,
        expected_uid_validity,
        uid,
        imap_section,
        cancel,
    )
    .await
    {
        Ok(bytes) => Ok(bytes),
        Err(ImapError::Cancelled) => Err(ImapError::Cancelled),
        Err(err) if is_bodystructure_parse_error(&err) && reconnector.is_some() => {
            eprintln!(
                "[imap] attachment BODYSTRUCTURE failed for UID {uid} section {imap_section}, reconnecting with .MIME header fallback: {err}"
            );
            let (new_sess, _caps) = cancel
                .run(reconnector.as_mut().expect("checked is_some").reconnect())
                .await?;
            *session = new_sess;
            fetch_imap_attachment_section_no_bs_on_session_cancellable(
                session,
                folder_imap_name,
                expected_uid_validity,
                uid,
                imap_section,
                cancel,
            )
            .await
        }
        Err(err) => Err(err),
    }
}

pub(super) async fn fetch_imap_attachment_section_no_bs_on_session_cancellable<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
    cancel: &mut SyncCancelReceiver,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let sec_path = section_str_to_path(imap_section)
        .ok_or_else(|| ImapError::Protocol(format!("invalid IMAP section '{imap_section}'")))?;
    let mime_path = section_str_to_mime_path(imap_section)
        .ok_or_else(|| ImapError::Protocol(format!("invalid IMAP section '{imap_section}'")))?;
    let mailbox = cancel
        .run(with_imap_timeout("IMAP SELECT ATT FALLBACK", async {
            session
                .select(folder_imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))
        }))
        .await?;
    if let (Some(expected_uv), Some(actual_uv)) = (expected_uid_validity, mailbox.uid_validity)
        && expected_uv != actual_uv
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{folder_imap_name}' (local={expected_uv}, server={actual_uv}); sync folder before downloading attachment"
        )));
    }

    let uid_str = uid.to_string();
    let query = format!("(UID BODY.PEEK[{imap_section}.MIME] BODY.PEEK[{imap_section}])");
    let fetches: Vec<_> = {
        let stream = cancel
            .run(with_imap_timeout("IMAP UID FETCH ATT FALLBACK", async {
                session
                    .uid_fetch(&uid_str, &query)
                    .await
                    .map_err(|e| map_imap_err("UID attachment fallback fetch failed", e))
            }))
            .await?;
        collect_stream_with_idle_timeout_cancellable(
            "IMAP UID FETCH ATT FALLBACK",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
            cancel,
        )
        .await?
    };
    let item = fetches
        .into_iter()
        .find(|f| f.uid == Some(uid) && f.section(&sec_path).is_some())
        .ok_or_else(|| ImapError::Protocol(format!("attachment section {imap_section} not returned")))?;
    let encoding = item
        .section(&mime_path)
        .and_then(parse_mime_transfer_encoding)
        .unwrap_or_else(|| "8bit".to_string());
    let raw = item.section(&sec_path).expect("checked");
    Ok(decode_transfer_encoding(raw, &encoding))
}

#[allow(dead_code)]
pub(crate) async fn fetch_imap_attachment_section_on_session<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut never = SyncCancelReceiver::never();
    fetch_imap_attachment_section_on_session_cancellable(
        session,
        folder_imap_name,
        expected_uid_validity,
        uid,
        imap_section,
        &mut never,
    )
    .await
}

pub(crate) async fn fetch_imap_attachment_section_on_session_cancellable<T>(
    session: &mut Session<T>,
    folder_imap_name: &str,
    expected_uid_validity: Option<u32>,
    uid: u32,
    imap_section: &str,
    cancel: &mut SyncCancelReceiver,
) -> Result<Vec<u8>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let sec_path = section_str_to_path(imap_section)
        .ok_or_else(|| ImapError::Protocol(format!("invalid IMAP section '{imap_section}'")))?;
    let mailbox = cancel
        .run(with_imap_timeout("IMAP SELECT ATT", async {
            session
                .select(folder_imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("SELECT '{folder_imap_name}' failed"), e))
        }))
        .await?;
    if let (Some(expected_uv), Some(actual_uv)) = (expected_uid_validity, mailbox.uid_validity)
        && expected_uv != actual_uv
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{folder_imap_name}' (local={expected_uv}, server={actual_uv}); sync folder before downloading attachment"
        )));
    }

    let uid_str = uid.to_string();
    let query = format!("(UID BODYSTRUCTURE BODY.PEEK[{imap_section}])");
    let fetches: Vec<_> = {
        let stream = cancel
            .run(with_imap_timeout("IMAP UID FETCH ATT SECTION", async {
                session
                    .uid_fetch(&uid_str, &query)
                    .await
                    .map_err(|e| map_imap_err("UID attachment section fetch failed", e))
            }))
            .await?;
        collect_stream_with_idle_timeout_cancellable(
            "IMAP UID FETCH ATT SECTION",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
            cancel,
        )
        .await?
    };

    let item = fetches
        .into_iter()
        .find(|f| f.uid == Some(uid) && f.section(&sec_path).is_some())
        .ok_or_else(|| ImapError::Protocol(format!("attachment section {imap_section} not returned")))?;
    let encoding = item
        .bodystructure()
        .and_then(|bs| find_encoding_for_section(bs, imap_section))
        .unwrap_or_else(|| "8bit".to_string());
    let raw = item.section(&sec_path).expect("checked");
    Ok(decode_transfer_encoding(raw, &encoding))
}
