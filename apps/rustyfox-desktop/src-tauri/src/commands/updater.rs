use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use reqwest::{
    Client, StatusCode,
    header::{ACCEPT, ACCEPT_RANGES, CONTENT_LENGTH, RANGE},
};
use tauri::Emitter;
use tauri_plugin_updater::UpdaterExt;

use crate::state::{AppState, UpdateCheckResult, UpdateProgressEvent};

const RANGE_MIN_BYTES: u64 = 1024 * 1024;
const RANGE_MAX_BYTES: u64 = 256 * 1024 * 1024;
const RANGE_CONCURRENCY: usize = 6;
const CHUNK_STALL_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK_MAX_ATTEMPTS: usize = 3;
const PROGRESS_EMIT_INTERVAL_MS: u64 = 100;

struct ProgressThrottler {
    started_at: Instant,
    last_emit_ms: AtomicU64,
    emitted_any: AtomicBool,
}

impl ProgressThrottler {
    fn new() -> Self {
        Self {
            started_at: Instant::now(),
            last_emit_ms: AtomicU64::new(0),
            emitted_any: AtomicBool::new(false),
        }
    }

    fn should_emit(&self, downloaded: u64, total: Option<u64>) -> bool {
        if total.is_some_and(|t| t > 0 && downloaded >= t) {
            self.emitted_any.store(true, Ordering::Relaxed);
            return true;
        }
        if !self.emitted_any.swap(true, Ordering::Relaxed) {
            let now_ms = self.started_at.elapsed().as_millis() as u64;
            self.last_emit_ms.store(now_ms, Ordering::Relaxed);
            return true;
        }
        let now_ms = self.started_at.elapsed().as_millis() as u64;
        let prev = self.last_emit_ms.load(Ordering::Relaxed);
        now_ms.saturating_sub(prev) >= PROGRESS_EMIT_INTERVAL_MS
            && self
                .last_emit_ms
                .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
    }
}

fn emit_downloading_progress(
    app: &tauri::AppHandle,
    throttler: &ProgressThrottler,
    downloaded: u64,
    total: Option<u64>,
) {
    if throttler.should_emit(downloaded, total) {
        let _ = app.emit(
            "update-progress",
            UpdateProgressEvent {
                stage: "downloading",
                downloaded,
                total,
            },
        );
    }
}

fn build_range_client() -> Result<Client, String> {
    // rustls 0.23.49 deprecates ring's default_provider in favor of aws-lc-rs (PQ),
    // but ring compiles cleanly on aarch64-pc-windows-msvc without CMake/Perl/NASM.
    #[allow(deprecated)]
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    Client::builder()
        .user_agent(concat!("rustyfox-updater/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .pool_max_idle_per_host(RANGE_CONCURRENCY)
        .build()
        .map_err(|e| format!("Failed to build updater HTTP client: {e}"))
}

fn split_byte_ranges(total: u64, parts: usize) -> Vec<(u64, u64)> {
    let count = (parts as u64).min(total).max(1);
    let base = total / count;
    let rem = total % count;
    let mut ranges = Vec::with_capacity(count as usize);
    let mut start = 0u64;
    for i in 0..count {
        let len = base + u64::from(i < rem);
        let end = start + len - 1;
        ranges.push((start, end));
        start = end + 1;
    }
    ranges
}

async fn download_single_range<F>(
    client: &Client,
    final_url: &str,
    start: u64,
    end: u64,
    total: u64,
    downloaded: &AtomicU64,
    on_progress: &F,
) -> Result<(u64, Vec<u8>), String>
where
    F: Fn(u64, Option<u64>) + Send + Sync,
{
    let expected_len = usize::try_from(end - start + 1)
        .map_err(|_| format!("Range too large for memory: {start}-{end}"))?;
    let range_header = format!("bytes={start}-{end}");
    let mut last_err = String::new();

    for attempt in 1..=CHUNK_MAX_ATTEMPTS {
        let mut attempt_bytes: u64 = 0;
        let res = async {
            let resp = tokio::time::timeout(
                CHUNK_STALL_TIMEOUT,
                client
                    .get(final_url)
                    .header(ACCEPT, "application/octet-stream")
                    .header(RANGE, &range_header)
                    .send(),
            )
            .await
            .map_err(|_| format!("Range {range_header} request timed out"))?
            .map_err(|e| format!("Range {range_header} request error: {e}"))?;

            if resp.status() != StatusCode::PARTIAL_CONTENT {
                return Err(format!(
                    "Range {range_header} returned unexpected status {}",
                    resp.status()
                ));
            }

            let mut buf = Vec::with_capacity(expected_len);
            let mut stream = resp.bytes_stream();
            while let Some(next_chunk) =
                tokio::time::timeout(CHUNK_STALL_TIMEOUT, stream.next())
                    .await
                    .map_err(|_| format!("Range {range_header} stalled while streaming"))?
            {
                let chunk = next_chunk
                    .map_err(|e| format!("Range {range_header} stream error: {e}"))?;
                let len_u64 = chunk.len() as u64;
                if buf.len() + chunk.len() > expected_len {
                    return Err(format!("Range {range_header} exceeded expected length"));
                }
                buf.extend_from_slice(&chunk);
                attempt_bytes += len_u64;
                let acc = downloaded.fetch_add(len_u64, Ordering::Relaxed) + len_u64;
                on_progress(acc, Some(total));
            }

            if buf.len() != expected_len {
                return Err(format!(
                    "Range {range_header} truncated: got {} of {} bytes",
                    buf.len(),
                    expected_len
                ));
            }
            Ok(buf)
        }
        .await;

        match res {
            Ok(buf) => return Ok((start, buf)),
            Err(err) => {
                if attempt_bytes > 0 {
                    downloaded.fetch_sub(attempt_bytes, Ordering::Relaxed);
                }
                last_err = err;
                if attempt < CHUNK_MAX_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(500 * attempt as u64)).await;
                }
            }
        }
    }

    Err(last_err)
}

