use std::{
    path::{Path, PathBuf},
    sync::{
        LazyLock,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Instant,
};

use divan::black_box;
use rustyfox_core::model::{
    Account, AttachmentMeta, Folder, FolderRole, MessageDetail, MessageHeader, MessageSortBy,
};
use rustyfox_storage::{StoragePool, StorageStore};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
static WRITE_CURSOR: AtomicUsize = AtomicUsize::new(0);

const TOTAL_MSGS: usize = 50_000;
const INBOX_COUNT: usize = 40_000;
const ARCHIVE_COUNT: usize = 6_000;
const SENT_COUNT: usize = 3_500;
// Remaining 500 go to Trash.

struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }
}

struct Scale50kFixture {
    dir: PathBuf,
    cleanup_on_drop: bool,
    pool: StoragePool,
    inbox_100_ids: Vec<String>,
    inbox_500_ids: Vec<String>,
    legacy_thread_id: String,
}

impl Scale50kFixture {
    fn build() -> Self {
        let (dir, cleanup_on_drop) = match std::env::var("RUSTYFOX_BENCH_50K_DIR") {
            Ok(p) if !p.trim().is_empty() => (PathBuf::from(p), false),
            _ => {
                let temp = std::env::temp_dir().join(format!(
                    "rustyfox_scale_50k_{}_{}",
                    std::process::id(),
                    TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
                ));
                let _ = std::fs::remove_dir_all(&temp);
                (temp, true)
            }
        };
        std::fs::create_dir_all(&dir).expect("create 50k bench dir");
        let db_path = dir.join("rustyfox.db");

        let mut already_populated = false;
        if !cleanup_on_drop
            && db_path.is_file()
            && let Ok(conn) = rusqlite::Connection::open(&db_path)
        {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
                .unwrap_or(0);
            if count as usize >= TOTAL_MSGS {
                already_populated = true;
            }
        }

        let mut inbox_100_ids = Vec::with_capacity(100);
        let mut inbox_500_ids = Vec::with_capacity(500);
        for i in 0..500usize {
            let id = format!("m50k_{i:05}");
            if i < 100 {
                inbox_100_ids.push(id.clone());
            }
            inbox_500_ids.push(id);
        }

        if !already_populated {
            let start = Instant::now();
            let store = StorageStore::open_file(&db_path).expect("open 50k db");
            let acct = Account::new_local_archive("acct_50k", "50k Bench Account");
            store.upsert_account(&acct).expect("upsert account");

            let folders = [
                ("fld_inbox", "INBOX", "收件箱", FolderRole::Inbox),
                ("fld_archive", "Archive", "归档", FolderRole::Archive),
                ("fld_sent", "Sent", "已发送", FolderRole::Sent),
                ("fld_trash", "Trash", "已删除", FolderRole::Trash),
            ];
            for (id, imap_name, display_name, role) in folders {
                store
                    .upsert_folder(&Folder {
                        id: id.to_string(),
                        account_id: "acct_50k".to_string(),
                        imap_name: imap_name.to_string(),
                        display_name: display_name.to_string(),
                        role,
                        uid_validity: Some(1),
                        last_uid: 0,
                        unread_count: 0,
                    })
                    .expect("upsert folder");
            }

            let labels = [
                ("财务", "#2563eb"),
                ("审批", "#16a34a"),
                ("客户", "#d97706"),
                ("合同", "#7c3aed"),
                ("通知", "#64748b"),
            ];
            for (name, color) in labels {
                store.upsert_label(None, name, color).expect("upsert label");
            }

            // Pre-build tiered CJK + English body/html templates once so 50k fixture setup stays fast.
            let chunk_cjk = "本邮件包含季度财务报表、增值税专用发票核对、供应商结算清单、项目交付节点以及审批意见确认。";
            let chunk_en = "Quarterly financial reconciliation, contract delivery milestone, and build verification report. ";
            let make_text = |target_bytes: usize| -> String {
                let mut s = String::with_capacity(target_bytes + 128);
                while s.len() < target_bytes {
                    s.push_str(chunk_cjk);
                    s.push_str(chunk_en);
                }
                s
            };
            let small_body = make_text(1400);
            let med_body = make_text(11_000);
            let large_body = make_text(44_000);

            let small_html = format!("<div class=\"mail\"><p>{small_body}</p></div>");
            let med_html = format!("<div class=\"mail\"><p>{med_body}</p><blockquote>Quoted history</blockquote></div>");
            let large_html = format!("<div class=\"mail\"><p>{large_body}</p><table><tr><td>OK</td></tr></table></div>");

            let senders: Vec<(String, String)> = (0..520)
                .map(|i| {
                    let dom = match i % 5 {
                        0 => "partner.cn",
                        1 => "qq.com",
                        2 => "163.com",
                        3 => "corp.example.com",
                        _ => "vendor.org",
                    };
                    (
                        format!("联系人{i:03}"),
                        format!("sender_{i:03}@{dom}"),
                    )
                })
                .collect();

            let base_ts: i64 = 1_700_000_000;
            let span_secs: i64 = 3 * 365 * 86_400;
            let mut rng = XorShift64(0x504B_504B_1234_5678);

            // Commit in batches of 2,000 so WAL/index maintenance finishes cleanly inside tens of seconds.
            for batch_start in (0..TOTAL_MSGS).step_by(2000) {
                let batch_end = (batch_start + 2000).min(TOTAL_MSGS);
                store.begin_tx().expect("begin batch tx");
                for i in batch_start..batch_end {
                    let msg_id = format!("m50k_{i:05}");
                    let folder_id = if i < INBOX_COUNT {
                        "fld_inbox"
                    } else if i < INBOX_COUNT + ARCHIVE_COUNT {
                        "fld_archive"
                    } else if i < INBOX_COUNT + ARCHIVE_COUNT + SENT_COUNT {
                        "fld_sent"
                    } else {
                        "fld_trash"
                    };

                    // First 600 INBOX messages form 3 legacy 200-message threads after post-insert merge;
                    // remaining messages form 1..=5-message normal threads via unique References/Subject.
                    let (thread_id, irt, refs, subject) = if i < 600 {
                        let group = i / 200;
                        (
                            format!("thr_legacy_200_{group}"),
                            None,
                            Vec::new(),
                            format!("Automated Daily CI Digest Group {group} 财务日报"),
                        )
                    } else {
                        let group = i / 4;
                        let pos = i % 4;
                        let root_rfc = format!("<m50k_{:05}@bench.local>", group * 4);
                        let subj = match i % 5 {
                            0 => format!("季度财务报表核对与开票 #{group}"),
                            1 => format!("增值税专用发票确认与结算 #{group}"),
                            2 => format!("项目合同审批意见回复 #{group}"),
                            3 => format!("Weekly engineering sync notes #{group}"),
                            _ => format!("Vendor purchase order review #{group}"),
                        };
                        if pos == 0 {
                            (format!("thr_norm_{group}"), None, Vec::new(), subj)
                        } else {
                            (
                                format!("thr_norm_{group}"),
                                Some(root_rfc.clone()),
                                vec![root_rfc],
                                format!("Re: {subj}"),
                            )
                        }
                    };

                    let tier_roll = i % 20;
                    let (text_body, html_body, size_bytes) = if tier_roll == 0 {
                        (large_body.clone(), Some(large_html.clone()), 48 * 1024u64)
                    } else if tier_roll <= 5 {
                        (med_body.clone(), Some(med_html.clone()), 12 * 1024u64)
                    } else {
                        (small_body.clone(), Some(small_html.clone()), 2 * 1024u64)
                    };

                    let has_att = i % 5 == 0;
                    let attachments = if has_att {
                        let count = if i % 10 == 0 { 2 } else { 1 };
                        (0..count)
                            .map(|p| AttachmentMeta {
                                id: format!("{msg_id}_att_{p}"),
                                message_id: msg_id.clone(),
                                filename: if p == 0 {
                                    format!("invoice_{i:05}.pdf")
                                } else {
                                    format!("sheet_{i:05}.xlsx")
                                },
                                content_type: if p == 0 {
                                    "application/pdf".to_string()
                                } else {
                                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                                        .to_string()
                                },
                                size_bytes: (16_384 + (i % 64) * 1024) as u64,
                                content_id: None,
                                part_index: p,
                                imap_section: None,
                                is_cached: true,
                                is_inline: false,
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };

                    let (from_name, from_addr) = if i % 10 == 0 {
                        (
                            Some("财务团队".to_string()),
                            "finance@partner.cn".to_string(),
                        )
                    } else {
                        let (n, a) = &senders[rng.next_usize(senders.len())];
                        (Some(n.clone()), a.clone())
                    };

                    let date_ts = base_ts + ((i as i64) * span_secs / (TOTAL_MSGS as i64));
                    let is_read = i % 10 != 0;
                    let is_starred = i % 100 == 0;
                    let detail = MessageDetail {
                        header: MessageHeader {
                            id: msg_id.clone(),
                            account_id: "acct_50k".to_string(),
                            folder_id: folder_id.to_string(),
                            imap_uid: Some((i + 1) as u32),
                            rfc_message_id: Some(format!("<{msg_id}@bench.local>")),
                            in_reply_to: irt,
                            references: refs,
                            thread_id,
                            subject,
                            from_name,
                            from_addr,
                            to_addrs: "user@bench.local".to_string(),
                            cc_addrs: String::new(),
                            date_ts,
                            snippet: "包含财务报表、发票核对与项目交付计划".to_string(),
                            is_read,
                            is_starred,
                            has_attachment: has_att,
                            size_bytes,
                            eml_rel_path: format!("Mail/acct_50k/{folder_id}/2026-12/{msg_id}.eml"),
                            content_sha256: format!("sha_{i:05}"),
                            sync_state: rustyfox_core::model::MessageSyncState::Full,
                            sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                        },
                        text_body,
                        html_body,
                        attachments,
                    };
                    store.insert_message(&detail).expect("insert 50k msg");
                    if i % 7 == 0 {
                        let (lbl_name, _) = labels[(i / 7) % labels.len()];
                        store
                            .add_label_to_message(&msg_id, lbl_name)
                            .expect("attach label");
                    }
                }
                store.commit_tx().expect("commit batch tx");
            }
            store
                .refresh_folder_unread_counts()
                .expect("refresh unread counts");
            drop(store);

            // Reconstruct the 3 legacy 200-message threads explicitly to bypass P0-4 cap for benchmarking
            // collapsed vs eager thread detail loading on legacy oversized threads.
            let aux = rusqlite::Connection::open(&db_path).expect("open aux conn");
            for g in 0..3usize {
                let lo = format!("m50k_{:05}", g * 200);
                let hi = format!("m50k_{:05}", (g + 1) * 200);
                aux.execute(
                    "UPDATE messages SET thread_id = ?1 WHERE id >= ?2 AND id < ?3",
                    rusqlite::params![format!("thr_legacy_200_{g}"), lo, hi],
                )
                .expect("form legacy 200 thread");
            }
            let elapsed = start.elapsed();
            eprintln!("[50k-bench] built 50,000 synthetic messages in {:.2}s", elapsed.as_secs_f64());
        }

        print_db_stats_and_plans(&db_path);

        let pool = StoragePool::for_data_dir(&dir);
        let _warm = pool.get().expect("warm 50k pool");

        Self {
            dir,
            cleanup_on_drop,
            pool,
            inbox_100_ids,
            inbox_500_ids,
            legacy_thread_id: "thr_legacy_200_0".to_string(),
        }
    }
}

impl Drop for Scale50kFixture {
    fn drop(&mut self) {
        self.pool.clear_idle();
        if self.cleanup_on_drop {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn print_db_stats_and_plans(db_path: &Path) {
    let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
    let db_bytes = std::fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    let wal_bytes = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);

    let conn = rusqlite::Connection::open(db_path).expect("open stats conn");
    let msg_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
        .unwrap_or(0);
    let att_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM attachments", [], |r| r.get(0))
        .unwrap_or(0);
    let lbl_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM message_labels", [], |r| r.get(0))
        .unwrap_or(0);

    eprintln!(
        "[50k-bench] files: db={:.2} MiB, wal={:.2} MiB, messages={msg_count}, attachments={att_count}, labels={lbl_count}",
        db_bytes as f64 / (1024.0 * 1024.0),
        wal_bytes as f64 / (1024.0 * 1024.0),
    );

    let plans: [(&str, &str); 9] = [
        (
            "inbox_page_date_desc",
            "EXPLAIN QUERY PLAN SELECT id, subject FROM messages WHERE account_id='acct_50k' AND folder_id='fld_inbox' ORDER BY date_ts DESC, id DESC LIMIT 100 OFFSET 0",
        ),
        (
            "inbox_sort_size_desc",
            "EXPLAIN QUERY PLAN SELECT id, subject FROM messages WHERE account_id='acct_50k' AND folder_id='fld_inbox' ORDER BY size_bytes DESC, date_ts DESC LIMIT 100 OFFSET 0",
        ),
        (
            "special_view_unread",
            "EXPLAIN QUERY PLAN SELECT id, subject FROM messages WHERE is_read = 0 ORDER BY date_ts DESC, id DESC LIMIT 100 OFFSET 0",
        ),
        (
            "special_view_starred",
            "EXPLAIN QUERY PLAN SELECT id, subject FROM messages WHERE is_starred = 1 ORDER BY date_ts DESC, id DESC LIMIT 100 OFFSET 0",
        ),
        (
            "search_threads_page_inbox",
            "EXPLAIN QUERY PLAN SELECT thread_id FROM messages WHERE account_id='acct_50k' AND folder_id='fld_inbox' GROUP BY thread_id ORDER BY MAX(date_ts) DESC, thread_id DESC LIMIT 100 OFFSET 0",
        ),
        (
            "search_cjk_1char_like",
            "EXPLAIN QUERY PLAN SELECT id FROM messages WHERE search_norm LIKE '%税%' ESCAPE '\\' ORDER BY date_ts DESC LIMIT 100 OFFSET 0",
        ),
        (
            "search_cjk_3plus_fts5",
            "EXPLAIN QUERY PLAN SELECT m.id FROM messages m INNER JOIN messages_fts f ON f.rowid = m.rowid WHERE messages_fts MATCH '\"财务报表\"' ORDER BY m.date_ts DESC LIMIT 100 OFFSET 0",
        ),
        (
            "list_attachments_center",
            "EXPLAIN QUERY PLAN SELECT a.id FROM attachments a INNER JOIN messages m ON m.id = a.message_id ORDER BY m.date_ts DESC LIMIT 100 OFFSET 0",
        ),
        (
            "suggest_contacts_prefix",
            "EXPLAIN QUERY PLAN SELECT from_addr, from_name, COUNT(*) FROM (SELECT from_addr, from_name FROM messages ORDER BY date_ts DESC LIMIT 3000) GROUP BY LOWER(from_addr)",
        ),
    ];

    for (label, sql) in plans {
        let mut stmt = conn.prepare(sql).expect("prepare explain");
        let lines: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(3))
            .expect("query explain")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect explain");
        eprintln!("[50k-bench] EQP[{label}]: {}", lines.join(" | "));
    }
}

static FIXTURE: LazyLock<Scale50kFixture> = LazyLock::new(Scale50kFixture::build);

#[divan::bench]
fn inbox_page_offset_0() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::DateDesc,
            100,
            0,
        )
        .expect("inbox page 0");
    black_box(rows.len())
}

#[divan::bench]
fn inbox_page_offset_5000() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::DateDesc,
            100,
            5000,
        )
        .expect("inbox page 5000");
    black_box(rows.len())
}

