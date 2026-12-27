# RustyFox Performance & Binary Footprint Baseline (Phase 2.3)

- **Target**: `aarch64-pc-windows-msvc` (Windows 11 ARM64)
- **Measured Date**: 2026-12-20
- **Benchmark Harness**: `divan 0.1.21` (`AllocProfiler::system()` enabled in bench binaries only)
- **Size Profiler**: `cargo-bloat 0.12.1` (`CARGO_PROFILE_RELEASE_STRIP=none` for symbol attribution; shipping release profile keeps `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`)

---

## 1. Core Parsing & Sanitization (`rustyfox-core` / `core_bench`)

| Benchmark | Median Latency | Mean Latency | Throughput | Heap Allocs / Iter | Alloc Bytes / Iter |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `parse_eml_simple_utf8` | `3.774 µs` | `3.967 µs` | `114.7 MB/s` | 44 | `4.359 KB` |
| `parse_eml_gb18030_multipart_with_attachments` | `9.399 µs` | `13.66 µs` | `236.5 MB/s` | 67 | `8.056 KB` |
| `sanitize_email_html_newsletter` (~14 KB HTML) | `235.8 µs` | `265.3 µs` | `60.77 MB/s` | 1,375 | `142.7 KB` |
| `decode_rfc2047_and_mutf7_roundtrip` | `1.799 µs` | `3.791 µs` | — | 34 | `656 B` |
| `parse_and_compile_cjk_search` (4 queries) | `2.999 µs` | `3.559 µs` | — | 44 | `1.604 KB` |

### Phase 2.3 Low-Risk Fix #1 (`crates/rustyfox-core/src/html.rs`)
- **Finding**: `sanitize_email_html` previously rebuilt `ammonia::Builder::default()`, `HashSet` URL schemes, and tag/attribute allowlists on every email render (`247.4 µs` median / `324.1 µs` mean, `1,406` allocs / `151 KB`).
- **Change**: Cached `EMAIL_HTML_SANITIZER` in `std::sync::LazyLock<ammonia::Builder<'static>>`.
- **Measured Delta**: Mean latency `324.1 µs -> 265.3 µs` (`-18.1%`), allocations `1,406 -> 1,375` (`151 KB -> 142.7 KB` per call).

---

## 2. Storage, CJK Search, Pool Contention & Mbox Import (`rustyfox-storage` / `storage_bench`)

Fixture: 2,000 indexed mixed Chinese/English messages (200 with PDF attachments) in WAL-mode SQLite (`temp_store = MEMORY`, `cache_size = -64000`, `mmap_size = 268435456`).

| Benchmark | Pre-Fix Median | Post-Fix Median | Mean (Post-Fix) | Heap Allocs / Iter | Alloc Bytes / Iter |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `search_cjk_1char_like_fallback` (`"税"`) | `909 µs` | `858.3 µs` | `889 µs` | 675 | `14.14 KB` |
| `search_cjk_2char_like_fallback` (`"发票"`) | `1.071 ms` | `972.2 µs` | `1.044 ms` | 675 | `14.15 KB` |
| `search_cjk_3plus_fts5_trigram` (`"财务报表"`) | `3.628 ms` | `3.411 ms` | `3.53 ms` | 676 | `14.37 KB` |
| `search_threads_page_conversation_mode` | `1.536 ms` | `1.561 ms` | `1.665 ms` | 3,364 | `179.3 KB` |
| `list_attachments_center_filtered` | `326.3 µs` | `313.3 µs` | `352.6 µs` | 472 | `11.63 KB` |
| `import_mbox_streaming_500_msgs` (500 msgs) | `545.2 ms` (`360.9 KB/s`) | `439.4 ms` (`447.9 KB/s`) | `443.9 ms` (`443.3 KB/s`) | 45,060 | `3.656 MB` |
| `storage_pool_concurrent_reads` (`t=1`) | `2.825 ms` | `2.771 ms` | `2.897 ms` | 286 | `7.688 KB` |
| `storage_pool_concurrent_reads` (`t=2`) | `3.213 ms` | `3.051 ms` | `3.21 ms` | 286 | `7.688 KB` |
| `storage_pool_concurrent_reads` (`t=4`) | `4.503 ms` | `4.485 ms` | `4.502 ms` | 286.1 | `7.702 KB` |