async fn download_parallel_ranges<F>(
    url: &str,
    allow_http: bool,
    on_progress: F,
) -> Result<Option<Vec<u8>>, String>
where
    F: Fn(u64, Option<u64>) + Send + Sync + 'static,
{
    if !url.starts_with("https://") && (!allow_http || !url.starts_with("http://")) {
        return Ok(None);
    }

    let client = build_range_client()?;
    let head_resp = tokio::time::timeout(
        Duration::from_secs(20),
        client
            .head(url)
            .header(ACCEPT, "application/octet-stream")
            .send(),
    )
    .await
    .map_err(|_| "HEAD request timed out".to_string())?
    .map_err(|e| format!("HEAD request failed: {e}"))?;

    if !head_resp.status().is_success() {
        return Ok(None);
    }

    let final_url = head_resp.url().clone();
    if final_url.scheme() != "https" && (!allow_http || final_url.scheme() != "http") {
        return Ok(None);
    }

    let accepts_bytes = head_resp
        .headers()
        .get(ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));
    if !accepts_bytes {
        return Ok(None);
    }

    let Some(total) = head_resp
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return Ok(None);
    };

    if !(RANGE_MIN_BYTES..=RANGE_MAX_BYTES).contains(&total) {
        return Ok(None);
    }

    on_progress(0, Some(total));

    let ranges = split_byte_ranges(total, RANGE_CONCURRENCY);
    let downloaded = Arc::new(AtomicU64::new(0));
    let on_progress = Arc::new(on_progress);
    let final_url_str = final_url.to_string();

    let results: Vec<Result<(u64, Vec<u8>), String>> = futures_util::stream::iter(ranges)
        .map(|(start, end)| {
            let client = &client;
            let final_url_str = &final_url_str;
            let downloaded = Arc::clone(&downloaded);
            let on_progress = Arc::clone(&on_progress);
            async move {
                download_single_range(
                    client,
                    final_url_str,
                    start,
                    end,
                    total,
                    &downloaded,
                    on_progress.as_ref(),
                )
                .await
            }
        })
        .buffer_unordered(RANGE_CONCURRENCY)
        .collect()
        .await;

    let total_usize = usize::try_from(total).map_err(|_| "Update size overflow".to_string())?;
    let mut out = vec![0u8; total_usize];
    for part in results {
        let (start, buf) = part?;
        let offset = usize::try_from(start).map_err(|_| "Range offset overflow".to_string())?;
        let end = offset + buf.len();
        if end > out.len() {
            return Err("Assembled range exceeds Content-Length".to_string());
        }
        out[offset..end].copy_from_slice(&buf);
    }

    on_progress(total, Some(total));
    Ok(Some(out))
}