#[divan::bench]
fn inbox_page_offset_20000() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::DateDesc,
            100,
            20000,
        )
        .expect("inbox page 20000");
    black_box(rows.len())
}

#[divan::bench]
fn inbox_sort_size_desc() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::SizeDesc,
            100,
            0,
        )
        .expect("inbox sort size");
    black_box(rows.len())
}

#[divan::bench]
fn inbox_sort_from_asc() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::FromAsc,
            100,
            0,
        )
        .expect("inbox sort from");
    black_box(rows.len())
}

#[divan::bench]
fn special_view_unread() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted("is:unread", None, None, MessageSortBy::DateDesc, 100, 0)
        .expect("unread view");
    black_box(rows.len())
}

#[divan::bench]
fn special_view_starred() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted("is:starred", None, None, MessageSortBy::DateDesc, 100, 0)
        .expect("starred view");
    black_box(rows.len())
}

#[divan::bench]
fn search_threads_page_inbox_offset_0() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (threads, _) = store
        .search_threads_page(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::DateDesc,
            100,
            0,
        )
        .expect("threads page");
    black_box(threads.len())
}

#[divan::bench]
fn search_cjk_1char_like() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(black_box("税"), None, None, MessageSortBy::DateDesc, 100, 0)
        .expect("1char like");
    black_box(rows.len())
}

