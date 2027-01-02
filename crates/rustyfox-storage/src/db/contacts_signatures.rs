use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{OptionalExtension, params, types::Value};
use rustyfox_core::{
    model::{Contact, ContactSuggestion, Signature},
    vcard::ParsedVcardContact,
};

use super::{StorageError, StorageStore, extract_email_pairs, like_contains};

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct ContactMergeStats {
    pub added: usize,
    pub merged: usize,
    pub skipped: usize,
}

impl StorageStore {
    pub fn get_account_signature(&self, account_id: &str) -> Result<String, StorageError> {
        let sig: Option<String> = self
            .conn
            .query_row(
                "SELECT signature_text FROM account_signatures WHERE account_id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(sig.unwrap_or_default())
    }

    pub fn set_account_signature(
        &self,
        account_id: &str,
        signature_text: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO account_signatures (account_id, signature_text, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET
                signature_text = excluded.signature_text,
                updated_at = excluded.updated_at",
            params![account_id, signature_text, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub fn list_account_signatures(&self) -> Result<HashMap<String, String>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT account_id, signature_text FROM account_signatures")?;
        let mut map = HashMap::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            map.insert(r.get::<_, String>(0)?, r.get::<_, String>(1)?);
        }
        Ok(map)
    }

    pub fn list_signatures(&self) -> Result<Vec<Signature>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, account_id, html_body, text_body, is_default_new, is_default_reply, include_separator, updated_at
             FROM signatures
             ORDER BY is_default_new DESC, is_default_reply DESC, updated_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Signature {
                id: r.get(0)?,
                name: r.get(1)?,
                account_id: r.get(2)?,
                html_body: r.get(3)?,
                text_body: r.get(4)?,
                is_default_new: r.get::<_, i32>(5)? != 0,
                is_default_reply: r.get::<_, i32>(6)? != 0,
                include_separator: r.get::<_, i32>(7)? != 0,
                updated_at: r.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_signature(&self, id: &str) -> Result<Option<Signature>, StorageError> {
        self.conn
            .query_row(
                "SELECT id, name, account_id, html_body, text_body, is_default_new, is_default_reply, include_separator, updated_at
                 FROM signatures WHERE id = ?1",
                params![id],
                |r| {
                    Ok(Signature {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        account_id: r.get(2)?,
                        html_body: r.get(3)?,
                        text_body: r.get(4)?,
                        is_default_new: r.get::<_, i32>(5)? != 0,
                        is_default_reply: r.get::<_, i32>(6)? != 0,
                        include_separator: r.get::<_, i32>(7)? != 0,
                        updated_at: r.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn upsert_signature(&self, sig: &Signature) -> Result<Signature, StorageError> {
        let mut saved = sig.clone();
        if saved.id.trim().is_empty() {
            saved.id = format!("sig_{}", uuid::Uuid::new_v4().simple());
        }
        saved.name = saved.name.trim().to_string();
        if saved.name.is_empty() {
            saved.name = "未命名签名".to_string();
        }
        saved.account_id = saved
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        saved.updated_at = Utc::now().timestamp();

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            if saved.is_default_new {
                if let Some(ref aid) = saved.account_id {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_new = 0 WHERE account_id = ?1 AND id != ?2",
                        params![aid, saved.id],
                    )?;
                } else {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_new = 0 WHERE account_id IS NULL AND id != ?1",
                        params![saved.id],
                    )?;
                }
            }
            if saved.is_default_reply {
                if let Some(ref aid) = saved.account_id {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_reply = 0 WHERE account_id = ?1 AND id != ?2",
                        params![aid, saved.id],
                    )?;
                } else {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_reply = 0 WHERE account_id IS NULL AND id != ?1",
                        params![saved.id],
                    )?;
                }
            }
            self.conn.execute(
                "INSERT INTO signatures (
                    id, name, account_id, html_body, text_body, is_default_new, is_default_reply, include_separator, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    account_id = excluded.account_id,
                    html_body = excluded.html_body,
                    text_body = excluded.text_body,
                    is_default_new = excluded.is_default_new,
                    is_default_reply = excluded.is_default_reply,
                    include_separator = excluded.include_separator,
                    updated_at = excluded.updated_at",
                params![
                    saved.id,
                    saved.name,
                    saved.account_id,
                    saved.html_body,
                    saved.text_body,
                    i32::from(saved.is_default_new),
                    i32::from(saved.is_default_reply),
                    i32::from(saved.include_separator),
                    saved.updated_at,
                ],
            )?;
            Ok(())
        })();
        match op {
            Ok(()) => {
                self.commit_tx()?;
                Ok(saved)
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn delete_signature(&self, id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM signatures WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    pub fn set_default_signature(
        &self,
        account_id: Option<&str>,
        kind: &str,
        signature_id: Option<&str>,
    ) -> Result<(), StorageError> {
        let col = match kind {
            "new" => "is_default_new",
            "reply" => "is_default_reply",
            _ => {
                return Err(StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsupported signature default kind: {kind}"),
                )));
            }
        };
        let clean_acct = account_id.map(str::trim).filter(|s| !s.is_empty());
        let clean_sig = signature_id.map(str::trim).filter(|s| !s.is_empty());

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            if let Some(aid) = clean_acct {
                self.conn.execute(
                    &format!("UPDATE signatures SET {col} = 0 WHERE account_id = ?1"),
                    params![aid],
                )?;
            } else {
                self.conn.execute(
                    &format!("UPDATE signatures SET {col} = 0 WHERE account_id IS NULL"),
                    [],
                )?;
            }
            if let Some(sid) = clean_sig {
                if let Some(aid) = clean_acct {
                    self.conn.execute(
                        &format!(
                            "UPDATE signatures SET {col} = 1, updated_at = ?1
                             WHERE id = ?2 AND account_id = ?3"
                        ),
                        params![Utc::now().timestamp(), sid, aid],
                    )?;
                } else {
                    self.conn.execute(
                        &format!(
                            "UPDATE signatures SET {col} = 1, updated_at = ?1
                             WHERE id = ?2 AND account_id IS NULL"
                        ),
                        params![Utc::now().timestamp(), sid],
                    )?;
                }
            }
            Ok(())
        })();
        match op {
            Ok(()) => self.commit_tx(),
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn list_contacts(
        &self,
        query: Option<&str>,
        group_name: Option<&str>,
    ) -> Result<Vec<Contact>, StorageError> {
        let mut wheres: Vec<String> = Vec::new();
        let mut args: Vec<Value> = Vec::new();

        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(like_contains(q)));
            let n = args.len();
            wheres.push(format!(
                "(LOWER(display_name) LIKE ?{n} ESCAPE '\\' OR LOWER(email) LIKE ?{n} ESCAPE '\\' OR LOWER(group_name) LIKE ?{n} ESCAPE '\\' OR LOWER(notes) LIKE ?{n} ESCAPE '\\')"
            ));
        }
        if let Some(g) = group_name.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(g.to_string()));
            wheres.push(format!("group_name = ?{}", args.len()));
        }

        let where_sql = if wheres.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", wheres.join(" AND "))
        };
        let sql = format!(
            "SELECT id, display_name, email, group_name, notes, frequency, last_used_at, created_at
             FROM contacts{where_sql}
             ORDER BY frequency DESC, last_used_at DESC, LOWER(display_name) ASC, email ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok(Contact {
                id: r.get(0)?,
                display_name: r.get(1)?,
                email: r.get(2)?,
                group_name: r.get(3)?,
                notes: r.get(4)?,
                frequency: r.get::<_, i64>(5)?.max(0) as u32,
                last_used_at: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_contact(&self, contact: &Contact) -> Result<Contact, StorageError> {
        let clean_email = contact.email.trim().to_lowercase();
        if !clean_email.contains('@') || clean_email.contains(char::is_whitespace) {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid contact email: {}", contact.email),
            )));
        }
        let now = Utc::now().timestamp();
        let req_id = contact.id.trim();
        let id_exists = if !req_id.is_empty() {
            self.conn
                .query_row(
                    "SELECT id FROM contacts WHERE id = ?1",
                    params![req_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .is_some()
        } else {
            false
        };
        let existing_email_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM contacts WHERE LOWER(email) = LOWER(?1)",
                params![clean_email],
                |r| r.get(0),
            )
            .optional()?;
        let id = if !req_id.is_empty() {
            req_id.to_string()
        } else if let Some(ref eid) = existing_email_id {
            eid.clone()
        } else {
            format!("cnt_{}", uuid::Uuid::new_v4().simple())
        };
        let display_name = if contact.display_name.trim().is_empty() {
            clean_email
                .split('@')
                .next()
                .unwrap_or(&clean_email)
                .to_string()
        } else {
            contact.display_name.trim().to_string()
        };
        let group_name = contact.group_name.trim().to_string();
        let notes = contact.notes.trim().to_string();

        if id_exists {
            if let Some(conflict_id) = existing_email_id.filter(|eid| eid != &id) {
                self.conn
                    .execute("DELETE FROM contacts WHERE id = ?1", params![conflict_id])?;
            }
            self.conn.execute(
                "UPDATE contacts
                 SET display_name = ?1, email = ?2, group_name = ?3, notes = ?4
                 WHERE id = ?5",
                params![display_name, clean_email, group_name, notes, id],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(email) DO UPDATE SET
                    display_name = excluded.display_name,
                    group_name = excluded.group_name,
                    notes = excluded.notes",
                params![
                    id,
                    display_name,
                    clean_email,
                    group_name,
                    notes,
                    i64::from(contact.frequency),
                    contact.last_used_at,
                    if contact.created_at > 0 { contact.created_at } else { now },
                ],
            )?;
        }
        self.conn
            .query_row(
                "SELECT id, display_name, email, group_name, notes, frequency, last_used_at, created_at
                 FROM contacts WHERE email = ?1",
                params![clean_email],
                |r| {
                    Ok(Contact {
                        id: r.get(0)?,
                        display_name: r.get(1)?,
                        email: r.get(2)?,
                        group_name: r.get(3)?,
                        notes: r.get(4)?,
                        frequency: r.get::<_, i64>(5)?.max(0) as u32,
                        last_used_at: r.get(6)?,
                        created_at: r.get(7)?,
                    })
                },
            )
            .map_err(Into::into)
    }

    pub fn delete_contact(&self, id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM contacts WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    pub fn import_contacts_batch(
        &self,
        entries: &[ParsedVcardContact],
    ) -> Result<(usize, usize), StorageError> {
        let now = Utc::now().timestamp();
        let mut imported = 0usize;
        let mut updated = 0usize;
        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            for entry in entries {
                let clean_email = entry.email.trim().to_lowercase();
                if !clean_email.contains('@') || clean_email.contains(char::is_whitespace) {
                    continue;
                }
                let existed: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT id FROM contacts WHERE email = ?1",
                        params![clean_email],
                        |r| r.get(0),
                    )
                    .optional()?;
                let display = if entry.display_name.trim().is_empty() {
                    clean_email
                        .split('@')
                        .next()
                        .unwrap_or(&clean_email)
                        .to_string()
                } else {
                    entry.display_name.trim().to_string()
                };
                if existed.is_some() {
                    self.conn.execute(
                        "UPDATE contacts SET
                            display_name = CASE WHEN TRIM(?1) != '' THEN ?1 ELSE display_name END,
                            group_name = CASE WHEN TRIM(?2) != '' THEN ?2 ELSE group_name END,
                            notes = CASE WHEN TRIM(?3) != '' THEN ?3 ELSE notes END
                         WHERE email = ?4",
                        params![display, entry.group_name.trim(), entry.notes.trim(), clean_email],
                    )?;
                    updated += 1;
                } else {
                    let id = format!("cnt_{}", uuid::Uuid::new_v4().simple());
                    self.conn.execute(
                        "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                        params![id, display, clean_email, entry.group_name.trim(), entry.notes.trim(), now],
                    )?;
                    imported += 1;
                }
            }
            Ok(())
        })();
        match op {
            Ok(()) => {
                self.commit_tx()?;
                Ok((imported, updated))
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    /// Merge imported contacts from external email clients without overwriting any field that
    /// the user has already populated or edited in RustyFox.
    pub fn merge_imported_contacts(
        &self,
        entries: &[ParsedVcardContact],
    ) -> Result<ContactMergeStats, StorageError> {
        // First deduplicate and merge incoming entries by normalized email so multiple source
        // address books (e.g. abook.sqlite + history.sqlite) combine cleanly.
        let mut deduped: Vec<(String, String, String, String)> = Vec::new();
        let mut idx_by_email: HashMap<String, usize> = HashMap::new();
        for entry in entries {
            let clean_email = entry.email.trim().to_lowercase();
            if !clean_email.contains('@') || clean_email.contains(char::is_whitespace) {
                continue;
            }
            let local_part = clean_email.split('@').next().unwrap_or(&clean_email);
            let inc_name = entry.display_name.trim().to_string();
            let inc_group = entry.group_name.trim().to_string();
            let inc_notes = entry.notes.trim().to_string();
            if let Some(&idx) = idx_by_email.get(&clean_email) {
                let (_, cur_name, cur_group, cur_notes) = &mut deduped[idx];
                if (cur_name.is_empty() || cur_name.eq_ignore_ascii_case(local_part))
                    && !inc_name.is_empty()
                    && !inc_name.eq_ignore_ascii_case(local_part)
                {
                    *cur_name = inc_name;
                }
                if cur_group.is_empty() && !inc_group.is_empty() {
                    *cur_group = inc_group;
                }
                if cur_notes.is_empty() && !inc_notes.is_empty() {
                    *cur_notes = inc_notes;
                }
            } else {
                idx_by_email.insert(clean_email.clone(), deduped.len());
                deduped.push((clean_email, inc_name, inc_group, inc_notes));
            }
        }

        let now = Utc::now().timestamp();
        let mut stats = ContactMergeStats::default();
        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            for (clean_email, inc_name, inc_group, inc_notes) in deduped {
                let local_part = clean_email.split('@').next().unwrap_or(&clean_email);
                let existing: Option<(String, String, String, String)> = self
                    .conn
                    .query_row(
                        "SELECT id, display_name, group_name, notes FROM contacts WHERE LOWER(email) = LOWER(?1) LIMIT 1",
                        params![clean_email],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                if let Some((id, cur_name, cur_group, cur_notes)) = existing {
                    let cur_name_t = cur_name.trim();
                    let cur_group_t = cur_group.trim();
                    let cur_notes_t = cur_notes.trim();

                    let next_name = if (cur_name_t.is_empty()
                        || cur_name_t.eq_ignore_ascii_case(local_part))
                        && !inc_name.is_empty()
                        && !inc_name.eq_ignore_ascii_case(local_part)
                    {
                        inc_name
                    } else {
                        cur_name.clone()
                    };
                    let next_group = if cur_group_t.is_empty() && !inc_group.is_empty() {
                        inc_group
                    } else {
                        cur_group.clone()
                    };
                    let next_notes = if cur_notes_t.is_empty() && !inc_notes.is_empty() {
                        inc_notes
                    } else {
                        cur_notes.clone()
                    };

                    if next_name != cur_name || next_group != cur_group || next_notes != cur_notes {
                        self.conn.execute(
                            "UPDATE contacts SET display_name = ?1, group_name = ?2, notes = ?3 WHERE id = ?4",
                            params![next_name, next_group, next_notes, id],
                        )?;
                        stats.merged += 1;
                    } else {
                        stats.skipped += 1;
                    }
                } else {
                    let display = if inc_name.is_empty() {
                        local_part.to_string()
                    } else {
                        inc_name
                    };
                    let id = format!("cnt_{}", uuid::Uuid::new_v4().simple());
                    self.conn.execute(
                        "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                        params![id, display, clean_email, inc_group, inc_notes, now],
                    )?;
                    stats.added += 1;
                }
            }
            Ok(())
        })();
        match op {
            Ok(()) => {
                self.commit_tx()?;
                Ok(stats)
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn record_contact_usage(&self, raw_addrs: &[String]) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        for raw in raw_addrs {
            for (name, email) in extract_email_pairs(raw) {
                let existed: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT id FROM contacts WHERE email = ?1",
                        params![email],
                        |r| r.get(0),
                    )
                    .optional()?;
                if existed.is_some() {
                    self.conn.execute(
                        "UPDATE contacts
                         SET frequency = frequency + 1,
                             last_used_at = ?1,
                             display_name = CASE WHEN TRIM(display_name) = '' AND TRIM(?2) != '' THEN ?2 ELSE display_name END
                         WHERE email = ?3",
                        params![now, name, email],
                    )?;
                } else {
                    let id = format!("cnt_{}", uuid::Uuid::new_v4().simple());
                    let display = if name.trim().is_empty() {
                        email.split('@').next().unwrap_or(&email).to_string()
                    } else {
                        name
                    };
                    self.conn.execute(
                        "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
                         VALUES (?1, ?2, ?3, '', '', 1, ?4, ?4)",
                        params![id, display, email, now],
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn suggest_contacts(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ContactSuggestion>, StorageError> {
        let q = query.trim().to_lowercase();
        let cap = limit.clamp(1, 50);
        let mut by_email: HashMap<String, ContactSuggestion> = HashMap::new();

        // 1. Saved contacts
        for c in self.list_contacts(None, None)? {
            let key = c.email.trim().to_lowercase();
            if key.is_empty() {
                continue;
            }
            by_email.insert(
                key.clone(),
                ContactSuggestion {
                    display_name: c.display_name,
                    email: key,
                    group_name: c.group_name,
                    frequency: c.frequency.saturating_add(1),
                    last_used_at: c.last_used_at,
                    is_saved_contact: true,
                },
            );
        }

        // 2. Historical message addresses (from / to / cc)
        let mut stmt = self.conn.prepare(
            "SELECT from_name, from_addr, to_addrs, cc_addrs, date_ts
             FROM messages
             ORDER BY date_ts DESC
             LIMIT 3000",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let from_name: Option<String> = r.get(0)?;
            let from_addr: String = r.get(1)?;
            let to_addrs: String = r.get(2)?;
            let cc_addrs: String = r.get(3)?;
            let date_ts: i64 = r.get(4)?;

            let mut pairs: Vec<(String, String)> = Vec::new();
            let clean_from = from_addr.trim().trim_matches(['<', '>']).to_lowercase();
            if clean_from.contains('@') && !clean_from.contains(char::is_whitespace) {
                pairs.push((from_name.unwrap_or_default().trim().to_string(), clean_from));
            }
            pairs.extend(extract_email_pairs(&to_addrs));
            pairs.extend(extract_email_pairs(&cc_addrs));

            for (name, email) in pairs {
                let entry = by_email
                    .entry(email.clone())
                    .or_insert_with(|| ContactSuggestion {
                        display_name: if name.is_empty() {
                            email.split('@').next().unwrap_or(&email).to_string()
                        } else {
                            name.clone()
                        },
                        email,
                        group_name: String::new(),
                        frequency: 0,
                        last_used_at: date_ts,
                        is_saved_contact: false,
                    });
                entry.frequency = entry.frequency.saturating_add(1);
                if date_ts > entry.last_used_at {
                    entry.last_used_at = date_ts;
                }
                if !name.is_empty()
                    && (entry.display_name.is_empty()
                        || entry.display_name == entry.email.split('@').next().unwrap_or(""))
                {
                    entry.display_name = name;
                }
            }
        }

        let mut list: Vec<ContactSuggestion> = by_email
            .into_values()
            .filter(|c| {
                if q.is_empty() {
                    return true;
                }
                c.email.contains(&q)
                    || c.display_name.to_lowercase().contains(&q)
                    || c.group_name.to_lowercase().contains(&q)
            })
            .collect();

        list.sort_by(|a, b| {
            let a_prefix = if !q.is_empty()
                && (a.email.starts_with(&q) || a.display_name.to_lowercase().starts_with(&q))
            {
                1u8
            } else {
                0u8
            };
            let b_prefix = if !q.is_empty()
                && (b.email.starts_with(&q) || b.display_name.to_lowercase().starts_with(&q))
            {
                1u8
            } else {
                0u8
            };
            b_prefix
                .cmp(&a_prefix)
                .then_with(|| b.is_saved_contact.cmp(&a.is_saved_contact))
                .then_with(|| b.frequency.cmp(&a.frequency))
                .then_with(|| b.last_used_at.cmp(&a.last_used_at))
                .then_with(|| a.email.cmp(&b.email))
        });
        list.truncate(cap);
        Ok(list)
    }
}
