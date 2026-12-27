use std::{
    path::PathBuf,
    sync::{LazyLock, atomic::{AtomicU64, Ordering}},
};

use divan::{Bencher, black_box, counter::BytesCount};
use rustyfox_core::model::{
    Account, AttachmentMeta, Folder, FolderRole, MessageDetail, MessageHeader, MessageSortBy,
};
use rustyfox_storage::{EmlStore, ImportOptions, StoragePool, StorageStore, import_mbox_path};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct BenchFixture {
    dir: PathBuf,
    pool: StoragePool,
    mbox_file: PathBuf,
    mbox_bytes: usize,
}

impl BenchFixture {
    fn build() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_storage_bench_{}_{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create bench dir");

        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).expect("open bench db");
        let eml_store = EmlStore::new(&dir).expect("create eml store");

        let acct = Account::new_local_archive("acct_bench", "Bench Archive");
        store.upsert_account(&acct).expect("upsert account");

        let inbox = Folder {
            id: "fld_inbox".to_string(),
            account_id: "acct_bench".to_string(),
            imap_name: "INBOX".to_string(),
            display_name: "收件箱".to_string(),
            role: FolderRole::Inbox,
            uid_validity: Some(1),
            last_uid: 0,
            unread_count: 0,
        };
        store.upsert_folder(&inbox).expect("upsert folder");

        store.begin_tx().expect("begin tx");
        for i in 0..2000usize {
            let msg_id = format!("msg_{i:04}");
            let thread_id = format!("thr_{:04}", i / 3);
            let has_att = i % 10 == 0;
            let subject = match i % 5 {
                0 => format!("2026年第{}季度财务报表与税务核对", i),
                1 => format!("增值税专用发票 #{i} 已开具请查收"),
                2 => format!("税控盘对账回执及月度结算通知 #{i}"),
                3 => format!("Weekly engineering sync & release notes #{i}"),
                _ => format!("Vendor contract amendment review #{i}"),
            };
            let text_body = format!(
                "正文内容第{i}封：包含财务报表、发票编号 INV-{i:05}、税率 6% 与项目交付计划。\nPlease confirm receipt."
            );
            let attachments = if has_att {
                vec![AttachmentMeta {
                    id: format!("{msg_id}_att_0"),
                    message_id: msg_id.clone(),
                    filename: format!("invoice_{i:04}.pdf"),
                    content_type: "application/pdf".to_string(),
                    size_bytes: 16_384,
                    content_id: None,
                    part_index: 0,
                    imap_section: None,
                    is_cached: true,
                    is_inline: false,
                }]
            } else {
                Vec::new()
            };
            let detail = MessageDetail {
                header: MessageHeader {
                    id: msg_id.clone(),
                    account_id: "acct_bench".to_string(),
                    folder_id: "fld_inbox".to_string(),
                    imap_uid: None,
                    rfc_message_id: Some(format!("<{msg_id}@bench.local>")),
                    in_reply_to: None,
                    references: Vec::new(),
                    thread_id,
                    subject,
                    from_name: Some("财务团队".to_string()),
                    from_addr: "finance@bench.local".to_string(),
                    to_addrs: "user@bench.local".to_string(),
                    cc_addrs: String::new(),
                    date_ts: 1_760_000_000 + (i as i64) * 60,
                    snippet: "财务报表与发票对账".to_string(),
                    is_read: i % 3 != 0,
                    is_starred: i % 17 == 0,
                    has_attachment: has_att,
                    size_bytes: 2048,
                    eml_rel_path: format!("acct_bench/INBOX/2026-12/{msg_id}.eml"),
                    content_sha256: format!("sha_{i:04}"),
                    sync_state: rustyfox_core::model::MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body,
                html_body: None,
                attachments,
            };
            store.insert_message(&detail).expect("insert bench message");
        }
        store.commit_tx().expect("commit tx");
        store.refresh_folder_unread_counts().expect("refresh counts");
        drop(store);
        drop(eml_store);

        let mbox_file = dir.join("sample_500.mbox");
        let mut mbox_buf = Vec::with_capacity(256 * 1024);
        for i in 0..500usize {
            use std::io::Write;
            writeln!(
                &mut mbox_buf,
                "From sender{i}@example.com Sun Dec 20 10:00:00 2026\r\n\
                 From: Sender {i} <sender{i}@example.com>\r\n\
                 To: Archive <archive@example.com>\r\n\
                 Subject: Mbox streaming bench message #{i} 发票与对账\r\n\
                 Date: Sun, 20 Dec 2026 10:00:00 +0000\r\n\
                 Message-ID: <mbox-bench-{i}@example.com>\r\n\
                 MIME-Version: 1.0\r\n\
                 Content-Type: text/plain; charset=utf-8\r\n\r\n\
                 Streaming mbox import benchmark payload line for item #{i}.\r\n"
            )
            .expect("write mbox buf");
        }
        std::fs::write(&mbox_file, &mbox_buf).expect("write mbox fixture");

        let pool = StoragePool::for_data_dir(&dir);
        // Warm one connection in pool for read benchmarks
        let _warm = pool.get().expect("warm pool");

        Self {
            dir,
            pool,
            mbox_file,
            mbox_bytes: mbox_buf.len(),
        }
    }
}

