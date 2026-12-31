use std::{future::Future, time::Duration};

use async_imap::{Client, extensions::idle::IdleResponse};
use rustyfox_core::model::Account;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::watch,
};

use crate::imap::{
    IMAP_IO_TIMEOUT, ImapError, connect_imap_tls, has_cap, login_and_prepare_session,
};

// Renew IDLE every 14 minutes so NAT/firewall idle timeouts (commonly 15-25 min) do not
// silently half-open the TCP socket and stall push notifications.
pub const IDLE_RENEW_INTERVAL: Duration = Duration::from_secs(14 * 60);
const POLL_FALLBACK_INTERVAL: Duration = Duration::from_secs(120);
const INITIAL_BACKOFF: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy)]
struct IdleLoopConfig {
    initial_backoff: Duration,
    max_backoff: Duration,
    idle_renew_interval: Duration,
    poll_fallback_interval: Duration,
}

impl Default for IdleLoopConfig {
    fn default() -> Self {
        Self {
            initial_backoff: INITIAL_BACKOFF,
            max_backoff: MAX_BACKOFF,
            idle_renew_interval: IDLE_RENEW_INTERVAL,
            poll_fallback_interval: POLL_FALLBACK_INTERVAL,
        }
    }
}

async fn wait_shutdown(shutdown_rx: &mut watch::Receiver<bool>) {
    if *shutdown_rx.borrow_and_update() {
        return;
    }
    loop {
        match shutdown_rx.changed().await {
            Ok(()) => {
                if *shutdown_rx.borrow_and_update() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

async fn sleep_interruptible(dur: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        biased;
        _ = wait_shutdown(shutdown_rx) => true,
        _ = tokio::time::sleep(dur) => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdleConnectionState {
    Connected,
    Polling,
    AuthError(String),
    Error(String),
    Offline,
}

fn contains_status_code(msg: &str, code: &str) -> bool {
    let bytes = msg.as_bytes();
    let code_bytes = code.as_bytes();
    let mut start = 0;
    while let Some(rel) = msg[start..].find(code) {
        let idx = start + rel;
        let end = idx + code_bytes.len();
        let left_ok = idx == 0
            || matches!(
                bytes[idx - 1],
                b' ' | b'\t' | b'\r' | b'\n' | b'[' | b'(' | b':' | b'-'
            );
        let right_ok = end == bytes.len()
            || matches!(
                bytes[end],
                b' ' | b'\t' | b'\r' | b'\n' | b']' | b')' | b'.' | b'-' | b',' | b';' | b':'
            );
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

pub fn is_auth_error_msg(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    contains_status_code(&lower, "535")
        || contains_status_code(&lower, "534")
        || contains_status_code(&lower, "530")
        || lower.contains("authenticationfailed")
        || lower.contains("authentication failed")
        || lower.contains("invalid credentials")
        || lower.contains("login failed")
        || lower.contains("login denied")
        || lower.contains("login incorrect")
        || lower.contains("not authorized")
        || lower.contains("unauthorized")
        || lower.contains("wrong password")
        || lower.contains("bad password")
        || lower.contains("password")
        || lower.contains("credential")
        || lower.contains("authorization code")
        || lower.contains("auth failed")
        || lower.contains("sasl")
        || msg.contains("授权码")
}

/// Long-running background per-account IMAP IDLE daemon with exponential backoff
/// reconnect and 25-minute RFC 2177 heartbeat renewal.
pub async fn run_account_idle_loop<F>(
    account: Account,
    password: String,
    shutdown_rx: watch::Receiver<bool>,
    on_change: F,
) where
    F: Fn(String) + Send + Sync + 'static,
{
    run_account_idle_loop_with_status(account, password, shutdown_rx, on_change, |_, _| {}).await;
}

/// Same as [`run_account_idle_loop`] with connection-state transitions reported via `on_status`.
pub async fn run_account_idle_loop_with_status<F, St>(
    account: Account,
    password: String,
    shutdown_rx: watch::Receiver<bool>,
    on_change: F,
    on_status: St,
) where
    F: Fn(String) + Send + Sync + 'static,
    St: Fn(String, IdleConnectionState) + Send + Sync + 'static,
{
    Box::pin(async move {
        let acct_for_conn = account.clone();
        run_idle_loop_with_connector_and_status(
            account,
            password,
            shutdown_rx,
            on_change,
            on_status,
            IdleLoopConfig::default(),
            move || {
                let acct = acct_for_conn.clone();
                async move { connect_imap_tls(&acct).await }
            },
        )
        .await;
    })
    .await;
}

#[cfg(test)]
async fn run_idle_loop_with_connector<S, C, Fut, F>(
    account: Account,
    password: String,
    shutdown_rx: watch::Receiver<bool>,
    on_change: F,
    cfg: IdleLoopConfig,
    connector: C,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug + 'static,
    C: FnMut() -> Fut + Send,
    Fut: Future<Output = Result<Client<S>, ImapError>> + Send,
    F: Fn(String) + Send + Sync + 'static,
{
    run_idle_loop_with_connector_and_status(
        account,
        password,
        shutdown_rx,
        on_change,
        |_, _| {},
        cfg,
        connector,
    )
    .await;
}

async fn run_idle_loop_with_connector_and_status<S, C, Fut, F, St>(
    account: Account,
    password: String,
    mut shutdown_rx: watch::Receiver<bool>,
    on_change: F,
    on_status: St,
    cfg: IdleLoopConfig,
    mut connector: C,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug + 'static,
    C: FnMut() -> Fut + Send,
    Fut: Future<Output = Result<Client<S>, ImapError>> + Send,
    F: Fn(String) + Send + Sync + 'static,
    St: Fn(String, IdleConnectionState) + Send + Sync + 'static,
{
    let mut backoff = cfg.initial_backoff;

    loop {
        if *shutdown_rx.borrow() {
            on_status(account.id.clone(), IdleConnectionState::Offline);
            break;
        }

        let conn_res = tokio::select! {
            biased;
            _ = wait_shutdown(&mut shutdown_rx) => {
                on_status(account.id.clone(), IdleConnectionState::Offline);
                break;
            }
            res = async {
                let client = connector().await?;
                login_and_prepare_session(client, &account.username, &password, account.send_imap_id)
                    .await
            } => res,
        };

        let (mut session, caps) = match conn_res {
            Ok(pair) => pair,
            Err(err) => {
                let err_msg = err.to_string();
                let next_state = if is_auth_error_msg(&err_msg) {
                    IdleConnectionState::AuthError(err_msg)
                } else {
                    IdleConnectionState::Error(err_msg)
                };
                on_status(account.id.clone(), next_state);
                if sleep_interruptible(backoff, &mut shutdown_rx).await {
                    on_status(account.id.clone(), IdleConnectionState::Offline);
                    break;
                }
                backoff = (backoff * 2).min(cfg.max_backoff);
                continue;
            }
        };

        let supports_idle = has_cap(&caps, "IDLE");

        if !supports_idle {
            tokio::select! {
                biased;
                _ = wait_shutdown(&mut shutdown_rx) => {
                    on_status(account.id.clone(), IdleConnectionState::Offline);
                    return;
                }
                _ = tokio::time::timeout(IMAP_IO_TIMEOUT, session.logout()) => {}
            }
            on_status(account.id.clone(), IdleConnectionState::Polling);
            // Trigger immediate startup catch-up before waiting for the first poll interval.
            on_change(account.id.clone());
            // Stay in polling mode without re-logging in on every interval solely to re-check CAPABILITY.
            loop {
                if sleep_interruptible(cfg.poll_fallback_interval, &mut shutdown_rx).await {
                    on_status(account.id.clone(), IdleConnectionState::Offline);
                    return;
                }
                on_change(account.id.clone());
            }
        }

        let select_res = tokio::select! {
            biased;
            _ = wait_shutdown(&mut shutdown_rx) => {
                on_status(account.id.clone(), IdleConnectionState::Offline);
                return;
            }
            res = tokio::time::timeout(IMAP_IO_TIMEOUT, session.select("INBOX")) => {
                res.map_err(|_| "SELECT INBOX timed out".to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()))
            }
        };
        if let Err(err) = select_res {
            on_status(account.id.clone(), IdleConnectionState::Error(err));
            tokio::select! {
                biased;
                _ = wait_shutdown(&mut shutdown_rx) => {
                    on_status(account.id.clone(), IdleConnectionState::Offline);
                    return;
                }
                _ = tokio::time::timeout(IMAP_IO_TIMEOUT, session.logout()) => {}
            }
            if sleep_interruptible(backoff, &mut shutdown_rx).await {
                on_status(account.id.clone(), IdleConnectionState::Offline);
                break;
            }
            backoff = (backoff * 2).min(cfg.max_backoff);
            continue;
        }

        if *shutdown_rx.borrow() {
            on_status(account.id.clone(), IdleConnectionState::Offline);
            return;
        }

        on_status(account.id.clone(), IdleConnectionState::Connected);

        // Trigger catch-up sync on every successful connection (initial startup and reconnect)
        // so messages that arrived while offline are fetched without waiting for a new IDLE push.
        on_change(account.id.clone());

        loop {
            if *shutdown_rx.borrow() {
                on_status(account.id.clone(), IdleConnectionState::Offline);
                return;
            }

            let mut idle = session.idle();
            let init_res = tokio::select! {
                biased;
                _ = wait_shutdown(&mut shutdown_rx) => {
                    on_status(account.id.clone(), IdleConnectionState::Offline);
                    return;
                }
                res = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.init()) => {
                    res.map_err(|_| "IDLE init timed out".to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()))
                }
            };
            if let Err(err) = init_res {
                on_status(account.id.clone(), IdleConnectionState::Error(err));
                break;
            }

            let (wait_fut, interrupt_handle) = idle.wait_with_timeout(cfg.idle_renew_interval);
            tokio::select! {
                res = wait_fut => {
                    match res {
                        Ok(IdleResponse::NewData(_)) => {
                            let done_res = tokio::select! {
                                r = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.done()) => r,
                                _ = shutdown_rx.changed() => {
                                    on_status(account.id.clone(), IdleConnectionState::Offline);
                                    return;
                                },
                            };
                            match done_res {
                                Ok(Ok(next_sess)) => {
                                    session = next_sess;
                                    backoff = cfg.initial_backoff;
                                    on_change(account.id.clone());
                                }
                                Ok(Err(err)) => {
                                    on_status(account.id.clone(), IdleConnectionState::Error(err.to_string()));
                                    break;
                                }
                                Err(_) => {
                                    on_status(
                                        account.id.clone(),
                                        IdleConnectionState::Error("IDLE DONE timed out".to_string()),
                                    );
                                    break;
                                }
                            }
                        }
                        Ok(IdleResponse::Timeout) => {
                            let done_res = tokio::select! {
                                r = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.done()) => r,
                                _ = shutdown_rx.changed() => {
                                    on_status(account.id.clone(), IdleConnectionState::Offline);
                                    return;
                                },
                            };
                            match done_res {
                                Ok(Ok(next_sess)) => {
                                    session = next_sess;
                                    backoff = cfg.initial_backoff;
                                }
                                Ok(Err(err)) => {
                                    on_status(account.id.clone(), IdleConnectionState::Error(err.to_string()));
                                    break;
                                }
                                Err(_) => {
                                    on_status(
                                        account.id.clone(),
                                        IdleConnectionState::Error("IDLE DONE timed out".to_string()),
                                    );
                                    break;
                                }
                            }
                        }
                        Ok(IdleResponse::ManualInterrupt) => {
                            // async-imap returns ManualInterrupt on clean stream EOF too;
                            // only exit the daemon if shutdown was signaled, otherwise reconnect.
                            drop(interrupt_handle);
                            if *shutdown_rx.borrow() {
                                let _ = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.done()).await;
                                on_status(account.id.clone(), IdleConnectionState::Offline);
                                return;
                            }
                            on_status(
                                account.id.clone(),
                                IdleConnectionState::Error("IDLE stream interrupted".to_string()),
                            );
                            break;
                        }
                        Err(err) => {
                            on_status(account.id.clone(), IdleConnectionState::Error(err.to_string()));
                            break;
                        }
                    }
                }
                _ = shutdown_rx.changed() => {
                    drop(interrupt_handle);
                    on_status(account.id.clone(), IdleConnectionState::Offline);
                    return;
                }
            }
        }

        if sleep_interruptible(backoff, &mut shutdown_rx).await {
            on_status(account.id.clone(), IdleConnectionState::Offline);
            break;
        }
        backoff = (backoff * 2).min(cfg.max_backoff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::model::{AccountKind, TlsMode};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
    };

    fn test_account() -> Account {
        Account {
            id: "acc_idle".into(),
            kind: AccountKind::Imap,
            email: "alice@qq.com".into(),
            display_name: "Alice".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "alice@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        }
    }

    async fn connect_plain_imap(addr: std::net::SocketAddr) -> Result<Client<TcpStream>, ImapError> {
        let tcp = TcpStream::connect(addr).await?;
        let mut client = Client::new(tcp);
        let _ = client
            .read_response()
            .await
            .map_err(|e| ImapError::Protocol(format!("greeting failed: {e}")))?;
        Ok(client)
    }

    #[tokio::test]
    async fn idle_loop_pushes_on_exists_and_renews_cleanly() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let idle_round = Arc::new(AtomicUsize::new(0));
        let idle_round_srv = Arc::clone(&idle_round);

        let srv = tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr
                .write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE] Ready\r\n")
                .await;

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
                        let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                    }
                    "CAPABILITY" => {
                        let _ = wr
                            .write_all(format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                            .await;
                    }
                    "SELECT" => {
                        let _ = wr
                            .write_all(format!("* 1 EXISTS\r\n{tag} OK [READ-WRITE] SELECT\r\n").as_bytes())
                            .await;
                    }
                    "IDLE" => {
                        let round = idle_round_srv.fetch_add(1, Ordering::SeqCst);
                        let _ = wr.write_all(b"+ idling\r\n").await;
                        if round == 0 {
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            let _ = wr.write_all(b"* 2 EXISTS\r\n").await;
                        }
                        let mut done = String::new();
                        let _ = reader.read_line(&mut done).await;
                        let _ = wr
                            .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
                            .await;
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

        let (tx, rx) = watch::channel(false);
        let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let changes_cb = Arc::clone(&changes);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |aid| {
                changes_cb.lock().unwrap().push(aid);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(50),
                idle_renew_interval: Duration::from_secs(5),
                poll_fallback_interval: Duration::from_secs(5),
            },
            move || connect_plain_imap(addr),
        ));

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if changes.lock().unwrap().len() >= 2 && idle_round.load(Ordering::SeqCst) >= 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("received initial catch-up + EXISTS push and entered second IDLE round");

        assert_eq!(changes.lock().unwrap().as_slice(), &["acc_idle", "acc_idle"]);
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("shutdown timely")
            .expect("task clean");
        srv.abort();
    }

    #[tokio::test]
    async fn idle_loop_reconnects_after_drop_with_backoff_and_resumes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_srv = Arc::clone(&attempts);

        let srv = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let attempt = attempts_srv.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    if attempt == 1 {
                        // Second attempt fails immediately during greeting to exercise backoff branch.
                        drop(socket);
                        return;
                    }
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr
                        .write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE] Ready\r\n")
                        .await;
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
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr
                                    .write_all(format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                                    .await;
                            }
                            "SELECT" => {
                                let _ = wr
                                    .write_all(format!("* 1 EXISTS\r\n{tag} OK SELECT\r\n").as_bytes())
                                    .await;
                            }
                            "IDLE" => {
                                let _ = wr.write_all(b"+ idling\r\n").await;
                                tokio::time::sleep(Duration::from_millis(15)).await;
                                if attempt == 0 {
                                    // Half-open / abrupt TCP drop mid-IDLE on first connection.
                                    break;
                                }
                                let _ = wr.write_all(b"* 3 EXISTS\r\n").await;
                                let mut done = String::new();
                                let _ = reader.read_line(&mut done).await;
                                let _ = wr
                                    .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
                                    .await;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });

        let (tx, rx) = watch::channel(false);
        let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let changes_cb = Arc::clone(&changes);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |aid| {
                changes_cb.lock().unwrap().push(aid);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(15),
                max_backoff: Duration::from_millis(40),
                idle_renew_interval: Duration::from_secs(5),
                poll_fallback_interval: Duration::from_secs(5),
            },
            move || connect_plain_imap(addr),
        ));

        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if !changes.lock().unwrap().is_empty() && attempts.load(Ordering::SeqCst) >= 3 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .expect("reconnected across failure and delivered post-recovery notification");

        assert!(attempts.load(Ordering::SeqCst) >= 3);
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("shutdown timely")
            .expect("task clean");
        srv.abort();
    }

    #[tokio::test]
    async fn idle_loop_falls_back_to_polling_without_idle_capability() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let srv = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Ready\r\n").await;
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
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr
                                    .write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                                    .await;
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

        let (tx, rx) = watch::channel(false);
        let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let changes_cb = Arc::clone(&changes);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |aid| {
                changes_cb.lock().unwrap().push(aid);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(20),
                idle_renew_interval: Duration::from_secs(5),
                poll_fallback_interval: Duration::from_millis(25),
            },
            move || connect_plain_imap(addr),
        ));

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if !changes.lock().unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("poll fallback fired");

        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("shutdown timely")
            .expect("task clean");
        srv.abort();
    }

    #[tokio::test]
    async fn idle_loop_shutdown_interrupts_backoff_immediately() {
        let (tx, rx) = watch::channel(false);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            |_| {},
            IdleLoopConfig {
                initial_backoff: Duration::from_secs(60),
                max_backoff: Duration::from_secs(300),
                idle_renew_interval: Duration::from_secs(60),
                poll_fallback_interval: Duration::from_secs(60),
            },
            || async {
                Err::<Client<TcpStream>, ImapError>(ImapError::Protocol("simulated outage".into()))
            },
        ));

        tokio::time::sleep(Duration::from_millis(25)).await;
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_millis(500), handle)
            .await
            .expect("backoff sleep interrupted promptly")
            .expect("task clean");
    }

    #[tokio::test]
    async fn idle_loop_calls_on_change_on_reconnect_without_new_push() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_srv = Arc::clone(&attempts);

        let srv = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let attempt = attempts_srv.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr
                        .write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE] Ready\r\n")
                        .await;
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
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr
                                    .write_all(format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                                    .await;
                            }
                            "SELECT" => {
                                let _ = wr
                                    .write_all(format!("* 2 EXISTS\r\n{tag} OK SELECT\r\n").as_bytes())
                                    .await;
                            }
                            "IDLE" => {
                                let _ = wr.write_all(b"+ idling\r\n").await;
                                if attempt == 0 {
                                    tokio::time::sleep(Duration::from_millis(15)).await;
                                    // Drop connection cleanly without sending EXISTS on attempt 0
                                    break;
                                }
                                // On attempt 1 (reconnect), stay idle with NO EXISTS push at all
                                let mut done = String::new();
                                let _ = reader.read_line(&mut done).await;
                                let _ = wr
                                    .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
                                    .await;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });

        let (tx, rx) = watch::channel(false);
        let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let changes_cb = Arc::clone(&changes);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |aid| {
                changes_cb.lock().unwrap().push(aid);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(25),
                idle_renew_interval: Duration::from_secs(5),
                poll_fallback_interval: Duration::from_secs(5),
            },
            move || connect_plain_imap(addr),
        ));

        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if changes.lock().unwrap().len() >= 2 && attempts.load(Ordering::SeqCst) >= 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .expect("initial connect and reconnect both trigger catch-up on_change without EXISTS push");

        assert_eq!(changes.lock().unwrap().as_slice(), &["acc_idle", "acc_idle"]);
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("shutdown timely")
            .expect("task clean");
        srv.abort();
    }

    #[tokio::test]
    async fn non_idle_server_logs_in_only_once_across_multiple_poll_ticks() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let logins = Arc::new(AtomicUsize::new(0));
        let logins_srv = Arc::clone(&logins);
        let srv = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { break };
                let logins_srv = Arc::clone(&logins_srv);
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Ready\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else { break };
                        if n == 0 { break; }
                        let mut parts = line.trim().splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        match cmd.as_str() {
                            "LOGIN" => {
                                logins_srv.fetch_add(1, Ordering::SeqCst);
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                            }
                            "LOGOUT" => {
                                let _ = wr.write_all(format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes()).await;
                                break;
                            }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });
        let (tx, rx) = watch::channel(false);
        let ticks = Arc::new(AtomicUsize::new(0));
        let ticks_cb = Arc::clone(&ticks);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |_| { ticks_cb.fetch_add(1, Ordering::SeqCst); },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(40),
                idle_renew_interval: Duration::from_secs(5),
                poll_fallback_interval: Duration::from_millis(15),
            },
            move || connect_plain_imap(addr),
        ));
        tokio::time::timeout(Duration::from_secs(2), async {
            while ticks.load(Ordering::SeqCst) < 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.unwrap();
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle).await.unwrap().unwrap();
        srv.abort();
        assert_eq!(logins.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn idle_loop_reports_auth_error_and_offline_status() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let srv = tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else { return };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE] Ready\r\n").await;
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag = line.split_whitespace().next().unwrap_or("A1");
                let _ = wr
                    .write_all(format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n").as_bytes())
                    .await;
            }
        });
        let (tx, rx) = watch::channel(false);
        let states: Arc<Mutex<Vec<IdleConnectionState>>> = Arc::new(Mutex::new(Vec::new()));
        let states_cb = Arc::clone(&states);
        let handle = tokio::spawn(run_idle_loop_with_connector_and_status(
            test_account(),
            "bad".into(),
            rx,
            |_| {},
            move |_, st| {
                states_cb.lock().unwrap().push(st);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_secs(5),
                max_backoff: Duration::from_secs(5),
                idle_renew_interval: Duration::from_secs(5),
                poll_fallback_interval: Duration::from_secs(5),
            },
            move || connect_plain_imap(addr),
        ));
        tokio::time::timeout(Duration::from_secs(2), async {
            while states.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("auth error status emitted");
        assert!(matches!(states.lock().unwrap()[0], IdleConnectionState::AuthError(_)));
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle).await.unwrap().unwrap();
        assert!(matches!(states.lock().unwrap().last(), Some(IdleConnectionState::Offline)));
        srv.abort();
    }

    #[test]
    fn auth_error_classifier_ignores_tls_authority_and_embedded_digits() {
        assert!(!is_auth_error_msg("certificate signed by unknown authority"));
        assert!(!is_auth_error_msg("connection timed out after 530ms"));
        assert!(!is_auth_error_msg("UID 5350 fetch failed"));
        assert!(!is_auth_error_msg("author lookup failed"));
        assert!(!is_auth_error_msg("line 1534 unexpected EOF"));

        assert!(is_auth_error_msg("535 Login failed"));
        assert!(is_auth_error_msg("SMTP error: 534-5.7.9 Application-specific password required"));
        assert!(is_auth_error_msg("NO [AUTHENTICATIONFAILED] Invalid credentials"));
        assert!(is_auth_error_msg("未找到 IMAP 授权码"));
        assert!(is_auth_error_msg("error: 530 Must issue a STARTTLS command first"));
    }

    #[tokio::test]
    async fn idle_loop_triggers_catchup_on_initial_connect_without_push() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let srv = tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr
                .write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE] Ready\r\n")
                .await;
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
                            .write_all(
                                format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK CAPABILITY\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    }
                    "SELECT" => {
                        let _ = wr
                            .write_all(format!("* 5 EXISTS\r\n{tag} OK [READ-WRITE] SELECT\r\n").as_bytes())
                            .await;
                    }
                    "IDLE" => {
                        let _ = wr.write_all(b"+ idling\r\n").await;
                        // Intentionally send NO EXISTS push; wait for DONE.
                        let mut done = String::new();
                        let _ = reader.read_line(&mut done).await;
                        let _ = wr
                            .write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes())
                            .await;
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

        let (tx, rx) = watch::channel(false);
        let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let changes_cb = Arc::clone(&changes);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |aid| {
                changes_cb.lock().unwrap().push(aid);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(50),
                idle_renew_interval: Duration::from_secs(30),
                poll_fallback_interval: Duration::from_secs(30),
            },
            move || connect_plain_imap(addr),
        ));

        tokio::time::timeout(Duration::from_millis(500), async {
            while changes.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("initial connect must trigger catch-up sync even without EXISTS push");

        assert_eq!(changes.lock().unwrap().as_slice(), &["acc_idle"]);
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("shutdown timely")
            .expect("task clean");
        srv.abort();
    }

    #[tokio::test]
    async fn non_idle_server_triggers_immediate_catchup_before_first_poll_tick() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let srv = tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Ready\r\n").await;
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

        let (tx, rx) = watch::channel(false);
        let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let changes_cb = Arc::clone(&changes);
        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            move |aid| {
                changes_cb.lock().unwrap().push(aid);
            },
            IdleLoopConfig {
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(40),
                idle_renew_interval: Duration::from_secs(60),
                poll_fallback_interval: Duration::from_secs(60),
            },
            move || connect_plain_imap(addr),
        ));

        tokio::time::timeout(Duration::from_millis(500), async {
            while changes.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("non-IDLE polling mode must trigger immediate catch-up on startup");

        assert_eq!(changes.lock().unwrap().as_slice(), &["acc_idle"]);
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("shutdown timely")
            .expect("task clean");
        srv.abort();
    }

    #[tokio::test]
    async fn idle_loop_shutdown_interrupts_stalled_connect_immediately() {
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
        let entered_tx = Arc::new(Mutex::new(Some(entered_tx)));
        let entered_cb = Arc::clone(&entered_tx);
        let (tx, rx) = watch::channel(false);

        let handle = tokio::spawn(run_idle_loop_with_connector(
            test_account(),
            "pw".into(),
            rx,
            |_| {},
            IdleLoopConfig {
                initial_backoff: Duration::from_secs(60),
                max_backoff: Duration::from_secs(300),
                idle_renew_interval: Duration::from_secs(60),
                poll_fallback_interval: Duration::from_secs(60),
            },
            move || {
                let entered = Arc::clone(&entered_cb);
                async move {
                    if let Some(t) = entered.lock().unwrap().take() {
                        let _ = t.send(());
                    }
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    Err::<Client<TcpStream>, ImapError>(ImapError::Protocol("stalled".into()))
                }
            },
        ));

        entered_rx.await.unwrap();
        let started = std::time::Instant::now();
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_millis(500), handle)
            .await
            .expect("stalled connect must be interrupted promptly on shutdown")
            .expect("task clean");
        assert!(started.elapsed() < Duration::from_millis(400));
    }
}
