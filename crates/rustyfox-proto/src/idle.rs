use std::time::Duration;

use async_imap::extensions::idle::IdleResponse;
use rustyfox_core::model::Account;
use tokio::sync::watch;

use crate::imap::{connect_imap_tls, login_and_prepare_session};

pub const IDLE_RENEW_INTERVAL: Duration = Duration::from_secs(25 * 60);
const POLL_FALLBACK_INTERVAL: Duration = Duration::from_secs(120);

async fn sleep_interruptible(dur: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(dur) => false,
        _ = shutdown_rx.changed() => true,
    }
}

/// Long-running background per-account IMAP IDLE daemon with exponential backoff
/// reconnect and 25-minute RFC 2177 heartbeat renewal.
pub async fn run_account_idle_loop<F>(
    account: Account,
    password: String,
    mut shutdown_rx: watch::Receiver<bool>,
    on_change: F,
) where
    F: Fn(String) + Send + Sync + 'static,
{
    let mut backoff_secs = 2u64;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let conn_res = async {
            let client = connect_imap_tls(&account).await?;
            login_and_prepare_session(client, &account.username, &password, account.send_imap_id)
                .await
        }
        .await;

        let (mut session, caps) = match conn_res {
            Ok(pair) => {
                backoff_secs = 2;
                pair
            }
            Err(_) => {
                if sleep_interruptible(Duration::from_secs(backoff_secs), &mut shutdown_rx).await {
                    break;
                }
                backoff_secs = (backoff_secs * 2).min(300);
                continue;
            }
        };

        let supports_idle = caps
            .iter()
            .any(|c| c.to_ascii_uppercase().contains("IDLE"));

        if !supports_idle {
            let _ = session.logout().await;
            if sleep_interruptible(POLL_FALLBACK_INTERVAL, &mut shutdown_rx).await {
                break;
            }
            on_change(account.id.clone());
            continue;
        }

        if session.select("INBOX").await.is_err() {
            let _ = session.logout().await;
            if sleep_interruptible(Duration::from_secs(backoff_secs), &mut shutdown_rx).await {
                break;
            }
            backoff_secs = (backoff_secs * 2).min(300);
            continue;
        }

        loop {
            if *shutdown_rx.borrow() {
                let _ = session.logout().await;
                return;
            }

            let mut idle = session.idle();
            if idle.init().await.is_err() {
                break;
            }

            let (wait_fut, interrupt_handle) = idle.wait_with_timeout(IDLE_RENEW_INTERVAL);
            tokio::select! {
                res = wait_fut => {
                    match res {
                        Ok(IdleResponse::NewData(_)) => {
                            match idle.done().await {
                                Ok(next_sess) => {
                                    session = next_sess;
                                    backoff_secs = 2;
                                    on_change(account.id.clone());
                                }
                                Err(_) => break,
                            }
                        }
                        Ok(IdleResponse::Timeout) => {
                            match idle.done().await {
                                Ok(next_sess) => {
                                    session = next_sess;
                                    backoff_secs = 2;
                                }
                                Err(_) => break,
                            }
                        }
                        Ok(IdleResponse::ManualInterrupt) => {
                            let _ = idle.done().await;
                            return;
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

        if sleep_interruptible(Duration::from_secs(backoff_secs), &mut shutdown_rx).await {
            break;
        }
        backoff_secs = (backoff_secs * 2).min(300);
    }
}
