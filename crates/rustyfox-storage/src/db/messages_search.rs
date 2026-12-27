use std::collections::HashMap;

use rusqlite::{OptionalExtension, params, types::Value};
use rustyfox_core::{
    model::{
        AttachmentCenterItem, AttachmentCenterPage, AttachmentMeta, MessageDetail, MessageHeader,
        MessageSortBy, RetentionPolicy, ThreadSummary,
    },
    search::{compile_fts5_trigram_match, parse_search_query},
    threading::parse_subject_threading,
};

use super::{
    StorageError, StorageStore, iso_date_end_ts, iso_date_start_ts, like_contains,
    row_to_message_header, sender_auth_to_str, sync_state_to_str,
};

fn append_date_bounds(
    mut where_clause: String,
    args: &mut Vec<Value>,
    min_date_ts: Option<i64>,
    max_date_ts: Option<i64>,
) -> String {
    let mut extras = Vec::new();
    if let Some(ts) = min_date_ts {
        args.push(Value::Integer(ts));
        extras.push(format!("m.date_ts >= ?{}", args.len()));
    }
    if let Some(ts) = max_date_ts {
        args.push(Value::Integer(ts));
        extras.push(format!("m.date_ts <= ?{}", args.len()));
    }
    if !extras.is_empty() {
        if where_clause.is_empty() {
            where_clause = format!(" WHERE {}", extras.join(" AND "));
        } else {
            where_clause.push_str(&format!(" AND {}", extras.join(" AND ")));
        }
    }
    where_clause
}

fn append_folder_role_filter(
    mut where_clause: String,
    args: &mut Vec<Value>,
    folder_role: Option<&str>,
) -> String {
    if let Some(role) = folder_role.map(str::trim).filter(|s| !s.is_empty()) {
        args.push(Value::Text(role.to_lowercase()));
        let clause = format!(
            "EXISTS (SELECT 1 FROM folders f_role WHERE f_role.id = m.folder_id AND LOWER(f_role.role) = ?{})",
            args.len()
        );
        if where_clause.is_empty() {
            where_clause = format!(" WHERE {clause}");
        } else {
            where_clause.push_str(&format!(" AND {clause}"));
        }
    }
    where_clause
}

pub const SUBJECT_THREAD_WINDOW_SECS: i64 = 30 * 86_400;
pub const MAX_THREAD_MESSAGES: usize = 100;

/// Deferred filesystem `.eml` move to execute only after the enclosing SQLite transaction commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEmlMove {
    pub message_id: String,
    pub old_rel: String,
    pub new_rel: String,
}

impl StorageStore {
    /// Check whether a message already exists in this account/folder using
    /// `rfc_message_id` first, then `(folder_id, subject, date_ts)` fallback.
    pub fn is_duplicate_message(
        &self,
        account_id: &str,
        folder_id: &str,
        rfc_message_id: Option<&str>,
        subject: &str,
        date_ts: i64,
    ) -> Result<bool, StorageError> {
        if let Some(mid) = rfc_message_id
            && !mid.trim().is_empty()
        {
            let mut stmt = self.conn.prepare_cached(
                "SELECT 1 FROM messages WHERE account_id = ?1 AND rfc_message_id = ?2 LIMIT 1",
            )?;
            let found: Option<i64> = stmt.query_row(params![account_id, mid], |r| r.get(0)).optional()?;
            if found.is_some() {
                return Ok(true);
            }
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT 1 FROM messages WHERE folder_id = ?1 AND subject = ?2 AND date_ts = ?3 LIMIT 1",
        )?;
        let fallback: Option<i64> = stmt
            .query_row(params![folder_id, subject, date_ts], |r| r.get(0))
            .optional()?;
        Ok(fallback.is_some())
    }

    pub fn find_visible_participants_by_rfc_message_id(
        &self,
        account_id: &str,
        rfc_message_id: &str,
    ) -> Result<Vec<String>, StorageError> {
        let clean = rfc_message_id.trim();
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT from_addr, to_addrs, cc_addrs FROM messages
             WHERE account_id = ?1 AND rfc_message_id = ?2
             LIMIT 1",
        )?;
        let row: Option<(String, String, String)> = stmt
            .query_row(params![account_id, clean], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((from_addr, to_addrs, cc_addrs)) = row else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for field in [from_addr, to_addrs, cc_addrs] {
            for part in field.split([',', ';']) {
                let p = part.trim();
                if !p.is_empty() {
                    out.push(p.to_string());
                }
            }
        }
        Ok(out)
    }

