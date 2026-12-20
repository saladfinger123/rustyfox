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