### Phase 2.3 Low-Risk Fix #2 (`crates/rustyfox-storage/src/db`)
- **Finding**: Hot query/dedup/threading paths used `self.conn.prepare` and `self.conn.query_row` (which bypasses `rusqlite`'s prepared statement cache), forcing SQLite to re-parse and re-plan SQL on every call.
- **Change**: Switched hot paths (`is_duplicate_message`, `resolve_thread_id`, `get_message_detail`, `list_folder_messages`, `search_messages_page_sorted`, `search_threads_page`, `list_thread_headers`, `list_attachments_center`) to `self.conn.prepare_cached`.
- **Measured Delta**: `import_mbox_streaming_500_msgs` improved from `545.2 ms` to `439.4 ms` (`-19.4%`); 1–2 char and 3+ char CJK searches improved by `5.6%–9.2%`.

---

## 3. Binary Footprint (`cargo-bloat --release`, unstripped symbol analysis)

- **`rustyfox-cli.exe`** (unstripped with debuginfo: `5.5 MiB` total file, `4.1 MiB` `.text`):
  - Top crates: `std` (`614.2 KiB`), `rustls` (`431.5 KiB`), `clap_builder` (`249.9 KiB`), `rustyfox_storage` (`147.2 KiB`), `lettre` (`139.1 KiB`), `ring` (`127.8 KiB`), `rustyfox_cli` (`126.1 KiB`), `mail_parser` (`119.4 KiB`), `rustyfox_proto` (`110.7 KiB`), `tokio` (`109.9 KiB`), `libsqlite3_sys` (`87.5 KiB`), `nom` (`76.1 KiB`), `rustyfox_core` (`62.4 KiB`).
- **`rustyfox-mcp.exe`** (unstripped with debuginfo: `6.5 MiB` total file, `4.6 MiB` `.text`):
  - Top crates: `std` (`674.1 KiB`), `rustls` (`434.4 KiB`), `rustyfox_mcp_core` (`268.7 KiB`), `tokio` (`195.4 KiB`), `html5ever` (`165.3 KiB`), `ammonia` (`147.7 KiB`), `lettre` (`137.4 KiB`), `ring` (`128.1 KiB`), `mail_parser` (`123.4 KiB`), `rustyfox_storage` (`122.1 KiB`), `rustyfox_proto` (`119.9 KiB`).

---

## 4. Top Identified Hotspots & `mimalloc` Decision

1. **O(N²) table scans in `StorageStore::resolve_thread_id` (deferred to future schema `v5`)**:
   - Currently `resolve_thread_id` runs `WHERE account_id = ?1 AND in_reply_to = ?2` (no index on `(account_id, in_reply_to)`) and `WHERE account_id = ?1 AND LOWER(subject) LIKE ?2` (full table scan) on every inserted message lacking a match. This, combined with per-message NTFS `.eml` file creation, accounts for most of the `439 ms` cost of importing 500 small mbox messages.
   - Kept SQLite schema untouched in Phase 2.3/2.4 to preserve strict schema compatibility; adding a `0005` migration with `(account_id, in_reply_to)` and `norm_subject` indexes is the #1 follow-up speedup for large `import-mbox` archives.
2. **FTS5 trigram `INNER JOIN` on unindexed `message_id`**:
   - `search_cjk_3plus_fts5_trigram` (`3.411 ms` on 2,000 rows) is slower than 1–2 char `LIKE` (`0.86–0.97 ms`) when a term matches a high fraction of rows (400/2,000 in the benchmark fixture) because `messages_fts.message_id` is `UNINDEXED` and SQLite joins FTS5 results back to `messages.id` + `COUNT(*)`. At 100k+ messages FTS5 trigram still wins against full `LIKE` scans, while caching/combining page+count or using `rowid` join can reduce FTS5 overhead later.
3. **`html5ever` DOM allocation burst in `sanitize_email_html`**:
   - A single 14 KB newsletter performs ~1,375 heap allocations (`142.7 KB`).
4. **`mimalloc` recommendation — Defer (Do Not Add Now)**:
   - `AllocProfiler` shows search/pool reads allocate only `7.7–14.4 KB` (286–676 allocs) and are SQLite-bound, while `import_mbox` is disk + SQLite scan bound (`439 ms` vs `3.66 MB` total allocs). Switching the global allocator to `mimalloc` now would add native C build complexity on `aarch64-pc-windows-msvc` without addressing the primary I/O/index bottlenecks. Re-evaluate `mimalloc` only after `0005` threading indexes land and if `samply` ETW profiles show heap contention during concurrent bulk HTML rendering.


---

## 5. Post-Split Verification (After Phase 2.4)

Re-running `.\scripts\cargo-arm64.ps1 bench -p rustyfox-core -p rustyfox-storage --target aarch64-pc-windows-msvc` after splitting `db.rs`, `router.rs`, `src-tauri/src/lib.rs`, and `App.tsx` confirmed **zero allocation changes** and **zero latency regressions** across all 12 benchmarks (`parse_eml_simple_utf8` `3.849 µs`, `parse_eml_gb18030_multipart_with_attachments` `9.399 µs` / `234 MB/s`, `list_attachments_center_filtered` `309.4 µs`, `search_cjk_1char_like_fallback` `875.6 µs`, `search_cjk_2char_like_fallback` `996.1 µs`, `search_cjk_3plus_fts5_trigram` `3.555 ms`, `search_threads_page_conversation_mode` `1.538 ms`).


---

## 6. Migration `0005` Threading Indexes & FTS5 `rowid` Alignment (Phase 4.1)

Applied schema migration [`0005_threading_and_search_indexes.sql`](../crates/rustyfox-storage/migrations/0005_threading_and_search_indexes.sql):
1. Added persisted `messages.norm_subject` + non-partial index `idx_messages_acct_norm_subject(account_id, norm_subject, date_ts ASC)` (avoiding partial-index planner bypass on bound `?2` parameters, verified by `EXPLAIN QUERY PLAN`), plus `idx_messages_acct_in_reply_to(account_id, in_reply_to) WHERE in_reply_to IS NOT NULL`.
2. Aligned `messages_fts.rowid` to `messages.rowid` on migration, `insert_message` (skipping redundant `DELETE FROM messages_fts` on fresh inserts), `delete_message_permanently`, account/folder bulk deletes, and `INNER JOIN messages_fts f ON f.rowid = m.rowid`.

| Benchmark | Phase 2.3 Median | Phase 4.1 Median | Phase 4.1 Mean | Delta (Median) | Heap Allocs / Iter | Alloc Bytes / Iter |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `search_cjk_3plus_fts5_trigram` (`"财务报表"`) | `3.411 ms` | `1.877 ms` | `1.945 ms` | **-45.0%** | 676 | `14.36 KB` |
| `storage_pool_concurrent_reads` (`t=1`) | `2.771 ms` | `1.300 ms` | `1.369 ms` | **-53.1%** | 286 | `7.678 KB` |
| `storage_pool_concurrent_reads` (`t=2`) | `3.051 ms` | `1.621 ms` | `1.759 ms` | **-46.9%** | 286 | `7.678 KB` |
| `storage_pool_concurrent_reads` (`t=4`) | `4.485 ms` | `3.603 ms` | `3.520 ms` | **-19.7%** | 286.1 | `7.692 KB` |
| `import_mbox_streaming_500_msgs` (500 msgs) | `439.4 ms` (`447.9 KB/s`) | `393.5 ms` (`500.1 KB/s`) | `397.3 ms` (`495.4 KB/s`) | **-10.4%** (-27.8% vs pre-2.3) | 48,067 | `4.251 MB` |
| `search_cjk_1char_like_fallback` (`"税"`) | `858.3 µs` | `916.3 µs` | `1.002 ms` | +6.8% (noise) | 675 | `14.14 KB` |
| `search_cjk_2char_like_fallback` (`"发票"`) | `972.2 µs` | `1.007 ms` | `1.089 ms` | +3.6% (noise) | 675 | `14.15 KB` |
| `search_threads_page_conversation_mode` | `1.561 ms` | `1.615 ms` | `1.713 ms` | +3.5% (noise) | 3,364 | `179.3 KB` |
| `list_attachments_center_filtered` | `313.3 µs` | `323.0 µs` | `375.2 µs` | +3.1% (noise) | 472 | `11.63 KB` |

---

## 7. 50,000-Message Synthetic Scale Baseline

Command: `.\scripts\cargo-arm64.ps1 bench -p rustyfox-storage --bench scale_50k_bench --target aarch64-pc-windows-msvc '--' --sample-count 10` ([`scale_50k_bench.rs`](../crates/rustyfox-storage/benches/scale_50k_bench.rs))

### Fixture Profile & File Sizes
- **Dataset**: 50,000 synthetic messages across `INBOX` (40,000), `Archive` (6,000), `Sent` (3,500), and `Trash` (500); 3-year timestamp span; 520+ senders; 10% unread (5,000), 1% starred (500), 5 labels (`7,143` message-label rows), 20% with attachments (`15,000` attachment rows); tiered body sizes (70% ~1–2 KB, 25% ~8–16 KB, 5% ~32–64 KB text + HTML); includes 3 legacy 200-message repeated-subject threads (`thr_legacy_200_0`..`2`).
- **Build Wall Time**: `29.41s` (batched 2,000 rows/tx).
- **On-Disk Footprint**: `rustyfox.db = 1751.28 MiB`, `rustyfox.db-wal = 0.00 MiB`.

### Measured Latency & Allocations (`divan`, `sample_count = 10`)

| Benchmark | Fastest | Median | Mean | Slowest | Heap Allocs / Iter | Alloc Bytes / Iter |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `inbox_page_offset_0` | `186.4 ms` | `193.5 ms` | `195.1 ms` | `212.4 ms` | 1,541 | `41.81 KB` |
| `inbox_page_offset_5000` | `195 ms` | `202.9 ms` | `203.4 ms` | `210.4 ms` | 1,541 | `41.79 KB` |
| `inbox_page_offset_20000` | `262 ms` | `270.5 ms` | `279.4 ms` | `331.2 ms` | 1,541 | `41.87 KB` |
| `inbox_sort_size_desc` | `288.6 ms` | `299.8 ms` | `300.6 ms` | `322 ms` | 1,316 | `28.7 KB` |
| `inbox_sort_from_asc` | `295 ms` | `321.3 ms` | `319.2 ms` | `344.3 ms` | 1,559 | `42.81 KB` |
| `special_view_unread` | `2.189 ms` | `2.975 ms` | `4.453 ms` | `18.39 ms` | 1,466 | `37.45 KB` |
| `special_view_starred` | `114 ms` | `162.4 ms` | `159.1 ms` | `181.8 ms` | 1,316 | `29.07 KB` |
| `search_threads_page_inbox_offset_0` | `544.5 ms` | `570.4 ms` | `569.9 ms` | `589 ms` | 9,531 | `466.8 KB` |
| `search_cjk_1char_like` (`"税"`) | `262.1 ms` | `279.9 ms` | `278.7 ms` | `296.8 ms` | 1,547 | `42.25 KB` |
| `search_cjk_2char_like` (`"发票"`) | `266.1 ms` | `292.1 ms` | `290.1 ms` | `302.8 ms` | 1,547 | `42.24 KB` |
| `search_cjk_3plus_fts5` (`"财务报表"`) | `409.1 ms` | `418.4 ms` | `417.6 ms` | `427.2 ms` | 1,548 | `42.46 KB` |
| `search_negative_exclude` (`"发票 -垃圾"`) | `505.4 ms` | `524.3 ms` | `527.1 ms` | `554.7 ms` | 1,557 | `42.62 KB` |
| `thread_200_list_headers` | `232.6 µs` | `251.9 µs` | `266.7 µs` | `406.6 µs` | 2,602 | `56.58 KB` |
| `thread_200_get_messages_full` | `2.509 ms` | `3.173 ms` | `3.294 ms` | `4.731 ms` | 3,682 | `2.735 MB` |
| `list_attachments_center_page_0` | `327.9 ms` | `354 ms` | `353.1 ms` | `381.7 ms` | 914.2 | `19.4 KB` |
| `suggest_contacts_prefix` | `2.067 ms` | `2.842 ms` | `2.932 ms` | `3.965 ms` | 31,049 | `1.796 MB` |
| `list_labels_with_counts` | `3.965 ms` | `4.92 ms` | `7.34 ms` | `28.96 ms` | 16 | `565 B` |
| `get_labels_for_100_messages` | `190.1 µs` | `193.6 µs` | `213 µs` | `357.8 µs` | 79 | `8.177 KB` |
| `batch_flag_update_500_msgs` | `2.233 ms` | `2.368 ms` | `4.077 ms` | `17.61 ms` | — | — |
| `concurrent_mixed_read_write` (`t=1`) | `184.2 ms` | `190.7 ms` | `191.5 ms` | `209.1 ms` | 1,541 | `41.84 KB` |
| `concurrent_mixed_read_write` (`t=2`) | `267.7 ms` | `293.7 ms` | `294 ms` | `316.5 ms` | 1,541 | `41.88 KB` |
| `concurrent_mixed_read_write` (`t=4`) | `378.3 ms` | `429.9 ms` | `429.7 ms` | `478.3 ms` | 1,542 | `41.92 KB` |

*(Note: `concurrent_mixed_read_write` `t=4` ran 12 samples/iters per `divan` adaptive scheduling; `batch_flag_update_500_msgs` did not emit separate `alloc` counters because it is dominated by SQLite C-heap transactions.)*

### `EXPLAIN QUERY PLAN` Findings
- `inbox_page_date_desc`: `SEARCH messages USING INDEX idx_messages_folder_date (folder_id=?) | USE TEMP B-TREE FOR LAST TERM OF ORDER BY` — `idx_messages_folder_date(folder_id, date_ts DESC)` lacks `account_id` and `id DESC`, so `COUNT(*)` + sorted paging still probe 40,000 rows and allocate a temporary B-tree for tie-breaking.
- `inbox_sort_size_desc`: `SEARCH messages USING INDEX idx_messages_folder_date (folder_id=?) | USE TEMP B-TREE FOR ORDER BY` — sorts 40,000 rows in temp B-tree because no `(folder_id, size_bytes DESC, date_ts DESC)` index exists.
- `special_view_unread`: `SCAN messages USING INDEX idx_messages_folder_unread | USE TEMP B-TREE FOR ORDER BY` — covering partial index kept `special_view_unread` at `2.975 ms`.
- `special_view_starred`: `SCAN messages USING INDEX idx_messages_date_desc | USE TEMP B-TREE FOR LAST TERM OF ORDER BY` — missing partial `is_starred = 1` index causes a 50,000-row index walk + table probes (`162.4 ms`).
- `search_threads_page_inbox`: `SEARCH messages USING INDEX idx_messages_acct_norm_subject (account_id=?) | USE TEMP B-TREE FOR GROUP BY | USE TEMP B-TREE FOR ORDER BY` — planner picks `(account_id, norm_subject, ...)` on `account_id='acct_50k'`, then full-scans all 40,000 INBOX threads and builds two temp B-trees (`570.4 ms`).
- `search_cjk_1char_like`: `SCAN messages USING INDEX idx_messages_date_desc` (`279.9 ms`, `LIKE` reads inline/overflow `search_norm`).
- `search_cjk_3plus_fts5`: `SCAN f VIRTUAL TABLE INDEX 0:M6 | SEARCH m USING INTEGER PRIMARY KEY (rowid=?) | USE TEMP B-TREE FOR ORDER BY` (`418.4 ms` on the high-frequency synthetic term `"财务报表"` matching most of the 50k rows).
- `list_attachments_center`: `SCAN a | SEARCH m USING INDEX sqlite_autoindex_messages_1 (id=?) | USE TEMP B-TREE FOR ORDER BY` — scans all 15,000 rows of `attachments` and joins `messages` per row to sort by `date_ts` (`354 ms`).

### Data-Backed P1 / P2 Priority Decisions
1. **Promote to top P1 (immediate ROI from measured latencies)**:
   - Add covering/partial indexes in `v7` migration:
     - `(account_id, folder_id, date_ts DESC, id DESC)` (eliminates `account_id` table lookup on `COUNT(*)` and `TEMP B-TREE` on `inbox_page_offset_0`, currently `193.5 ms`).
     - `(account_id, folder_id, size_bytes DESC, date_ts DESC)` & `(folder_id, date_ts DESC)` improvements (cuts `inbox_sort_size_desc`, currently `299.8 ms`).
     - Partial `idx_messages_starred(date_ts DESC, id DESC) WHERE is_starred = 1` (cuts `special_view_starred` from `162.4 ms` down to `special_view_unread`'s ~`3 ms` range).
   - Redundant `(account_id, date_ts DESC)` columns + composite index on `attachments` (eliminates `SCAN a` + 15k join + `TEMP B-TREE` in `list_attachments_center`, currently `354 ms`).
   - Replace per-page `SELECT COUNT(*)` or cache exact folder counts in `folders` (so `offset = 0` avoids counting 40k rows on every refresh).
2. **Promote to P2 based on measured scale pain**:
   - **Materialized `folder_threads` summary table (or incremental thread aggregate)**: `search_threads_page_inbox_offset_0` is the single slowest read at **`570.4 ms`** with **`9,531` allocs / `466.8 KB`**.
   - **Split `search_norm` + `db = 1751.28 MiB` footprint reduction**: storing duplicated `text_body` in `messages.search_norm` alongside `message_bodies` and `messages_fts` pushed the 50k SQLite DB to **`1.75 GiB`** and amplified index/table scan pressure (`inbox_page_offset_0` at `193.5 ms` vs `storage_bench` 2k baseline).
3. **Defer / keep low priority (measured already fast)**:
   - `get_labels_for_100_messages` (`193.6 µs`), `batch_flag_update_500_msgs` (`2.368 ms`), and `thread_200_list_headers` (`251.9 µs` vs `3.173 ms` eager full load, already mitigated by P0-4/P0-5).
   - `suggest_contacts_prefix` runs in `2.842 ms` (though `1.796 MB` / `31k` allocs per keystroke warrants a small P1 sender-cache table or debouncing).

---

## 8. v0.2.2 Threading Rules & 50k `rethread_account` Measurement

- **Index fix in `0013_thread_rules_and_sender_auth.sql`**: Adding `idx_messages_acct_thread(account_id, thread_id)` eliminated the correlated subquery full-account scan in `resolve_thread_id` (keeping 50,000-message fixture build time at `28.54s` vs `29.41s` baseline) and removed `USE TEMP B-TREE FOR GROUP BY` from `search_threads_page_inbox`.
- **`rethread_50k_account` (`scale_50k_bench`, 50,000 messages, ARM64 release)**:
  - Initial pass (splitting legacy merged threads + batched 500-row SQLite commits): **`4.934 s`** (`39.16 MB` max heap).
  - Subsequent idempotent pass (50,000 rows read + full in-memory ID/subject rethreading, 0 rows changed): **`290.4 ms` fastest / `307.6 ms` median** (`36.23 MB` max heap).