    pub fn clear_message_index(&self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            "DELETE FROM attachments;
             DELETE FROM message_bodies;
             DELETE FROM message_labels;
             DELETE FROM messages_fts;
             DELETE FROM messages;
             DELETE FROM folders;",
        )?;
        Ok(())
    }

    fn thread_has_capacity(&self, account_id: &str, thread_id: &str) -> Result<bool, StorageError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM messages WHERE account_id = ?1 AND thread_id = ?2")?;
        let count: i64 = stmt.query_row(params![account_id, thread_id], |r| r.get(0))?;
        Ok(count < MAX_THREAD_MESSAGES as i64)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve_thread_id(
        &self,
        account_id: &str,
        exclude_message_id: Option<&str>,
        rfc_message_id: Option<&str>,
        in_reply_to: Option<&str>,
        references: &[String],
        subject: &str,
        date_ts: i64,
        fallback_thread_id: &str,
    ) -> Result<String, StorageError> {
        let excl = exclude_message_id.unwrap_or("");
        if let Some(irt) = in_reply_to.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn.prepare_cached(
                "SELECT thread_id FROM messages
                 WHERE account_id = ?1 AND rfc_message_id = ?2 AND id != ?3
                 ORDER BY date_ts ASC LIMIT 1",
            )?;
            if let Some(tid) = stmt
                .query_row(params![account_id, irt, excl], |r| r.get::<_, String>(0))
                .optional()?
                && self.thread_has_capacity(account_id, &tid)?
            {
                return Ok(tid);
            }
        }

        if !references.is_empty() {
            let mut stmt = self.conn.prepare_cached(
                "SELECT thread_id FROM messages
                 WHERE account_id = ?1 AND rfc_message_id = ?2 AND id != ?3
                 ORDER BY date_ts ASC LIMIT 1",
            )?;
            for r in references.iter().rev() {
                let trimmed = r.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(tid) = stmt
                    .query_row(params![account_id, trimmed, excl], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
                    && self.thread_has_capacity(account_id, &tid)?
                {
                    return Ok(tid);
                }
            }
        }

        if let Some(mid) = rfc_message_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn.prepare_cached(
                "SELECT thread_id FROM messages
                 WHERE account_id = ?1 AND in_reply_to = ?2 AND id != ?3
                 ORDER BY date_ts ASC LIMIT 1",
            )?;
            if let Some(tid) = stmt
                .query_row(params![account_id, mid, excl], |r| r.get::<_, String>(0))
                .optional()?
                && self.thread_has_capacity(account_id, &tid)?
            {
                return Ok(tid);
            }
        }

        let (norm_raw, is_reply) = parse_subject_threading(subject);
        let norm = norm_raw.to_lowercase();
        if !norm.is_empty() && date_ts > 0 {
            if is_reply {
                // Reply/forward: join the most recent same-subject thread not later than this message (within 30d).
                let min_ts = date_ts.saturating_sub(SUBJECT_THREAD_WINDOW_SECS);
                let mut stmt = self.conn.prepare_cached(
                    "SELECT thread_id FROM messages
                     WHERE account_id = ?1 AND norm_subject = ?2 AND id != ?3
                       AND date_ts >= ?4 AND date_ts <= ?5
                     ORDER BY date_ts DESC, id DESC LIMIT 1",
                )?;
                if let Some(tid) = stmt
                    .query_row(params![account_id, norm, excl, min_ts, date_ts], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
                    && self.thread_has_capacity(account_id, &tid)?
                {
                    return Ok(tid);
                }
            } else {
                // Non-reply original: only absorb a later orphan-reply thread (no non-reply root yet) within 30d.
                let max_ts = date_ts.saturating_add(SUBJECT_THREAD_WINDOW_SECS);
                let mut stmt = self.conn.prepare_cached(
                    "SELECT m.thread_id FROM messages m
                     WHERE m.account_id = ?1 AND m.norm_subject = ?2 AND m.id != ?3
                       AND m.date_ts >= ?4 AND m.date_ts <= ?5
                       AND m.subject_is_reply = 1
                       AND NOT EXISTS (
                           SELECT 1 FROM messages m2
                           WHERE m2.account_id = m.account_id
                             AND m2.thread_id = m.thread_id
                             AND m2.id != ?3
                             AND m2.subject_is_reply = 0
                       )
                     ORDER BY m.date_ts ASC, m.id ASC LIMIT 1",
                )?;
                if let Some(tid) = stmt
                    .query_row(params![account_id, norm, excl, date_ts, max_ts], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
                    && self.thread_has_capacity(account_id, &tid)?
                {
                    return Ok(tid);
                }
            }
        }

        Ok(fallback_thread_id.to_string())
    }

    /// Recompute `thread_id`, `norm_subject`, and `subject_is_reply` for every message in
    /// `account_id` from scratch (ignoring any stale `thread_id`), committing only changed rows
    /// in batches of 500. Deterministic regardless of message insertion order.
    pub fn rethread_account(&self, account_id: &str) -> Result<usize, StorageError> {
        struct Row {
            id: String,
            rfc_message_id: Option<String>,
            in_reply_to: Option<String>,
            references: Vec<String>,
            date_ts: i64,
            old_thread_id: String,
            old_subject_is_reply: bool,
            old_norm_subject: String,
            norm_subject: String,
            subject_is_reply: bool,
            content_sha256: String,
        }

        let mut rows: Vec<Row> = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, rfc_message_id, in_reply_to, references_json, subject, date_ts,
                        thread_id, subject_is_reply, norm_subject, content_sha256
                 FROM messages
                 WHERE account_id = ?1",
            )?;
            let mapped = stmt.query_map(params![account_id], |r| {
                let refs_raw: String = r.get(3)?;
                let references: Vec<String> = serde_json::from_str(&refs_raw).unwrap_or_default();
                let subject: String = r.get(4)?;
                let (norm_raw, subject_is_reply) = parse_subject_threading(&subject);
                Ok(Row {
                    id: r.get(0)?,
                    rfc_message_id: r.get(1)?,
                    in_reply_to: r.get(2)?,
                    references,
                    date_ts: r.get(5)?,
                    old_thread_id: r.get(6)?,
                    old_subject_is_reply: r.get::<_, i32>(7)? != 0,
                    old_norm_subject: r.get(8)?,
                    norm_subject: norm_raw.to_lowercase(),
                    subject_is_reply,
                    content_sha256: r.get(9)?,
                })
            })?;
            for item in mapped {
                rows.push(item?);
            }
        }
        if rows.is_empty() {
            return Ok(0);
        }

        // Canonical chronological sort: non-replies before replies on equal timestamps so
        // insertion order never affects grouping.
        rows.sort_by(|a, b| {
            a.date_ts
                .cmp(&b.date_ts)
                .then_with(|| a.subject_is_reply.cmp(&b.subject_is_reply))
                .then_with(|| a.rfc_message_id.cmp(&b.rfc_message_id))
                .then_with(|| a.norm_subject.cmp(&b.norm_subject))
                .then_with(|| a.content_sha256.cmp(&b.content_sha256))
                .then_with(|| a.id.cmp(&b.id))
        });

        let n = rows.len();
        let mut parent: Vec<usize> = (0..n).collect();
        let mut size: Vec<usize> = vec![1; n];

        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        fn union_capped(parent: &mut [usize], size: &mut [usize], a: usize, b: usize) -> bool {
            let ra = find(parent, a);
            let rb = find(parent, b);
            if ra == rb {
                return true;
            }
            if size[ra] + size[rb] > MAX_THREAD_MESSAGES {
                return false;
            }
            // Keep the smaller canonical index as root (earliest message in the group).
            let (keep, drop) = if ra < rb { (ra, rb) } else { (rb, ra) };
            parent[drop] = keep;
            size[keep] += size[drop];
            true
        }

        // Pass 1: ID-based linking (`In-Reply-To` and `References`), always highest priority.
        let mut mid_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);
        for (i, row) in rows.iter().enumerate() {
            if let Some(mid) = row.rfc_message_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                mid_to_idx.entry(mid).or_insert(i);
            }
        }
        let mut missing_ref_owner: HashMap<&str, usize> = HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            let mut linked_existing = false;
            if let Some(irt) = row.in_reply_to.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(&target) = mid_to_idx.get(irt) {
                    union_capped(&mut parent, &mut size, i, target);
                    linked_existing = true;
                } else if let Some(&owner) = missing_ref_owner.get(irt) {
                    union_capped(&mut parent, &mut size, i, owner);
                } else {
                    missing_ref_owner.insert(irt, i);
                }
            }
            if !linked_existing {
                for r in row.references.iter().rev() {
                    let trimmed = r.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some(&target) = mid_to_idx.get(trimmed) {
                        union_capped(&mut parent, &mut size, i, target);
                        break;
                    } else if let Some(&owner) = missing_ref_owner.get(trimmed) {
                        union_capped(&mut parent, &mut size, i, owner);
                        break;
                    } else {
                        missing_ref_owner.insert(trimmed, i);
                    }
                }
            }
        }

        // Pass 2: Subject-based fallback in chronological order.
        // For each `norm_subject`, track seen messages `(date_ts, row_idx)` so replies join the
        // most recent same-subject thread with `date_ts <= cur.date_ts` within 30 days, while
        // two non-replies never merge with each other.
        let mut seen_by_subject: HashMap<&str, Vec<(i64, usize)>> = HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            if row.norm_subject.is_empty() || row.date_ts <= 0 {
                continue;
            }
            let list = seen_by_subject.entry(row.norm_subject.as_str()).or_default();
            if row.subject_is_reply {
                let min_ts = row.date_ts.saturating_sub(SUBJECT_THREAD_WINDOW_SECS);
                let cur_root = find(&mut parent, i);
                if let Some(&(_, cand_idx)) = list.iter().rev().find(|&&(ts, idx)| {
                    ts >= min_ts && ts <= row.date_ts && find(&mut parent, idx) != cur_root
                }) {
                    let _ = union_capped(&mut parent, &mut size, i, cand_idx);
                }
            }
            list.push((row.date_ts, i));
        }

        // Assign deterministic canonical `thread_id` per group from its earliest member.
        let mut root_to_tid: HashMap<usize, String> = HashMap::new();
        let mut used_tids: std::collections::HashSet<String> = std::collections::HashSet::new();
        for i in 0..n {
            let root = find(&mut parent, i);
            if root_to_tid.contains_key(&root) {
                continue;
            }
            let r = &rows[root];
            let base = r
                .references
                .first()
                .map(String::as_str)
                .or(r.in_reply_to.as_deref())
                .or(r.rfc_message_id.as_deref())
                .map(|m| format!("thr_{m}"))
                .unwrap_or_else(|| format!("thr_{}", r.id));
            let tid = if used_tids.insert(base.clone()) {
                base
            } else {
                let unique = format!("thr_{}", r.id);
                used_tids.insert(unique.clone());
                unique
            };
            root_to_tid.insert(root, tid);
        }

        let mut changes: Vec<(&str, &str, i32, &str)> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let root = find(&mut parent, i);
            let new_tid = root_to_tid[&root].as_str();
            if row.old_thread_id != new_tid
                || row.old_subject_is_reply != row.subject_is_reply
                || row.old_norm_subject != row.norm_subject
            {
                changes.push((
                    new_tid,
                    row.norm_subject.as_str(),
                    i32::from(row.subject_is_reply),
                    row.id.as_str(),
                ));
            }
        }
        if changes.is_empty() {
            return Ok(0);
        }

        let total_changed = changes.len();
        const BATCH_SIZE: usize = 500;
        let own_tx = self.conn.is_autocommit();
        for chunk in changes.chunks(BATCH_SIZE) {
            if own_tx {
                self.begin_tx()?;
            }
            let batch_res = (|| -> Result<(), StorageError> {
                let mut upd = self.conn.prepare_cached(
                    "UPDATE messages
                     SET thread_id = ?1, norm_subject = ?2, subject_is_reply = ?3
                     WHERE id = ?4",
                )?;
                for &(tid, norm, is_rep, id) in chunk {
                    upd.execute(params![tid, norm, is_rep, id])?;
                }
                Ok(())
            })();
            match batch_res {
                Ok(()) => {
                    if own_tx {
                        self.commit_tx()?;
                    }
                }
                Err(e) => {
                    if own_tx {
                        let _ = self.rollback_tx();
                    }
                    return Err(e);
                }
            }
        }
        Ok(total_changed)
    }

    /// Recompute `sender_auth` for all `full` messages in `account_id` from their SSOT `.eml`
    /// files against the account's `imap_host`, committing changed rows in batches of 500.
    pub fn backfill_sender_auth_account(
        &self,
        account_id: &str,
        imap_host: Option<&str>,
    ) -> Result<usize, StorageError> {
        let mut rows: Vec<(String, String, String)> = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, eml_rel_path, sender_auth
                 FROM messages
                 WHERE account_id = ?1 AND sync_state = 'full' AND eml_rel_path != ''",
            )?;
            let mapped = stmt.query_map(params![account_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            for item in mapped {
                rows.push(item?);
            }
        }
        if rows.is_empty() {
            return Ok(0);
        }

        let mut updates: Vec<(String, &'static str)> = Vec::new();
        for (id, rel_path, old_auth) in rows {
            let new_status = match self.read_eml_bytes(&rel_path)? {
                Some(bytes) => rustyfox_core::auth_results::evaluate_sender_auth(&bytes, imap_host),
                None => rustyfox_core::model::SenderAuthStatus::Unverifiable,
            };
            let new_str = sender_auth_to_str(new_status);
            if old_auth != new_str {
                updates.push((id, new_str));
            }
        }
        if updates.is_empty() {
            return Ok(0);
        }

        let total_changed = updates.len();
        const BATCH_SIZE: usize = 500;
        let own_tx = self.conn.is_autocommit();
        for chunk in updates.chunks(BATCH_SIZE) {
            if own_tx {
                self.begin_tx()?;
            }
            let res = (|| -> Result<(), StorageError> {
                let mut upd = self
                    .conn
                    .prepare_cached("UPDATE messages SET sender_auth = ?1 WHERE id = ?2")?;
                for (id, auth_str) in chunk {
                    upd.execute(params![auth_str, id])?;
                }
                Ok(())
            })();
            match res {
                Ok(()) => {
                    if own_tx {
                        self.commit_tx()?;
                    }
                }
                Err(e) => {
                    if own_tx {
                        let _ = self.rollback_tx();
                    }
                    return Err(e);
                }
            }
        }
        Ok(total_changed)
    }

    pub fn insert_message(&self, detail: &MessageDetail) -> Result<(), StorageError> {
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let res = self.insert_message_inner(detail);
        match res {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(())
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    fn insert_message_inner(&self, detail: &MessageDetail) -> Result<(), StorageError> {
        let h = &detail.header;
        let resolved_thread_id = self.resolve_thread_id(
            &h.account_id,
            Some(&h.id),
            h.rfc_message_id.as_deref(),
            h.in_reply_to.as_deref(),
            &h.references,
            &h.subject,
            h.date_ts,
            &h.thread_id,
        )?;
        let (norm_raw, subject_is_reply) = parse_subject_threading(&h.subject);
        let norm_subject = norm_raw.to_lowercase();
        let refs_json = serde_json::to_string(&h.references)?;
        let att_names: String = detail
            .attachments
            .iter()
            .filter(|a| !a.is_inline)
            .map(|a| a.filename.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let search_norm = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}",
            h.subject,
            h.from_name.as_deref().unwrap_or(""),
            h.from_addr,
            h.to_addrs,
            h.cc_addrs,
            detail.text_body,
            att_names
        )
        .to_lowercase();

        // If another message row occupies the same (folder_id, imap_uid), clean up its FTS5 + row explicitly
        // so we never leave orphaned FTS5 entries behind.
        if let Some(uid) = h.imap_uid {
            let conflicting: Option<(i64, String)> = {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT rowid, id FROM messages WHERE folder_id = ?1 AND imap_uid = ?2 AND id != ?3",
                )?;
                stmt.query_row(params![h.folder_id, uid, h.id], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?
            };
            if let Some((conflict_rowid, conflict_id)) = conflicting {
                self.conn
                    .prepare_cached("DELETE FROM messages_fts WHERE rowid = ?1")?
                    .execute(params![conflict_rowid])?;
                self.conn
                    .prepare_cached("DELETE FROM messages WHERE id = ?1")?
                    .execute(params![conflict_id])?;
            }
        }

        let existing_rowid: Option<i64> = {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT rowid FROM messages WHERE id = ?1")?;
            stmt.query_row(params![h.id], |r| r.get(0)).optional()?
        };
        if let Some(old_rowid) = existing_rowid {
            let mut del_fts = self
                .conn
                .prepare_cached("DELETE FROM messages_fts WHERE rowid = ?1")?;
            del_fts.execute(params![old_rowid])?;
        }

        // Use ON CONFLICT(id) DO UPDATE (never INSERT OR REPLACE) so existing rowid & message_labels are preserved.
        {
            let mut ins_msg = self.conn.prepare_cached(
                "INSERT INTO messages (
                    id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to,
                    references_json, thread_id, subject, from_name, from_addr, to_addrs,
                    cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment,
                    size_bytes, eml_rel_path, content_sha256, sync_state, search_norm, norm_subject,
                    subject_is_reply, sender_auth
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                    ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24,
                    ?25, ?26
                 )
                 ON CONFLICT(id) DO UPDATE SET
                    account_id = excluded.account_id,
                    folder_id = excluded.folder_id,
                    imap_uid = excluded.imap_uid,
                    rfc_message_id = excluded.rfc_message_id,
                    in_reply_to = excluded.in_reply_to,
                    references_json = excluded.references_json,
                    thread_id = excluded.thread_id,
                    subject = excluded.subject,
                    from_name = excluded.from_name,
                    from_addr = excluded.from_addr,
                    to_addrs = excluded.to_addrs,
                    cc_addrs = excluded.cc_addrs,
                    date_ts = excluded.date_ts,
                    snippet = excluded.snippet,
                    is_read = excluded.is_read,
                    is_starred = excluded.is_starred,
                    has_attachment = excluded.has_attachment,
                    size_bytes = excluded.size_bytes,
                    eml_rel_path = excluded.eml_rel_path,
                    content_sha256 = excluded.content_sha256,
                    sync_state = excluded.sync_state,
                    search_norm = excluded.search_norm,
                    norm_subject = excluded.norm_subject,
                    subject_is_reply = excluded.subject_is_reply,
                    sender_auth = excluded.sender_auth",
            )?;
            ins_msg.execute(params![
                h.id,
                h.account_id,
                h.folder_id,
                h.imap_uid,
                h.rfc_message_id,
                h.in_reply_to,
                refs_json,
                resolved_thread_id,
                h.subject,
                h.from_name,
                h.from_addr,
                h.to_addrs,
                h.cc_addrs,
                h.date_ts,
                h.snippet,
                i32::from(h.is_read),
                i32::from(h.is_starred),
                i32::from(h.has_attachment),
                h.size_bytes as i64,
                h.eml_rel_path,
                h.content_sha256,
                sync_state_to_str(h.sync_state),
                search_norm,
                norm_subject,
                i32::from(subject_is_reply),
                sender_auth_to_str(h.sender_auth),
            ])?;
        }
        let msg_rowid: i64 = match existing_rowid {
            Some(r) => r,
            None => self.conn.last_insert_rowid(),
        };

        if let Some(mid) = h.rfc_message_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let mut upd_thr = self.conn.prepare_cached(
                "UPDATE messages SET thread_id = ?1
                 WHERE account_id = ?2 AND in_reply_to = ?3 AND thread_id != ?1",
            )?;
            upd_thr.execute(params![resolved_thread_id, h.account_id, mid])?;
        }

        {
            let mut ins_body = self.conn.prepare_cached(
                "INSERT OR REPLACE INTO message_bodies (message_id, text_body, html_body)
                 VALUES (?1, ?2, ?3)",
            )?;
            ins_body.execute(params![h.id, detail.text_body, detail.html_body])?;
        }

        {
            let mut del_att = self
                .conn
                .prepare_cached("DELETE FROM attachments WHERE message_id = ?1")?;
            del_att.execute(params![h.id])?;
        }
        if !detail.attachments.is_empty() {
            let mut ins_att = self.conn.prepare_cached(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached, is_inline)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for att in &detail.attachments {
                ins_att.execute(params![
                    att.id,
                    att.message_id,
                    att.filename,
                    att.content_type,
                    att.size_bytes as i64,
                    att.content_id,
                    att.part_index as i64,
                    att.imap_section,
                    i32::from(att.is_cached),
                    i32::from(att.is_inline),
                ])?;
            }
        }

        // Sync FTS5 trigram row aligned to `messages.rowid`
        let from_combined = match &h.from_name {
            Some(n) if !n.is_empty() => format!("{n} {}", h.from_addr),
            _ => h.from_addr.clone(),
        };
        {
            let mut ins_fts = self.conn.prepare_cached(
                "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            ins_fts.execute(params![
                msg_rowid,
                h.id,
                h.subject,
                from_combined,
                h.to_addrs,
                detail.text_body,
                att_names
            ])?;
        }

        Ok(())
    }

    pub fn get_message_detail(&self, message_id: &str) -> Result<Option<MessageDetail>, StorageError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256, m.sync_state,
                    m.sender_auth, b.text_body, b.html_body
             FROM messages m
             LEFT JOIN message_bodies b ON b.message_id = m.id
             WHERE m.id = ?1",
        )?;
        let row = stmt
            .query_row(params![message_id], |r| {
                let header = row_to_message_header(r)?;
                let text_body: String = r.get::<_, Option<String>>(23)?.unwrap_or_default();
                let html_body: Option<String> = r.get(24)?;
                Ok((header, text_body, html_body))
            })
            .optional()?;
        let Some((header, text_body, html_body)) = row else {
            return Ok(None);
        };
        let attachments = self.list_attachments(&header.id)?;
        Ok(Some(MessageDetail {
            header,
            text_body,
            html_body,
            attachments,
        }))
    }

    pub fn list_folder_messages(
        &self,
        folder_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<MessageHeader>, StorageError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to,
                    references_json, thread_id, subject, from_name, from_addr,
                    to_addrs, cc_addrs, date_ts, snippet, is_read, is_starred,
                    has_attachment, size_bytes, eml_rel_path, content_sha256, sync_state,
                    sender_auth
             FROM messages
             WHERE folder_id = ?1
             ORDER BY date_ts DESC
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt.query_map(
            params![folder_id, limit.max(1) as i64, offset as i64],
            row_to_message_header,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn count_folder_messages(&self, folder_id: &str) -> Result<usize, StorageError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
            params![folder_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn set_message_flags_quiet(
        &self,
        message_id: &str,
        is_read: Option<bool>,
        is_starred: Option<bool>,
    ) -> Result<bool, StorageError> {
        let updated = match (is_read, is_starred) {
            (Some(r), Some(s)) => self.conn.execute(
                "UPDATE messages SET is_read = ?1, is_starred = ?2 WHERE id = ?3",
                params![i32::from(r), i32::from(s), message_id],
            )?,
            (Some(r), None) => self.conn.execute(
                "UPDATE messages SET is_read = ?1 WHERE id = ?2",
                params![i32::from(r), message_id],
            )?,
            (None, Some(s)) => self.conn.execute(
                "UPDATE messages SET is_starred = ?1 WHERE id = ?2",
                params![i32::from(s), message_id],
            )?,
            (None, None) => 0,
        };
        Ok(updated > 0)
    }

    pub fn set_message_flags(
        &self,
        message_id: &str,
        is_read: Option<bool>,
        is_starred: Option<bool>,
    ) -> Result<bool, StorageError> {
        let updated = self.set_message_flags_quiet(message_id, is_read, is_starred)?;
        if updated && is_read.is_some() {
            let folder_id: Option<String> = self
                .conn
                .prepare_cached("SELECT folder_id FROM messages WHERE id = ?1")?
                .query_row(params![message_id], |r| r.get(0))
                .optional()?;
            if let Some(fid) = folder_id {
                self.refresh_folder_unread_count(&fid)?;
            }
        }
        Ok(updated)
    }

    pub fn move_message_to_folder(
        &self,
        message_id: &str,
        target_folder_id: &str,
    ) -> Result<bool, StorageError> {
        self.move_message_to_folder_inner(message_id, target_folder_id, true)
    }

    /// Update a message's folder and planned `.eml` path inside the current DB transaction
    /// without touching disk; caller must invoke `apply_pending_eml_moves` after `COMMIT`.
    pub fn move_message_db_only(
        &self,
        message_id: &str,
        target_folder_id: &str,
        refresh_unread: bool,
    ) -> Result<(bool, Option<PendingEmlMove>), StorageError> {
        let current: Option<(String, String, i64, String)> = self
            .conn
            .query_row(
                "SELECT account_id, folder_id, date_ts, eml_rel_path FROM messages WHERE id = ?1",
                params![message_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((account_id, old_folder_id, date_ts, old_eml_rel_path)) = current else {
            return Ok((false, None));
        };
        if old_folder_id == target_folder_id {
            return Ok((true, None));
        }
        let Some(target_folder) = self.get_folder(target_folder_id)? else {
            return Ok((false, None));
        };
        if target_folder.account_id != account_id {
            return Ok((false, None));
        }

        let target_folder_seg = if !target_folder.display_name.trim().is_empty() {
            target_folder.display_name.as_str()
        } else {
            target_folder.imap_name.as_str()
        };

        let pending_move = if let Some(eml_store) = self.eml_store()
            && !old_eml_rel_path.is_empty()
            && eml_store
                .resolve_mail_path(&old_eml_rel_path)
                .is_ok_and(|p| p.is_file())
        {
            let planned_rel = eml_store.plan_move_eml_rel_path(
                &old_eml_rel_path,
                &account_id,
                target_folder_seg,
                date_ts,
                message_id,
            )?;
            (planned_rel != old_eml_rel_path).then(|| PendingEmlMove {
                message_id: message_id.to_string(),
                old_rel: old_eml_rel_path.clone(),
                new_rel: planned_rel,
            })
        } else {
            None
        };

        let new_rel = pending_move
            .as_ref()
            .map(|m| m.new_rel.as_str())
            .unwrap_or(old_eml_rel_path.as_str());

        let updated = self.conn.execute(
            "UPDATE messages SET folder_id = ?1, eml_rel_path = ?2, imap_uid = NULL WHERE id = ?3",
            params![target_folder_id, new_rel, message_id],
        )?;
        if updated > 0 && refresh_unread {
            self.refresh_folder_unread_count(&old_folder_id)?;
            self.refresh_folder_unread_count(target_folder_id)?;
        }
        Ok((updated > 0, if updated > 0 { pending_move } else { None }))
    }

    /// Execute deferred `.eml` moves on disk after a SQLite transaction has committed.
    /// If an OS move fails, restores `messages.eml_rel_path` to avoid dangling DB paths.
    pub fn apply_pending_eml_moves(&self, moves: &[PendingEmlMove]) {
        if moves.is_empty() {
            return;
        }
        let Some(eml_store) = self.eml_store() else {
            return;
        };
        for mv in moves {
            if let Err(err) = eml_store.move_eml_to_rel(&mv.old_rel, &mv.new_rel) {
                eprintln!(
                    "[storage] post-commit .eml move failed for {} ('{}' -> '{}'): {err}; restoring DB eml_rel_path",
                    mv.message_id, mv.old_rel, mv.new_rel
                );
                let _ = self.conn.execute(
                    "UPDATE messages SET eml_rel_path = ?1 WHERE id = ?2 AND eml_rel_path = ?3",
                    params![mv.old_rel, mv.message_id, mv.new_rel],
                );
            }
        }
    }

    fn move_message_to_folder_inner(
        &self,
        message_id: &str,
        target_folder_id: &str,
        refresh_unread: bool,
    ) -> Result<bool, StorageError> {
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let res = self.move_message_db_only(message_id, target_folder_id, refresh_unread);
        match res {
            Ok((moved, pending_move)) => {
                if own_tx {
                    self.commit_tx()?;
                }
                if let Some(mv) = pending_move {
                    self.apply_pending_eml_moves(&[mv]);
                }
                Ok(moved)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    pub fn mark_message_manually_fetched(&self, message_id: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE messages SET manually_fetched = 1 WHERE id = ?1",
            params![message_id],
        )?;
        Ok(())
    }

    fn build_search_filter(
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
    ) -> (String, String, Vec<Value>) {
        Self::build_search_filter_with_accounts(raw_query, account_id, None, folder_id)
    }

    fn build_search_filter_with_accounts(
        raw_query: &str,
        account_id: Option<&str>,
        allowed_accounts: Option<&[String]>,
        folder_id: Option<&str>,
    ) -> (String, String, Vec<Value>) {
        let q = parse_search_query(raw_query);
        let mut joins = String::new();
        let mut wheres: Vec<String> = Vec::new();
        let mut args: Vec<Value> = Vec::new();

        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(aid.to_string()));
            wheres.push(format!("m.account_id = ?{}", args.len()));
        }
        if let Some(accts) = allowed_accounts.filter(|list| !list.is_empty()) {
            let mut phs = Vec::with_capacity(accts.len());
            for a in accts {
                args.push(Value::Text(a.trim().to_lowercase()));
                phs.push(format!("?{}", args.len()));
            }
            wheres.push(format!("LOWER(m.account_id) IN ({})", phs.join(", ")));
        }
        if let Some(fid) = folder_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(fid.to_string()));
            wheres.push(format!("m.folder_id = ?{}", args.len()));
        }

        let fts_expr = compile_fts5_trigram_match(&q.fts_terms);
        if !fts_expr.is_empty() {
            joins.push_str(" INNER JOIN messages_fts f ON f.rowid = m.rowid");
            args.push(Value::Text(fts_expr));
            wheres.push(format!("messages_fts MATCH ?{}", args.len()));
        }

        if let Some(ref folder) = q.folder {
            joins.push_str(" INNER JOIN folders fld ON fld.id = m.folder_id");
            args.push(Value::Text(folder.to_lowercase()));
            wheres.push(format!(
                "(LOWER(fld.display_name) = ?{n} OR LOWER(fld.imap_name) = ?{n} OR LOWER(fld.role) = ?{n})",
                n = args.len()
            ));
        }

        if let Some(ref label) = q.label {
            joins.push_str(
                " INNER JOIN message_labels ml ON ml.message_id = m.id
                  INNER JOIN labels lb ON lb.id = ml.label_id",
            );
            args.push(Value::Text(label.to_lowercase()));
            wheres.push(format!("LOWER(lb.name) = ?{}", args.len()));
        }

        for term in &q.short_terms {
            args.push(Value::Text(like_contains(term)));
            wheres.push(format!("m.search_norm LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for term in &q.exclude_terms {
            args.push(Value::Text(like_contains(term)));
            wheres.push(format!("m.search_norm NOT LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for from in &q.from {
            args.push(Value::Text(like_contains(from)));
            wheres.push(format!(
                "(LOWER(m.from_addr) LIKE ?{n} ESCAPE '\\' OR LOWER(COALESCE(m.from_name, '')) LIKE ?{n} ESCAPE '\\')",
                n = args.len()
            ));
        }

        for ex_from in &q.exclude_from {
            args.push(Value::Text(like_contains(ex_from)));
            wheres.push(format!(
                "LOWER(m.from_addr) NOT LIKE ?{} ESCAPE '\\'",
                args.len()
            ));
        }

        for to in &q.to {
            args.push(Value::Text(like_contains(to)));
            wheres.push(format!("LOWER(m.to_addrs) LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for cc in &q.cc {
            args.push(Value::Text(like_contains(cc)));
            wheres.push(format!("LOWER(m.cc_addrs) LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for subj in &q.subject {
            args.push(Value::Text(like_contains(subj)));
            wheres.push(format!("LOWER(m.subject) LIKE ?{} ESCAPE '\\'", args.len()));
        }

        if let Some(has_att) = q.has_attachment {
            args.push(Value::Integer(i64::from(has_att)));
            wheres.push(format!("m.has_attachment = ?{}", args.len()));
        }

        if let Some(is_unread) = q.is_unread {
            args.push(Value::Integer(i64::from(!is_unread)));
            wheres.push(format!("m.is_read = ?{}", args.len()));
        }

        if let Some(is_starred) = q.is_starred {
            args.push(Value::Integer(i64::from(is_starred)));
            wheres.push(format!("m.is_starred = ?{}", args.len()));
        }

        if let Some(ref after) = q.after
            && let Some(ts) = iso_date_start_ts(after)
        {
            args.push(Value::Integer(ts));
            wheres.push(format!("m.date_ts >= ?{}", args.len()));
        }

        if let Some(ref before) = q.before
            && let Some(ts) = iso_date_end_ts(before)
        {
            args.push(Value::Integer(ts));
            wheres.push(format!("m.date_ts <= ?{}", args.len()));
        }

        let where_clause = if wheres.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", wheres.join(" AND "))
        };
        (joins, where_clause, args)
    }

    pub fn search_messages(
        &self,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<MessageHeader>, StorageError> {
        self.search_messages_page(raw_query, None, None, limit, 0)
            .map(|(rows, _)| rows)
    }

    pub fn search_messages_for_accounts(
        &self,
        raw_query: &str,
        allowed_accounts: &[String],
        limit: usize,
    ) -> Result<Vec<MessageHeader>, StorageError> {
        if allowed_accounts.is_empty() {
            return self.search_messages(raw_query, limit);
        }
        let select_cols = "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256, m.sync_state, m.sender_auth
             FROM messages m";
        let (joins, where_clause, mut args) =
            Self::build_search_filter_with_accounts(raw_query, None, Some(allowed_accounts), None);
        let limit_idx = args.len() + 1;
        args.push(Value::Integer(limit.clamp(1, 500) as i64));
        let sql = format!(
            "{select_cols}{joins}{where_clause} ORDER BY m.date_ts DESC LIMIT ?{limit_idx}"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_message_header)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn search_messages_page(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<MessageHeader>, usize), StorageError> {
        self.search_messages_page_sorted(
            raw_query,
            account_id,
            folder_id,
            MessageSortBy::DateDesc,
            limit,
            offset,
        )
    }

    pub fn search_messages_page_sorted(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        sort_by: MessageSortBy,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<MessageHeader>, usize), StorageError> {
        self.search_messages_page_filtered(
            raw_query,
            account_id,
            folder_id,
            sort_by,
            None,
            None,
            limit,
            offset,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_messages_page_filtered(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        sort_by: MessageSortBy,
        min_date_ts: Option<i64>,
        max_date_ts: Option<i64>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<MessageHeader>, usize), StorageError> {
        self.search_messages_page_scoped(
            raw_query,
            account_id,
            folder_id,
            None,
            sort_by,
            min_date_ts,
            max_date_ts,
            limit,
            offset,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_messages_page_scoped(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        folder_role: Option<&str>,
        sort_by: MessageSortBy,
        min_date_ts: Option<i64>,
        max_date_ts: Option<i64>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<MessageHeader>, usize), StorageError> {
        let select_cols = "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256, m.sync_state, m.sender_auth
             FROM messages m";
        let (joins, where_clause, mut args) =
            Self::build_search_filter(raw_query, account_id, folder_id);
        let where_clause = append_date_bounds(where_clause, &mut args, min_date_ts, max_date_ts);
        let where_clause = append_folder_role_filter(where_clause, &mut args, folder_role);

        let count_sql = format!("SELECT COUNT(*) FROM messages m{joins}{where_clause}");
        let mut count_stmt = self.conn.prepare_cached(&count_sql)?;
        let total_i64: i64 =
            count_stmt.query_row(rusqlite::params_from_iter(args.clone()), |r| r.get(0))?;
        let total = total_i64.max(0) as usize;

        let order_clause = match sort_by {
            MessageSortBy::DateDesc => "ORDER BY m.date_ts DESC, m.id DESC",
            MessageSortBy::DateAsc => "ORDER BY m.date_ts ASC, m.id ASC",
            MessageSortBy::FromAsc => {
                "ORDER BY LOWER(COALESCE(NULLIF(m.from_name, ''), m.from_addr)) ASC, m.date_ts DESC"
            }
            MessageSortBy::SubjectAsc => "ORDER BY LOWER(m.subject) ASC, m.date_ts DESC",
            MessageSortBy::SizeDesc => "ORDER BY m.size_bytes DESC, m.date_ts DESC",
        };

        args.push(Value::Integer(limit.max(1) as i64));
        let limit_idx = args.len();
        args.push(Value::Integer(offset as i64));
        let offset_idx = args.len();
        let page_sql = format!(
            "{select_cols}{joins}{where_clause} {order_clause} LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );

        let mut stmt = self.conn.prepare_cached(&page_sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((rows, total))
    }

    /// Return all matching message IDs for a search scope directly on the backend
    /// (used by "Select all N matching messages" bulk actions without shipping all IDs over IPC).
    pub fn list_matching_message_ids_filtered(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        min_date_ts: Option<i64>,
        max_date_ts: Option<i64>,
    ) -> Result<Vec<String>, StorageError> {
        self.list_matching_message_ids_scoped(
            raw_query,
            account_id,
            folder_id,
            None,
            min_date_ts,
            max_date_ts,
        )
    }

    pub fn list_matching_message_ids_scoped(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        folder_role: Option<&str>,
        min_date_ts: Option<i64>,
        max_date_ts: Option<i64>,
    ) -> Result<Vec<String>, StorageError> {
        let (joins, where_clause, mut args) =
            Self::build_search_filter(raw_query, account_id, folder_id);
        let where_clause = append_date_bounds(where_clause, &mut args, min_date_ts, max_date_ts);
        let where_clause = append_folder_role_filter(where_clause, &mut args, folder_role);
        let sql = format!("SELECT m.id FROM messages m{joins}{where_clause} ORDER BY m.date_ts DESC, m.id DESC");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Conversation Mode: aggregate matching messages by `thread_id` with full pagination,
    /// sorting, unread counts, participants list, and member message IDs.
    pub fn search_threads_page(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        sort_by: MessageSortBy,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<ThreadSummary>, usize), StorageError> {
        self.search_threads_page_filtered(
            raw_query,
            account_id,
            folder_id,
            sort_by,
            None,
            None,
            limit,
            offset,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_threads_page_filtered(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        sort_by: MessageSortBy,
        min_date_ts: Option<i64>,
        max_date_ts: Option<i64>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<ThreadSummary>, usize), StorageError> {
        self.search_threads_page_scoped(
            raw_query,
            account_id,
            folder_id,
            None,
            sort_by,
            min_date_ts,
            max_date_ts,
            limit,
            offset,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_threads_page_scoped(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        folder_role: Option<&str>,
        sort_by: MessageSortBy,
        min_date_ts: Option<i64>,
        max_date_ts: Option<i64>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<ThreadSummary>, usize), StorageError> {
        let (joins, where_clause, mut args) =
            Self::build_search_filter(raw_query, account_id, folder_id);
        let where_clause = append_date_bounds(where_clause, &mut args, min_date_ts, max_date_ts);
        let where_clause = append_folder_role_filter(where_clause, &mut args, folder_role);

        let count_sql = format!(
            "SELECT COUNT(*) FROM (SELECT 1 FROM messages m{joins}{where_clause} GROUP BY m.account_id, m.thread_id)"
        );
        let mut count_stmt = self.conn.prepare_cached(&count_sql)?;
        let total_i64: i64 =
            count_stmt.query_row(rusqlite::params_from_iter(args.clone()), |r| r.get(0))?;
        let total = total_i64.max(0) as usize;
        if total == 0 {
            return Ok((Vec::new(), 0));
        }

        let order_clause = match sort_by {
            MessageSortBy::DateDesc => "ORDER BY MAX(m.date_ts) DESC, m.thread_id DESC",
            MessageSortBy::DateAsc => "ORDER BY MAX(m.date_ts) ASC, m.thread_id ASC",
            MessageSortBy::FromAsc => {
                "ORDER BY MIN(LOWER(COALESCE(NULLIF(m.from_name, ''), m.from_addr))) ASC, MAX(m.date_ts) DESC"
            }
            MessageSortBy::SubjectAsc => "ORDER BY MIN(LOWER(m.subject)) ASC, MAX(m.date_ts) DESC",
            MessageSortBy::SizeDesc => "ORDER BY SUM(m.size_bytes) DESC, MAX(m.date_ts) DESC",
        };

        args.push(Value::Integer(limit.max(1) as i64));
        let limit_idx = args.len();
        args.push(Value::Integer(offset as i64));
        let offset_idx = args.len();

        let thread_ids_sql = format!(
            "SELECT m.account_id, m.thread_id FROM messages m{joins}{where_clause}
             GROUP BY m.account_id, m.thread_id {order_clause} LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );
        let mut id_stmt = self.conn.prepare_cached(&thread_ids_sql)?;
        let thread_keys: Vec<(String, String)> = id_stmt
            .query_map(rusqlite::params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        if thread_keys.is_empty() {
            return Ok((Vec::new(), total));
        }

        // Fetch all messages belonging to the selected page of (account_id, thread_id) pairs.
        // Grouping by (account_id, thread_id) prevents cross-account thread bleed even if two accounts
        // receive messages referencing the same external Message-ID.
        let tuple_clauses = (0..thread_keys.len())
            .map(|i| format!("(m.account_id = ?{} AND m.thread_id = ?{})", i * 2 + 1, i * 2 + 2))
            .collect::<Vec<_>>()
            .join(" OR ");
        let mut fetch_args: Vec<Value> = Vec::with_capacity(thread_keys.len() * 2 + 1);
        for (aid, tid) in &thread_keys {
            fetch_args.push(Value::Text(aid.clone()));
            fetch_args.push(Value::Text(tid.clone()));
        }
        let mut extra_filter = String::new();
        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            fetch_args.push(Value::Text(aid.to_string()));
            extra_filter.push_str(&format!(" AND m.account_id = ?{}", fetch_args.len()));
        }
        let member_sql = format!(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256, m.sync_state, m.sender_auth
             FROM messages m
             WHERE ({tuple_clauses}){extra_filter}
             ORDER BY m.date_ts ASC, m.id ASC"
        );
        let mut member_stmt = self.conn.prepare(&member_sql)?;
        let members = member_stmt
            .query_map(rusqlite::params_from_iter(fetch_args), row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;

        let mut grouped: HashMap<(String, String), Vec<MessageHeader>> = HashMap::new();
        for msg in members {
            grouped
                .entry((msg.account_id.clone(), msg.thread_id.clone()))
                .or_default()
                .push(msg);
        }

        let mut out = Vec::with_capacity(thread_keys.len());
        for (aid, tid) in thread_keys {
            let Some(mut msgs) = grouped.remove(&(aid, tid.clone())) else {
                continue;
            };
            if msgs.is_empty() {
                continue;
            }
            // If folder_id is specified and there are messages in that folder, prefer the latest
            // message in that folder as the display representative, otherwise the absolute latest.
            let latest_message = if let Some(fid) = folder_id.map(str::trim).filter(|s| !s.is_empty()) {
                msgs.iter()
                    .rev()
                    .find(|m| m.folder_id == fid)
                    .cloned()
                    .unwrap_or_else(|| msgs.last().expect("non-empty").clone())
            } else {
                msgs.last().expect("non-empty").clone()
            };
            let thread_count = msgs.len() as u32;
            let unread_count = msgs.iter().filter(|m| !m.is_read).count() as u32;
            let has_attachment = msgs.iter().any(|m| m.has_attachment);
            let any_starred = msgs.iter().any(|m| m.is_starred);
            let mut participants: Vec<String> = Vec::new();
            let mut seen_parts: Vec<String> = Vec::new();
            for m in &msgs {
                let label = m
                    .from_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(m.from_addr.as_str())
                    .to_string();
                let key = m.from_addr.trim().to_lowercase();
                if !seen_parts.contains(&key) {
                    seen_parts.push(key);
                    participants.push(label);
                }
            }
            let message_ids = msgs.drain(..).map(|m| m.id).collect();
            out.push(ThreadSummary {
                thread_id: tid,
                latest_message,
                thread_count,
                unread_count,
                participants,
                has_attachment,
                any_starred,
                message_ids,
            });
        }
        Ok((out, total))
    }

    pub fn list_thread_headers(&self, thread_id: &str) -> Result<Vec<MessageHeader>, StorageError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256, m.sync_state, m.sender_auth
             FROM messages m
             WHERE m.thread_id = ?1
             ORDER BY m.date_ts ASC, m.id ASC",
        )?;
        let rows = stmt
            .query_map(params![thread_id], row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Account-scoped thread header listing (prevents cross-account copies with the same `thread_id`
    /// from mixing into another account's conversation view).
    pub fn list_thread_headers_in_account(
        &self,
        account_id: &str,
        thread_id: &str,
    ) -> Result<Vec<MessageHeader>, StorageError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256, m.sync_state, m.sender_auth
             FROM messages m
             WHERE m.account_id = ?1 AND m.thread_id = ?2
             ORDER BY m.date_ts ASC, m.id ASC",
        )?;
        let rows = stmt
            .query_map(params![account_id, thread_id], row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Global Attachment Management Center query across all indexed messages.
    pub fn list_attachments_center(
        &self,
        query: &str,
        kind: Option<&str>,
        account_id: Option<&str>,
        sort_by: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<AttachmentCenterPage, StorageError> {
        let pdf_cond = "(LOWER(a.content_type) LIKE '%pdf%' OR LOWER(a.filename) LIKE '%.pdf')";
        let doc_cond = "(LOWER(a.filename) LIKE '%.doc' OR LOWER(a.filename) LIKE '%.docx' OR LOWER(a.filename) LIKE '%.odt' OR LOWER(a.filename) LIKE '%.rtf' OR LOWER(a.filename) LIKE '%.txt' OR LOWER(a.filename) LIKE '%.md' OR LOWER(a.filename) LIKE '%.ppt' OR LOWER(a.filename) LIKE '%.pptx' OR LOWER(a.content_type) LIKE '%word%' OR LOWER(a.content_type) LIKE '%presentation%')";
        let sheet_cond = "(LOWER(a.filename) LIKE '%.xls' OR LOWER(a.filename) LIKE '%.xlsx' OR LOWER(a.filename) LIKE '%.csv' OR LOWER(a.filename) LIKE '%.ods' OR LOWER(a.content_type) LIKE '%excel%' OR LOWER(a.content_type) LIKE '%spreadsheet%')";
        let image_cond = "(LOWER(a.content_type) LIKE 'image/%' OR LOWER(a.filename) LIKE '%.png' OR LOWER(a.filename) LIKE '%.jpg' OR LOWER(a.filename) LIKE '%.jpeg' OR LOWER(a.filename) LIKE '%.gif' OR LOWER(a.filename) LIKE '%.webp' OR LOWER(a.filename) LIKE '%.bmp')";
        let archive_cond = "(LOWER(a.filename) LIKE '%.zip' OR LOWER(a.filename) LIKE '%.rar' OR LOWER(a.filename) LIKE '%.7z' OR LOWER(a.filename) LIKE '%.tar' OR LOWER(a.filename) LIKE '%.gz' OR LOWER(a.filename) LIKE '%.tgz' OR LOWER(a.content_type) LIKE '%zip%' OR LOWER(a.content_type) LIKE '%compressed%')";

        let mut wheres: Vec<String> = vec![
            // Exclude inline body/signature images regardless of size while keeping regular attachments.
            format!(
                "a.is_inline = 0 AND (a.content_id IS NULL OR TRIM(a.content_id) = '' OR NOT {image_cond})"
            ),
        ];
        let mut args: Vec<Value> = Vec::new();

        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(aid.to_string()));
            wheres.push(format!("m.account_id = ?{}", args.len()));
        }

        let trimmed_q = query.trim();
        if !trimmed_q.is_empty() {
            let pat = like_contains(trimmed_q);
            args.push(Value::Text(pat));
            let n = args.len();
            wheres.push(format!(
                "(LOWER(a.filename) LIKE ?{n} ESCAPE '\\' OR LOWER(m.subject) LIKE ?{n} ESCAPE '\\' OR LOWER(m.from_addr) LIKE ?{n} ESCAPE '\\' OR LOWER(COALESCE(m.from_name, '')) LIKE ?{n} ESCAPE '\\')"
            ));
        }

        match kind.map(str::trim).unwrap_or("all") {
            "pdf" => wheres.push(pdf_cond.to_string()),
            "doc" => wheres.push(doc_cond.to_string()),
            "sheet" => wheres.push(sheet_cond.to_string()),
            "image" => wheres.push(image_cond.to_string()),
            "archive" => wheres.push(archive_cond.to_string()),
            "other" => wheres.push(format!(
                "NOT ({pdf_cond} OR {doc_cond} OR {sheet_cond} OR {image_cond} OR {archive_cond})"
            )),
            _ => {}
        }

        let where_clause = format!(" WHERE {}", wheres.join(" AND "));
        let count_sql = format!(
            "SELECT COUNT(*) FROM attachments a INNER JOIN messages m ON m.id = a.message_id{where_clause}"
        );
        let mut count_stmt = self.conn.prepare_cached(&count_sql)?;
        let total_i64: i64 =
            count_stmt.query_row(rusqlite::params_from_iter(args.clone()), |r| r.get(0))?;
        let total = total_i64.max(0) as usize;

        let order_clause = match sort_by.map(str::trim).unwrap_or("date_desc") {
            "date_asc" => "ORDER BY m.date_ts ASC, a.id ASC",
            "size_desc" => "ORDER BY a.size_bytes DESC, m.date_ts DESC",
            "size_asc" => "ORDER BY a.size_bytes ASC, m.date_ts DESC",
            "name_asc" => "ORDER BY LOWER(a.filename) ASC, m.date_ts DESC",
            _ => "ORDER BY m.date_ts DESC, a.id DESC",
        };

        args.push(Value::Integer(limit.max(1) as i64));
        let limit_idx = args.len();
        args.push(Value::Integer(offset as i64));
        let offset_idx = args.len();

        let sql = format!(
            "SELECT a.id, a.message_id, m.account_id, m.folder_id, a.filename, a.content_type,
                    a.size_bytes, a.content_id, a.part_index, m.subject, m.from_name, m.from_addr, m.date_ts
             FROM attachments a
             INNER JOIN messages m ON m.id = a.message_id
             {where_clause}
             {order_clause}
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let items = stmt
            .query_map(rusqlite::params_from_iter(args), |r| {
                Ok(AttachmentCenterItem {
                    id: r.get(0)?,
                    message_id: r.get(1)?,
                    account_id: r.get(2)?,
                    folder_id: r.get(3)?,
                    filename: r.get(4)?,
                    content_type: r.get(5)?,
                    size_bytes: r.get::<_, i64>(6)?.max(0) as u64,
                    content_id: r.get(7)?,
                    part_index: r.get::<_, i64>(8)?.max(0) as usize,
                    subject: r.get(9)?,
                    from_name: r.get(10)?,
                    from_addr: r.get(11)?,
                    date_ts: r.get(12)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let has_more = offset.saturating_add(items.len()) < total;
        Ok(AttachmentCenterPage {
            items,
            total,
            offset,
            has_more,
        })
    }

    pub fn list_attachments(&self, message_id: &str) -> Result<Vec<AttachmentMeta>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached, is_inline
             FROM attachments WHERE message_id = ?1 ORDER BY part_index ASC",
        )?;
        let rows = stmt.query_map(params![message_id], |r| {
            Ok(AttachmentMeta {
                id: r.get(0)?,
                message_id: r.get(1)?,
                filename: r.get(2)?,
                content_type: r.get(3)?,
                size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                content_id: r.get(5)?,
                part_index: r.get::<_, i64>(6)?.max(0) as usize,
                imap_section: r.get(7)?,
                is_cached: r.get::<_, i32>(8)? != 0,
                is_inline: r.get::<_, i32>(9)? != 0,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_attachment_meta(
        &self,
        message_id: &str,
        part_index: usize,
    ) -> Result<Option<AttachmentMeta>, StorageError> {
        self.conn
            .query_row(
                "SELECT id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached, is_inline
                 FROM attachments WHERE message_id = ?1 AND part_index = ?2",
                params![message_id, part_index as i64],
                |r| {
                    Ok(AttachmentMeta {
                        id: r.get(0)?,
                        message_id: r.get(1)?,
                        filename: r.get(2)?,
                        content_type: r.get(3)?,
                        size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                        content_id: r.get(5)?,
                        part_index: r.get::<_, i64>(6)?.max(0) as usize,
                        imap_section: r.get(7)?,
                        is_cached: r.get::<_, i32>(8)? != 0,
                        is_inline: r.get::<_, i32>(9)? != 0,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn upgrade_message_to_body_only(
        &self,
        message_id: &str,
        text_body: &str,
        html_body: Option<&str>,
        snippet: &str,
        attachments: Option<&[AttachmentMeta]>,
    ) -> Result<(), StorageError> {
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let op = (|| -> Result<(), StorageError> {
            let meta: Option<(i64, String, Option<String>, String, String, String)> = self
                .conn
                .query_row(
                    "SELECT rowid, subject, from_name, from_addr, to_addrs, cc_addrs FROM messages WHERE id = ?1",
                    params![message_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?;
            let Some((msg_rowid, subject, from_name, from_addr, to_addrs, cc_addrs)) = meta else {
                return Ok(());
            };
            let mut updated_has_attachment: Option<bool> = None;
            if let Some(atts) = attachments {
                updated_has_attachment = Some(
                    atts.iter().any(|a| {
                        !a.is_hidden_inline(html_body, rustyfox_core::model::MessageSyncState::BodyOnly)
                    }),
                );
                self.conn
                    .prepare_cached("DELETE FROM attachments WHERE message_id = ?1")?
                    .execute(params![message_id])?;
                if !atts.is_empty() {
                    let mut ins_att = self.conn.prepare_cached(
                        "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached, is_inline)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    )?;
                    for att in atts {
                        ins_att.execute(params![
                            att.id,
                            message_id,
                            att.filename,
                            att.content_type,
                            att.size_bytes as i64,
                            att.content_id,
                            att.part_index as i64,
                            att.imap_section,
                            i32::from(att.is_cached),
                            i32::from(att.is_inline),
                        ])?;
                    }
                }
            }
            let att_names: String = self
                .list_attachments(message_id)?
                .into_iter()
                .filter(|a| !a.is_inline)
                .map(|a| a.filename)
                .collect::<Vec<_>>()
                .join(" ");
            let search_norm = format!(
                "{}\n{}\n{}\n{}\n{}\n{}\n{}",
                subject,
                from_name.as_deref().unwrap_or(""),
                from_addr,
                to_addrs,
                cc_addrs,
                text_body,
                att_names
            )
            .to_lowercase();
            if let Some(has_att) = updated_has_attachment {
                self.conn.execute(
                    "UPDATE messages SET sync_state = 'body_only', snippet = ?1, search_norm = ?2, has_attachment = ?3 WHERE id = ?4",
                    params![snippet, search_norm, i32::from(has_att), message_id],
                )?;
            } else {
                self.conn.execute(
                    "UPDATE messages SET sync_state = 'body_only', snippet = ?1, search_norm = ?2 WHERE id = ?3",
                    params![snippet, search_norm, message_id],
                )?;
            }
            self.conn.execute(
                "INSERT OR REPLACE INTO message_bodies (message_id, text_body, html_body) VALUES (?1, ?2, ?3)",
                params![message_id, text_body, html_body],
            )?;
            let from_combined = match &from_name {
                Some(n) if !n.is_empty() => format!("{n} {from_addr}"),
                _ => from_addr,
            };
            self.conn
                .prepare_cached("DELETE FROM messages_fts WHERE rowid = ?1")?
                .execute(params![msg_rowid])?;
            self.conn.prepare_cached(
                "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![msg_rowid, message_id, subject, from_combined, to_addrs, text_body, att_names])?;
            Ok(())
        })();
        match op {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(())
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    pub fn upgrade_message_to_full(
        &self,
        message_id: &str,
        detail: &MessageDetail,
    ) -> Result<(), StorageError> {
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let op = (|| -> Result<(), StorageError> {
            let msg_rowid: Option<i64> = self
                .conn
                .query_row(
                    "SELECT rowid FROM messages WHERE id = ?1",
                    params![message_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(msg_rowid) = msg_rowid else {
                return Ok(());
            };
            let h = &detail.header;
            let att_names: String = detail
                .attachments
                .iter()
                .filter(|a| !a.is_inline)
                .map(|a| a.filename.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let search_norm = format!(
                "{}\n{}\n{}\n{}\n{}\n{}\n{}",
                h.subject,
                h.from_name.as_deref().unwrap_or(""),
                h.from_addr,
                h.to_addrs,
                h.cc_addrs,
                detail.text_body,
                att_names
            )
            .to_lowercase();
            let (norm_raw, subject_is_reply) = parse_subject_threading(&h.subject);
            let norm_subject = norm_raw.to_lowercase();
            self.conn.execute(
                "UPDATE messages SET
                    subject = ?1,
                    from_name = ?2,
                    from_addr = ?3,
                    to_addrs = ?4,
                    cc_addrs = ?5,
                    snippet = ?6,
                    has_attachment = ?7,
                    size_bytes = ?8,
                    eml_rel_path = ?9,
                    content_sha256 = ?10,
                    sync_state = 'full',
                    search_norm = ?11,
                    norm_subject = ?12,
                    subject_is_reply = ?13,
                    sender_auth = ?14
                 WHERE id = ?15",
                params![
                    h.subject,
                    h.from_name,
                    h.from_addr,
                    h.to_addrs,
                    h.cc_addrs,
                    h.snippet,
                    i32::from(h.has_attachment),
                    h.size_bytes as i64,
                    h.eml_rel_path,
                    h.content_sha256,
                    search_norm,
                    norm_subject,
                    i32::from(subject_is_reply),
                    sender_auth_to_str(h.sender_auth),
                    message_id,
                ],
            )?;
            self.conn.execute(
                "INSERT OR REPLACE INTO message_bodies (message_id, text_body, html_body) VALUES (?1, ?2, ?3)",
                params![message_id, detail.text_body, detail.html_body],
            )?;
            self.conn
                .prepare_cached("DELETE FROM attachments WHERE message_id = ?1")?
                .execute(params![message_id])?;
            if !detail.attachments.is_empty() {
                let mut ins_att = self.conn.prepare_cached(
                    "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached, is_inline)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9)",
                )?;
                for att in &detail.attachments {
                    ins_att.execute(params![
                        att.id,
                        message_id,
                        att.filename,
                        att.content_type,
                        att.size_bytes as i64,
                        att.content_id,
                        att.part_index as i64,
                        att.imap_section,
                        i32::from(att.is_inline),
                    ])?;
                }
            }
            let from_combined = match &h.from_name {
                Some(n) if !n.is_empty() => format!("{n} {}", h.from_addr),
                _ => h.from_addr.clone(),
            };
            self.conn
                .prepare_cached("DELETE FROM messages_fts WHERE rowid = ?1")?
                .execute(params![msg_rowid])?;
            self.conn.prepare_cached(
                "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                msg_rowid,
                message_id,
                h.subject,
                from_combined,
                h.to_addrs,
                detail.text_body,
                att_names
            ])?;
            Ok(())
        })();
        match op {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(())
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    pub fn prune_expired_local_messages(
        &self,
        account_id: &str,
        cutoff_ts: i64,
        policy: RetentionPolicy,
    ) -> Result<Vec<String>, StorageError> {
        self.prune_expired_local_messages_in_folders(account_id, None, cutoff_ts, policy)
    }

    /// Prune expired messages restricted to `only_folder_ids` when supplied, so failed or
    /// excluded folders are never pruned after a partial sync.
    pub fn prune_expired_local_messages_in_folders(
        &self,
        account_id: &str,
        only_folder_ids: Option<&[String]>,
        cutoff_ts: i64,
        policy: RetentionPolicy,
    ) -> Result<Vec<String>, StorageError> {
        if policy == RetentionPolicy::KeepLocal || cutoff_ts <= 0 {
            return Ok(Vec::new());
        }
        if matches!(only_folder_ids, Some([])) {
            return Ok(Vec::new());
        }
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let op = (|| -> Result<Vec<String>, StorageError> {
            struct PruneCandidate {
                rowid: i64,
                id: String,
                eml_rel: String,
                subject: String,
                from_name: Option<String>,
                from_addr: String,
                to_addrs: String,
                cc_addrs: String,
            }
            let candidates: Vec<PruneCandidate> = {
                let mut sql = String::from(
                    "SELECT m.rowid, m.id, m.eml_rel_path, m.subject, m.from_name, m.from_addr, m.to_addrs, m.cc_addrs
                     FROM messages m
                     JOIN folders f ON f.id = m.folder_id
                     WHERE m.account_id = ?1
                       AND m.date_ts > 0
                       AND m.date_ts < ?2
                       AND m.is_starred = 0
                       AND m.manually_fetched = 0
                       AND m.imap_uid IS NOT NULL
                       AND f.role NOT IN ('sent', 'drafts')
                       AND NOT EXISTS (SELECT 1 FROM message_labels ml WHERE ml.message_id = m.id)
                       AND NOT EXISTS (
                           SELECT 1 FROM imap_pending_ops p
                           WHERE p.account_id = m.account_id
                             AND p.src_folder_imap = f.imap_name
                             AND p.uid = m.imap_uid
                       )",
                );
                let mut bind: Vec<rusqlite::types::Value> = vec![
                    rusqlite::types::Value::Text(account_id.to_string()),
                    rusqlite::types::Value::Integer(cutoff_ts),
                ];
                if let Some(fids) = only_folder_ids {
                    sql.push_str(" AND m.folder_id IN (");
                    for (idx, fid) in fids.iter().enumerate() {
                        if idx > 0 {
                            sql.push_str(", ");
                        }
                        bind.push(rusqlite::types::Value::Text(fid.clone()));
                        sql.push_str(&format!("?{}", bind.len()));
                    }
                    sql.push(')');
                }
                let mut stmt = self.conn.prepare(&sql)?;
                let rows = stmt.query_map(rusqlite::params_from_iter(bind.iter()), |r| {
                    Ok(PruneCandidate {
                        rowid: r.get(0)?,
                        id: r.get(1)?,
                        eml_rel: r.get(2)?,
                        subject: r.get(3)?,
                        from_name: r.get(4)?,
                        from_addr: r.get(5)?,
                        to_addrs: r.get(6)?,
                        cc_addrs: r.get(7)?,
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            let mut emls_to_unlink = Vec::new();
            match policy {
                RetentionPolicy::KeepLocal => {}
                RetentionPolicy::PruneToHeaders => {
                    for PruneCandidate {
                        rowid,
                        id,
                        eml_rel,
                        subject,
                        from_name,
                        from_addr,
                        to_addrs,
                        cc_addrs,
                    } in candidates
                    {
                        if !eml_rel.is_empty() {
                            emls_to_unlink.push(eml_rel);
                        }
                        let search_norm = format!(
                            "{}\n{}\n{}\n{}\n{}",
                            subject,
                            from_name.as_deref().unwrap_or(""),
                            from_addr,
                            to_addrs,
                            cc_addrs
                        )
                        .to_lowercase();
                        self.conn.execute(
                            "UPDATE messages
                             SET sync_state = 'headers_only', eml_rel_path = '', content_sha256 = '', snippet = '', search_norm = ?1
                             WHERE id = ?2",
                            params![search_norm, id],
                        )?;
                        self.conn.execute("DELETE FROM message_bodies WHERE message_id = ?1", params![id])?;
                        self.conn.execute("UPDATE attachments SET is_cached = 0 WHERE message_id = ?1", params![id])?;
                        let from_combined = match &from_name {
                            Some(n) if !n.is_empty() => format!("{n} {from_addr}"),
                            _ => from_addr,
                        };
                        self.conn.execute("DELETE FROM messages_fts WHERE rowid = ?1", params![rowid])?;
                        self.conn.execute(
                            "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names)
                             VALUES (?1, ?2, ?3, ?4, ?5, '', '')",
                            params![rowid, id, subject, from_combined, to_addrs],
                        )?;
                    }
                }
                RetentionPolicy::PruneLocal => {
                    for cand in candidates {
                        if let Some((_, rel)) = self.delete_message_db_only(&cand.id)?
                            && !rel.is_empty()
                        {
                            emls_to_unlink.push(rel);
                        }
                    }
                }
            }
            Ok(emls_to_unlink)
        })();
        match op {
            Ok(emls) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(emls)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    pub fn get_oldest_folder_date_and_uid(&self, folder_id: &str) -> Result<(Option<i64>, Option<u32>), StorageError> {
        self.conn
            .query_row(
                "SELECT MIN(CASE WHEN date_ts > 0 THEN date_ts ELSE NULL END), MIN(imap_uid)
                 FROM messages WHERE folder_id = ?1 AND imap_uid IS NOT NULL",
                params![folder_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(Into::into)
    }

    pub fn get_thread_messages(&self, thread_id: &str) -> Result<Vec<MessageDetail>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM messages WHERE thread_id = ?1 ORDER BY date_ts ASC",
        )?;
        let ids: Vec<String> = stmt
            .query_map(params![thread_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(detail) = self.get_message_detail(&id)? {
                out.push(detail);
            }
        }
        Ok(out)
    }

    pub fn get_thread_messages_in_account(
        &self,
        account_id: &str,
        thread_id: &str,
    ) -> Result<Vec<MessageDetail>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM messages WHERE account_id = ?1 AND thread_id = ?2 ORDER BY date_ts ASC",
        )?;
        let ids: Vec<String> = stmt
            .query_map(params![account_id, thread_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(detail) = self.get_message_detail(&id)? {
                out.push(detail);
            }
        }
        Ok(out)
    }

    /// Delete a message row + FTS5 entry inside an existing or standalone DB transaction
    /// without touching disk, returning `(folder_id, eml_rel_path)` so callers unlink `.eml`
    /// only after the transaction commits.
    pub fn delete_message_db_only(
        &self,
        message_id: &str,
    ) -> Result<Option<(String, String)>, StorageError> {
        let target: Option<(i64, String, String)> = self
            .conn
            .prepare_cached("SELECT rowid, folder_id, eml_rel_path FROM messages WHERE id = ?1")?
            .query_row(params![message_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((msg_rowid, folder_id, eml_rel_path)) = target else {
            return Ok(None);
        };
        self.conn
            .prepare_cached("DELETE FROM messages_fts WHERE rowid = ?1")?
            .execute(params![msg_rowid])?;
        let n = self
            .conn
            .prepare_cached("DELETE FROM messages WHERE rowid = ?1")?
            .execute(params![msg_rowid])?;
        if n > 0 {
            Ok(Some((folder_id, eml_rel_path)))
        } else {
            Ok(None)
        }
    }

    pub fn delete_message_permanently(&self, message_id: &str) -> Result<bool, StorageError> {
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let op = self.delete_message_db_only(message_id);
        match op {
            Ok(Some((folder_id, eml_rel_path))) => {
                if own_tx {
                    self.commit_tx()?;
                }
                // Unlink SSOT .eml on disk ONLY after commit succeeds so rollbacks never lose files.
                if !eml_rel_path.is_empty()
                    && let Some(eml_store) = self.eml_store()
                {
                    let _ = eml_store.delete_eml(&eml_rel_path);
                }
                if own_tx {
                    self.refresh_folder_unread_count(&folder_id)?;
                }
                Ok(true)
            }
            Ok(None) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(false)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }
}