#[divan::bench]
fn search_cjk_2char_like() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(black_box("发票"), None, None, MessageSortBy::DateDesc, 100, 0)
        .expect("2char like");
    black_box(rows.len())
}

#[divan::bench]
fn search_cjk_3plus_fts5() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(black_box("财务报表"), None, None, MessageSortBy::DateDesc, 100, 0)
        .expect("fts5 search");
    black_box(rows.len())
}

#[divan::bench]
fn search_negative_exclude() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            black_box("发票 -垃圾"),
            None,
            None,
            MessageSortBy::DateDesc,
            100,
            0,
        )
        .expect("negative exclude");
    black_box(rows.len())
}

#[divan::bench]
fn thread_200_list_headers() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let rows = store
        .list_thread_headers(black_box(&FIXTURE.legacy_thread_id))
        .expect("thread 200 headers");
    black_box(rows.len())
}

#[divan::bench]
fn thread_200_get_messages_full() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let rows = store
        .get_thread_messages(black_box(&FIXTURE.legacy_thread_id))
        .expect("thread 200 full");
    black_box(rows.len())
}

#[divan::bench]
fn list_attachments_center_page_0() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let page = store
        .list_attachments_center("", Some("all"), Some("acct_50k"), Some("date_desc"), 100, 0)
        .expect("attachments center");
    black_box(page.items.len())
}