impl Drop for BenchFixture {
    fn drop(&mut self) {
        self.pool.clear_idle();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

static FIXTURE: LazyLock<BenchFixture> = LazyLock::new(BenchFixture::build);

#[divan::bench]
fn search_cjk_3plus_fts5_trigram() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (_, total) = store
        .search_messages_page(black_box("财务报表"), Some("acct_bench"), None, 50, 0)
        .expect("fts5 search");
    total
}

#[divan::bench]
fn search_cjk_2char_like_fallback() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (_, total) = store
        .search_messages_page(black_box("发票"), Some("acct_bench"), None, 50, 0)
        .expect("2char like search");
    total
}

#[divan::bench]
fn search_cjk_1char_like_fallback() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (_, total) = store
        .search_messages_page(black_box("税"), Some("acct_bench"), None, 50, 0)
        .expect("1char like search");
    total
}

#[divan::bench]
fn search_threads_page_conversation_mode() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (threads, _) = store
        .search_threads_page(
            black_box(""),
            Some("acct_bench"),
            Some("fld_inbox"),
            MessageSortBy::DateDesc,
            50,
            0,
        )
        .expect("threads page");
    threads.len()
}

#[divan::bench]
fn list_attachments_center_filtered() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let page = store
        .list_attachments_center(
            black_box("invoice"),
            Some("pdf"),
            Some("acct_bench"),
            Some("date_desc"),
            50,
            0,
        )
        .expect("attachments center");
    page.items.len()
}

struct MboxSampleEnv {
    dir: PathBuf,
    store: Option<StorageStore>,
    eml_store: Option<EmlStore>,
}

impl Drop for MboxSampleEnv {
    fn drop(&mut self) {
        self.store.take();
        self.eml_store.take();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[divan::bench(sample_count = 5, sample_size = 1)]
fn import_mbox_streaming_500_msgs(bencher: Bencher) {
    let mbox_path = FIXTURE.mbox_file.clone();
    let mbox_bytes = FIXTURE.mbox_bytes;
    bencher
        .counter(BytesCount::new(mbox_bytes))
        .with_inputs(|| {
            let dir = std::env::temp_dir().join(format!(
                "rustyfox_mbox_bench_{}_{}",
                std::process::id(),
                TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let store = StorageStore::open_file(&dir.join("rustyfox.db")).expect("open mbox db");
            let eml_store = EmlStore::new(&dir).expect("eml store");
            MboxSampleEnv {
                dir,
                store: Some(store),
                eml_store: Some(eml_store),
            }
        })
        .bench_values(|env| {
            let store = env.store.as_ref().expect("store");
            let eml_store = env.eml_store.as_ref().expect("eml store");
            import_mbox_path(store, eml_store, &mbox_path, &ImportOptions::default())
                .expect("import mbox")
        });
}

#[divan::bench(threads = [1, 2, 4])]
fn storage_pool_concurrent_reads() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page(black_box("财务报表"), Some("acct_bench"), None, 20, 0)
        .expect("concurrent pool read");
    rows.len()
}

fn main() {
    let _ = &*FIXTURE;
    divan::main();
}
