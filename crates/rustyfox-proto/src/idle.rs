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

pub const IDLE_RENEW_INTERVAL: Duration = Duration::from_secs(25 * 60);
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

async fn sleep_interruptible(dur: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(dur) => false,
        res = shutdown_rx.changed() => res.is_err() || *shutdown_rx.borrow(),
    }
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
    let acct_for_conn = account.clone();
    run_idle_loop_with_connector(
        account,
        password,
        shutdown_rx,
        on_change,
        IdleLoopConfig::default(),
        move || {
            let acct = acct_for_conn.clone();
            async move { connect_imap_tls(&acct).await }
        },
    )
    .await;
}

async fn run_idle_loop_with_connector<S, C, Fut, F>(
    account: Account,
    password: String,
    mut shutdown_rx: watch::Receiver<bool>,
    on_change: F,
    cfg: IdleLoopConfig,
    mut connector: C,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug + 'static,
    C: FnMut() -> Fut + Send,
    Fut: Future<Output = Result<Client<S>, ImapError>> + Send,
    F: Fn(String) + Send + Sync + 'static,
{
    let mut backoff = cfg.initial_backoff;
    let mut has_connected_once = false;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let conn_res = async {
            let client = connector().await?;
            login_and_prepare_session(client, &account.username, &password, account.send_imap_id)
                .await
        }
        .await;

        let (mut session, caps) = match conn_res {
            Ok(pair) => pair,
            Err(_) => {
                if sleep_interruptible(backoff, &mut shutdown_rx).await {
                    break;
                }
                backoff = (backoff * 2).min(cfg.max_backoff);
                continue;
            }
        };

        let supports_idle = has_cap(&caps, "IDLE");

        if !supports_idle {
            let _ = tokio::time::timeout(IMAP_IO_TIMEOUT, session.logout()).await;
            // Stay in polling mode without re-logging in on every interval solely to re-check CAPABILITY.
            loop {
                if sleep_interruptible(cfg.poll_fallback_interval, &mut shutdown_rx).await {
                    return;
                }
                on_change(account.id.clone());
            }
        }

        if tokio::time::timeout(IMAP_IO_TIMEOUT, session.select("INBOX"))
            .await
            .map(|r| r.is_err())
            .unwrap_or(true)
        {
            let _ = tokio::time::timeout(IMAP_IO_TIMEOUT, session.logout()).await;
            if sleep_interruptible(backoff, &mut shutdown_rx).await {
                break;
            }
            backoff = (backoff * 2).min(cfg.max_backoff);
            continue;
        }

        // After reconnecting from a dropped session, trigger catch-up sync so messages
        // that arrived during the offline gap are fetched even if no new IDLE push occurs.
        if has_connected_once {
            on_change(account.id.clone());
        }
        has_connected_once = true;

        loop {
            if *shutdown_rx.borrow() {
                let _ = tokio::time::timeout(IMAP_IO_TIMEOUT, session.logout()).await;
                return;
            }

            let mut idle = session.idle();
            if tokio::time::timeout(IMAP_IO_TIMEOUT, idle.init())
                .await
                .map(|r| r.is_err())
                .unwrap_or(true)
            {
                break;
            }

            let (wait_fut, interrupt_handle) = idle.wait_with_timeout(cfg.idle_renew_interval);
            tokio::select! {
                res = wait_fut => {
                    match res {
                        Ok(IdleResponse::NewData(_)) => {
                            let done_res = tokio::select! {
                                r = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.done()) => r,
                                _ = shutdown_rx.changed() => return,
                            };
                            match done_res {
                                Ok(Ok(next_sess)) => {
                                    session = next_sess;
                                    backoff = cfg.initial_backoff;
                                    on_change(account.id.clone());
                                }
                                _ => break,
                            }
                        }
                        Ok(IdleResponse::Timeout) => {
                            let done_res = tokio::select! {
                                r = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.done()) => r,
                                _ = shutdown_rx.changed() => return,
                            };
                            match done_res {
                                Ok(Ok(next_sess)) => {
                                    session = next_sess;
                                    backoff = cfg.initial_backoff;
                                }
                                _ => break,
                            }
                        }
                        Ok(IdleResponse::ManualInterrupt) => {
                            // async-imap returns ManualInterrupt on clean stream EOF too;
                            // only exit the daemon if shutdown was signaled, otherwise reconnect.
                            drop(interrupt_handle);
                            if *shutdown_rx.borrow() {
                                let _ = tokio::time::timeout(IMAP_IO_TIMEOUT, idle.done()).await;
                                return;
                            }
                            break;
                        }
                        Err(_) => break,
                    }
                }
                _ = shutdown_rx.changed() => {
                    drop(interrupt_handle);
                    return;
                }
            }
        }

        if sleep_interruptible(backoff, &mut shutdown_rx).await {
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
                if !changes.lock().unwrap().is_empty() && idle_round.load(Ordering::SeqCst) >= 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("received EXISTS push and entered second IDLE round");

        assert_eq!(changes.lock().unwrap().as_slice(), &["acc_idle"]);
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
                if !changes.lock().unwrap().is_empty() && attempts.load(Ordering::SeqCst) >= 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .expect("reconnect triggers catch-up on_change even without EXISTS push");

        assert_eq!(changes.lock().unwrap().as_slice(), &["acc_idle"]);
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
}