#[divan::bench]
fn suggest_contacts_prefix() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let hits = store
        .suggest_contacts(black_box("finance"), 10)
        .expect("suggest contacts");
    black_box(hits.len())
}

#[divan::bench]
fn list_labels_with_counts() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let labels = store.list_labels_with_counts().expect("list labels");
    black_box(labels.len())
}

#[divan::bench]
fn get_labels_for_100_messages() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let map = store
        .get_labels_for_messages(black_box(&FIXTURE.inbox_100_ids))
        .expect("labels map");
    black_box(map.len())
}

#[divan::bench]
fn batch_flag_update_500_msgs() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    store.begin_tx().expect("begin tx");
    let mut updated = 0usize;
    for id in &FIXTURE.inbox_500_ids {
        if store
            .set_message_flags_quiet(id, Some(true), Some(false))
            .expect("flag quiet")
        {
            updated += 1;
        }
    }
    store.commit_tx().expect("commit tx");
    store
        .refresh_folder_unread_counts()
        .expect("refresh unread");
    black_box(updated)
}

#[divan::bench(threads = [1, 2, 4])]
fn concurrent_mixed_read_write() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    let (rows, _) = store
        .search_messages_page_sorted(
            "",
            Some("acct_50k"),
            Some("fld_inbox"),
            MessageSortBy::DateDesc,
            100,
            0,
        )
        .expect("mixed read");
    let idx = WRITE_CURSOR.fetch_add(1, Ordering::Relaxed) % FIXTURE.inbox_500_ids.len();
    let _ = store
        .set_message_flags_quiet(&FIXTURE.inbox_500_ids[idx], None, Some(idx.is_multiple_of(2)))
        .expect("mixed write");
    black_box(rows.len())
}

#[divan::bench(sample_count = 3, sample_size = 1)]
fn rethread_50k_account() -> usize {
    let store = FIXTURE.pool.get().expect("pool get");
    black_box(store.rethread_account("acct_50k").expect("rethread 50k"))
}

fn main() {
    let _ = &*FIXTURE;
    divan::main();
}