#[tauri::command]
pub(crate) async fn check_for_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("{}: {e}", state.tr("更新器初始化失败", "Failed to initialize updater")))?;
    let found = updater
        .check()
        .await
        .map_err(|e| format!("{}: {e}", state.tr("检查更新失败", "Failed to check for updates")))?;

    let result = match found.as_ref() {
        Some(update) => UpdateCheckResult {
            current_version,
            available: true,
            version: Some(update.version.clone()),
            date: update.date.map(|d| d.to_string()),
            notes: update.body.clone(),
        },
        None => UpdateCheckResult {
            current_version,
            available: false,
            version: None,
            date: None,
            notes: None,
        },
    };

    if let Ok(mut guard) = state.pending_update.lock() {
        *guard = found;
    }

    Ok(result)
}

struct UpdateInFlightGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for UpdateInFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn accept_verified_parallel_bytes<E>(
    candidate: Option<Vec<u8>>,
    verify: impl FnOnce(&[u8]) -> Result<(), E>,
) -> Option<Vec<u8>> {
    candidate.filter(|bytes| verify(bytes).is_ok())
}

#[tauri::command]
pub(crate) async fn install_pending_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    if state
        .update_in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(state
            .tr("更新正在进行中，请勿重复操作", "An update installation is already in progress")
            .to_string());
    }
    let _in_flight_guard = UpdateInFlightGuard(&state.update_in_flight);
    let pending = state
        .pending_update
        .lock()
        .ok()
        .and_then(|mut g| g.take());

    let update = match pending {
        Some(u) => u,
        None => {
            let updater = app
                .updater()
                .map_err(|e| format!("{}: {e}", state.tr("更新器初始化失败", "Failed to initialize updater")))?;
            updater
                .check()
                .await
                .map_err(|e| format!("{}: {e}", state.tr("检查更新失败", "Failed to check for updates")))?
                .ok_or_else(|| {
                    state
                        .tr("当前已是最新版本，无待安装更新", "You are already on the latest version")
                        .to_string()
                })?
        }
    };

    let install_err_prefix = state
        .tr("下载或安装更新失败", "Failed to download or install update")
        .to_string();

    let parallel_throttler = Arc::new(ProgressThrottler::new());
    let parallel_app = app.clone();
    let parallel_throttler_cb = Arc::clone(&parallel_throttler);

    let parallel_bytes = accept_verified_parallel_bytes(
        download_parallel_ranges(
            update.download_url.as_str(),
            false,
            move |acc, total| {
                emit_downloading_progress(&parallel_app, &parallel_throttler_cb, acc, total);
            },
        )
        .await
        .ok()
        .flatten(),
        |bytes| update.verify(bytes),
    );

    let bytes = if let Some(bytes) = parallel_bytes {
        let total = bytes.len() as u64;
        let _ = app.emit(
            "update-progress",
            UpdateProgressEvent {
                stage: "installing",
                downloaded: total,
                total: (total > 0).then_some(total),
            },
        );
        bytes
    } else {
        let downloaded = Arc::new(AtomicU64::new(0));
        let total_known = Arc::new(AtomicU64::new(0));
        let single_throttler = Arc::new(ProgressThrottler::new());

        let dl_cb_bytes = Arc::clone(&downloaded);
        let dl_cb_total = Arc::clone(&total_known);
        let dl_throttler = Arc::clone(&single_throttler);
        let dl_app = app.clone();

        let inst_bytes = Arc::clone(&downloaded);
        let inst_total = Arc::clone(&total_known);
        let inst_app = app.clone();

        update
            .download(
                move |chunk_len, content_len| {
                    let acc = dl_cb_bytes.fetch_add(chunk_len as u64, Ordering::Relaxed)
                        + chunk_len as u64;
                    if let Some(t) = content_len {
                        dl_cb_total.store(t, Ordering::Relaxed);
                    }
                    emit_downloading_progress(&dl_app, &dl_throttler, acc, content_len);
                },
                move || {
                    let t = inst_total.load(Ordering::Relaxed);
                    let _ = inst_app.emit(
                        "update-progress",
                        UpdateProgressEvent {
                            stage: "installing",
                            downloaded: inst_bytes.load(Ordering::Relaxed),
                            total: (t > 0).then_some(t),
                        },
                    );
                },
            )
            .await
            .map_err(|e| format!("{install_err_prefix}: {e}"))?
    };

    update
        .install(&bytes)
        .map_err(|e| format!("{install_err_prefix}: {e}"))?;

    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    async fn spawn_test_server(payload: Arc<Vec<u8>>, support_ranges: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let payload = Arc::clone(&payload);
                tokio::spawn(async move {
                    let (read_half, mut write_half) = socket.split();
                    let mut reader = BufReader::new(read_half);
                    loop {
                        let mut request_line = String::new();
                        match reader.read_line(&mut request_line).await {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                        if request_line.trim().is_empty() {
                            continue;
                        }
                        let mut range_hdr: Option<(usize, usize)> = None;
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                                break;
                            }
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                break;
                            }
                            if let Some((k, v)) = trimmed.split_once(':')
                                && k.eq_ignore_ascii_case("range")
                                && let Some(spec) = v.trim().strip_prefix("bytes=")
                                && let Some((s, e)) = spec.split_once('-')
                                && let (Ok(s), Ok(e)) = (s.parse::<usize>(), e.parse::<usize>())
                            {
                                range_hdr = Some((s, e));
                            }
                        }

                        if request_line.starts_with("HEAD ") {
                            let accept_line = if support_ranges {
                                "Accept-Ranges: bytes\r\n"
                            } else {
                                ""
                            };
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{accept_line}Connection: keep-alive\r\n\r\n",
                                payload.len()
                            );
                            if write_half.write_all(resp.as_bytes()).await.is_err() {
                                break;
                            }
                        } else if support_ranges && let Some((s, e)) = range_hdr {
                            let end = e.min(payload.len().saturating_sub(1));
                            let slice = &payload[s..=end];
                            let resp = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: keep-alive\r\n\r\n",
                                slice.len(),
                                s,
                                end,
                                payload.len()
                            );
                            if write_half.write_all(resp.as_bytes()).await.is_err() {
                                break;
                            }
                            if write_half.write_all(slice).await.is_err() {
                                break;
                            }
                        } else {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                                payload.len()
                            );
                            if write_half.write_all(resp.as_bytes()).await.is_err() {
                                break;
                            }
                            if write_half.write_all(&payload).await.is_err() {
                                break;
                            }
                        }
                    }
                });
            }
        });
        format!("http://{addr}/installer.exe")
    }

    #[tokio::test]
    async fn parallel_range_download_reassembles_payload_and_tracks_progress() {
        let size = 1536 * 1024 + 137;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 31 + 7) % 251) as u8).collect();
        let payload_arc = Arc::new(payload.clone());
        let url = spawn_test_server(payload_arc, true).await;

        type ProgressLog = Arc<Mutex<Vec<(u64, Option<u64>)>>>;
        let events: ProgressLog = Arc::new(Mutex::new(Vec::new()));
        let events_cb = Arc::clone(&events);
        let downloaded = download_parallel_ranges(&url, true, move |acc, total| {
            events_cb.lock().expect("lock").push((acc, total));
        })
        .await
        .expect("range download result")
        .expect("should use parallel range path");

        assert_eq!(downloaded.len(), payload.len());
        assert_eq!(downloaded, payload);

        let recorded = events.lock().expect("lock");
        assert!(!recorded.is_empty());
        assert_eq!(recorded.last().copied(), Some((size as u64, Some(size as u64))));
        for pair in recorded.windows(2) {
            assert!(pair[1].0 >= pair[0].0, "progress went backwards: {pair:?}");
        }
    }

    #[tokio::test]
    async fn non_range_server_returns_none_for_clean_fallback() {
        let size = 1280 * 1024;
        let payload = Arc::new(vec![0x5Au8; size]);
        let url = spawn_test_server(payload, false).await;

        let res = download_parallel_ranges(&url, true, |_, _| {})
            .await
            .expect("head succeeds");
        assert!(res.is_none());
    }

    #[test]
    fn tampered_parallel_bytes_fall_back_instead_of_installing() {
        let tampered = Some(vec![1, 2, 3, 4]);
        let rejected = accept_verified_parallel_bytes(tampered, |_| Err("bad signature"));
        assert!(rejected.is_none());

        let valid = Some(vec![5, 6, 7, 8]);
        let accepted = accept_verified_parallel_bytes(valid, |_| Ok::<(), &str>(()));
        assert_eq!(accepted, Some(vec![5, 6, 7, 8]));
    }
}
