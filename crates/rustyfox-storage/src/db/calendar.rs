use chrono::Utc;
use rusqlite::params;
use rustyfox_core::{
    calendar::{
        CalendarEvent, CalendarMethod, CalendarSupersedingInfo, CalendarSupersedingKind,
        extract_calendar_from_eml, raw_eml_may_contain_calendar,
    },
    eml::extract_bare_email_lower,
};

use super::{StorageError, StorageStore};

struct CandidateRow {
    message_id: String,
    method: String,
    status: String,
    sequence: i64,
    dtstamp_ts: Option<i64>,
    organizer_email: String,
    from_addr: String,
    subject: String,
    date_ts: i64,
}

impl StorageStore {
    /// Persist a lightweight index row for a parsed `CalendarEvent` so older messages sharing the
    /// same `UID` in the same account can detect updates and cancellations.
    pub fn upsert_message_calendar_event(
        &self,
        message_id: &str,
        account_id: &str,
        sender_from_addr: &str,
        event: &CalendarEvent,
    ) -> Result<(), StorageError> {
        let Some(uid) = event.uid.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let recurrence_id = event.recurrence_id.as_deref().unwrap_or("");
        let method = event.method.as_str();
        let status = event.status.map(|s| s.as_str()).unwrap_or("");
        let organizer_email = event
            .organizer
            .as_ref()
            .and_then(|o| o.email.as_deref())
            .map(extract_bare_email_lower)
            .unwrap_or_default();
        let sender_email = extract_bare_email_lower(sender_from_addr);
        let now_ts = Utc::now().timestamp();

        self.conn.execute(
            "INSERT INTO message_calendar_events (
                message_id, account_id, ics_uid, recurrence_id, method, status,
                sequence, dtstamp_ts, organizer_email, sender_email, summary, start_ts, indexed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(message_id) DO UPDATE SET
                account_id = excluded.account_id,
                ics_uid = excluded.ics_uid,
                recurrence_id = excluded.recurrence_id,
                method = excluded.method,
                status = excluded.status,
                sequence = excluded.sequence,
                dtstamp_ts = excluded.dtstamp_ts,
                organizer_email = excluded.organizer_email,
                sender_email = excluded.sender_email,
                summary = excluded.summary,
                start_ts = excluded.start_ts,
                indexed_at = excluded.indexed_at",
            params![
                message_id,
                account_id,
                uid,
                recurrence_id,
                method,
                status,
                event.sequence,
                event.dtstamp_ts,
                organizer_email,
                sender_email,
                event.summary,
                event.start.utc_ts,
                now_ts,
            ],
        )?;
        Ok(())
    }

    /// Fast-path ingest helper: skips non-calendar `.eml` bytes immediately and indexes valid
    /// calendar events into `message_calendar_events`.
    pub fn index_calendar_event_from_raw_eml(
        &self,
        message_id: &str,
        account_id: &str,
        sender_from_addr: &str,
        raw_eml: &[u8],
    ) -> Result<(), StorageError> {
        if !raw_eml_may_contain_calendar(raw_eml) {
            return Ok(());
        }
        if let Some(ev) = extract_calendar_from_eml(raw_eml) {
            self.upsert_message_calendar_event(message_id, account_id, sender_from_addr, &ev)?;
        }
        Ok(())
    }

    /// Look up whether a newer legitimate update or cancellation exists in the SAME account for
    /// this calendar event's `UID`.
    ///
    /// Security invariants:
    /// - Strictly scoped to `account_id`.
    /// - Excludes messages with `sender_auth = 'fail'` (failed auth never affects other messages).
    /// - Excludes messages in `spam` or `trash` folders.
    /// - Excludes attendee `REPLY` messages.
    /// - Anti-spoofing identity check: candidate's actual `From:` address MUST match either the
    ///   original invite's `From:` or `ORGANIZER`; and when both declare an `ORGANIZER`, their
    ///   organizers must match (or candidate's `From:` must itself be the original `ORGANIZER`),
    ///   preventing forged cancellations by unrelated senders or shared-relay tenants.
    pub fn find_superseding_calendar_event(
        &self,
        account_id: &str,
        message_id: &str,
        sender_from_addr: &str,
        event: &CalendarEvent,
    ) -> Result<Option<CalendarSupersedingInfo>, StorageError> {
        if event.method == CalendarMethod::Reply {
            return Ok(None);
        }
        let Some(uid) = event.uid.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let rec_id = event.recurrence_id.as_deref().unwrap_or("");

        let mut stmt = self.conn.prepare(
            "SELECT ce.message_id, ce.method, ce.status, ce.sequence, ce.dtstamp_ts,
                    ce.organizer_email, m.from_addr, m.subject, m.date_ts
             FROM message_calendar_events ce
             JOIN messages m ON m.id = ce.message_id
             JOIN folders f ON f.id = m.folder_id
             WHERE ce.account_id = ?1
               AND ce.ics_uid = ?2
               AND ce.message_id != ?3
               AND ce.method != 'reply'
               AND m.sender_auth != 'fail'
               AND f.role NOT IN ('junk', 'trash')
               AND NOT EXISTS (
                   SELECT 1 FROM folder_role_overrides o
                   WHERE o.folder_id = m.folder_id AND o.role IN ('junk', 'trash')
               )
               AND (
                   ce.recurrence_id = ?4
                   OR (?4 != '' AND ce.recurrence_id = '' AND (ce.method = 'cancel' OR ce.status = 'cancelled'))
               )",
        )?;

        let rows = stmt
            .query_map(params![account_id, uid, message_id, rec_id], |r| {
                Ok(CandidateRow {
                    message_id: r.get(0)?,
                    method: r.get(1)?,
                    status: r.get(2)?,
                    sequence: r.get(3)?,
                    dtstamp_ts: r.get(4)?,
                    organizer_email: r.get(5)?,
                    from_addr: r.get(6)?,
                    subject: r.get(7)?,
                    date_ts: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let a_sender = extract_bare_email_lower(sender_from_addr);
        let a_org = event
            .organizer
            .as_ref()
            .and_then(|o| o.email.as_deref())
            .map(extract_bare_email_lower)
            .unwrap_or_default();

        let mut best: Option<CandidateRow> = None;
        for cand in rows {
            let b_sender = extract_bare_email_lower(&cand.from_addr);
            let b_org = cand.organizer_email.trim().to_ascii_lowercase();

            // 1. Sender identity check: candidate From must match original From or original ORGANIZER.
            let sender_matches = !b_sender.is_empty()
                && ((!a_sender.is_empty() && b_sender == a_sender)
                    || (!a_org.is_empty() && b_sender == a_org));
            if !sender_matches {
                continue;
            }
            // 2. Organizer consistency check: when both specify an organizer, prevent another
            //    user on a shared calendar relay from spoofing a cancellation.
            if !a_org.is_empty() && !b_org.is_empty() && b_org != a_org && b_sender != a_org {
                continue;
            }

            // 3. Version ordering: strictly higher SEQUENCE, or equal SEQUENCE with newer DTSTAMP.
            let is_newer = if cand.sequence > event.sequence {
                true
            } else if cand.sequence == event.sequence {
                match (cand.dtstamp_ts, event.dtstamp_ts) {
                    (Some(bt), Some(at)) => bt > at,
                    (Some(_), None) => true,
                    _ => false,
                }
            } else {
                false
            };
            if !is_newer {
                continue;
            }

            let replaces_best = match best.as_ref() {
                None => true,
                Some(cur) => {
                    (cand.sequence, cand.dtstamp_ts.unwrap_or(i64::MIN), cand.date_ts)
                        > (cur.sequence, cur.dtstamp_ts.unwrap_or(i64::MIN), cur.date_ts)
                }
            };
            if replaces_best {
                best = Some(cand);
            }
        }

        Ok(best.map(|b| {
            let is_cancelled = b.method == "cancel" || b.status == "cancelled";
            CalendarSupersedingInfo {
                message_id: b.message_id,
                kind: if is_cancelled {
                    CalendarSupersedingKind::Cancelled
                } else {
                    CalendarSupersedingKind::Updated
                },
                subject: b.subject,
                date_ts: b.date_ts,
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use rustyfox_core::{
        calendar::{CalendarSupersedingKind, parse_ics_bytes},
        model::{
            Account, Folder, FolderRole, MessageDetail, MessageHeader, MessageSyncState,
            SenderAuthStatus,
        },
    };

    use crate::StorageStore;

    fn seed_account_and_folders(store: &StorageStore, acc_id: &str) {
        store
            .upsert_account(&Account::new_local_archive(acc_id, acc_id))
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: format!("{acc_id}_inbox"),
                account_id: acc_id.into(),
                imap_name: "INBOX".into(),
                display_name: "Inbox".into(),
                role: FolderRole::Inbox,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: format!("{acc_id}_junk"),
                account_id: acc_id.into(),
                imap_name: "Junk".into(),
                display_name: "Junk".into(),
                role: FolderRole::Junk,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_cal_msg(
        store: &StorageStore,
        msg_id: &str,
        acc_id: &str,
        folder_id: &str,
        from_addr: &str,
        subject: &str,
        date_ts: i64,
        sender_auth: SenderAuthStatus,
        ics: &str,
    ) -> rustyfox_core::calendar::CalendarEvent {
        let ev = parse_ics_bytes(ics.as_bytes(), None, None, None, None).expect("valid ics");
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: msg_id.into(),
                    account_id: acc_id.into(),
                    folder_id: folder_id.into(),
                    imap_uid: None,
                    rfc_message_id: Some(format!("<{msg_id}@example.org>")),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: format!("thr_{msg_id}"),
                    subject: subject.into(),
                    from_name: None,
                    from_addr: from_addr.into(),
                    to_addrs: "me@example.org".into(),
                    cc_addrs: String::new(),
                    date_ts,
                    snippet: String::new(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 512,
                    eml_rel_path: String::new(),
                    content_sha256: msg_id.into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth,
                },
                text_body: "invite".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        store
            .upsert_message_calendar_event(msg_id, acc_id, from_addr, &ev)
            .unwrap();
        ev
    }

    #[test]
    fn tracks_legitimate_updates_cancellations_and_blocks_forged_or_auth_failed_or_cross_account() {
        let store = StorageStore::open_in_memory().unwrap();
        seed_account_and_folders(&store, "acc1");
        seed_account_and_folders(&store, "acc2");

        let ics_v0 = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
            "UID:proj-review-01@example.org\r\nSEQUENCE:0\r\nDTSTAMP:20260105T080000Z\r\n",
            "DTSTART:20260110T090000Z\r\nDTEND:20260110T100000Z\r\n",
            "ORGANIZER;CN=Alice:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Design Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_v0 = insert_cal_msg(
            &store,
            "m_orig",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Design Review",
            1_767_600_000,
            SenderAuthStatus::Pass,
            ics_v0,
        );

        // 1. Forged cancel from mallory@evil.example copying ORGANIZER: alice@corp.example.org -> BLOCKED
        let ics_forged = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:CANCEL\r\nBEGIN:VEVENT\r\n",
            "UID:proj-review-01@example.org\r\nSEQUENCE:5\r\nDTSTAMP:20260106T080000Z\r\n",
            "DTSTART:20260110T090000Z\r\nSTATUS:CANCELLED\r\n",
            "ORGANIZER;CN=Alice:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Design Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        insert_cal_msg(
            &store,
            "m_forged_sender",
            "acc1",
            "acc1_inbox",
            "mallory@evil.example",
            "Cancelled: Design Review",
            1_767_610_000,
            SenderAuthStatus::Pass,
            ics_forged,
        );

        // 2. Auth-failed cancel even with spoofed From: alice@corp.example.org -> BLOCKED
        insert_cal_msg(
            &store,
            "m_auth_fail",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Cancelled: Design Review",
            1_767_620_000,
            SenderAuthStatus::Fail,
            ics_forged,
        );

        // 3. Junk-folder cancel -> BLOCKED
        insert_cal_msg(
            &store,
            "m_junk",
            "acc1",
            "acc1_junk",
            "alice@corp.example.org",
            "Cancelled: Design Review",
            1_767_630_000,
            SenderAuthStatus::Pass,
            ics_forged,
        );

        // 4. Cross-account cancel in acc2 -> BLOCKED
        insert_cal_msg(
            &store,
            "m_other_acc",
            "acc2",
            "acc2_inbox",
            "alice@corp.example.org",
            "Cancelled: Design Review",
            1_767_640_000,
            SenderAuthStatus::Pass,
            ics_forged,
        );

        // 5. Attendee REPLY with higher DTSTAMP -> MUST NOT supersede
        let ics_reply = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\n",
            "UID:proj-review-01@example.org\r\nSEQUENCE:1\r\nDTSTAMP:20260106T120000Z\r\n",
            "DTSTART:20260110T090000Z\r\n",
            "ORGANIZER;CN=Alice:mailto:alice@corp.example.org\r\n",
            "ATTENDEE;PARTSTAT=ACCEPTED:mailto:bob@corp.example.org\r\n",
            "SUMMARY:Design Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        insert_cal_msg(
            &store,
            "m_reply",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Accepted: Design Review",
            1_767_650_000,
            SenderAuthStatus::Pass,
            ics_reply,
        );

        assert!(
            store
                .find_superseding_calendar_event("acc1", "m_orig", "alice@corp.example.org", &ev_v0)
                .unwrap()
                .is_none(),
            "forged, auth-failed, spam, cross-account, and REPLY messages must never supersede"
        );

        // 6. Legitimate update with same SEQUENCE=0 and newer DTSTAMP -> Updated!
        let ics_v0_dtstamp = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
            "UID:proj-review-01@example.org\r\nSEQUENCE:0\r\nDTSTAMP:20260106T090000Z\r\n",
            "DTSTART:20260110T100000Z\r\nDTEND:20260110T110000Z\r\n",
            "ORGANIZER;CN=Alice:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Design Review (Rescheduled)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        insert_cal_msg(
            &store,
            "m_upd_ts",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Updated: Design Review",
            1_767_660_000,
            SenderAuthStatus::Pass,
            ics_v0_dtstamp,
        );
        let sup1 = store
            .find_superseding_calendar_event("acc1", "m_orig", "alice@corp.example.org", &ev_v0)
            .unwrap()
            .expect("should detect dtstamp update");
        assert_eq!(sup1.message_id, "m_upd_ts");
        assert_eq!(sup1.kind, CalendarSupersedingKind::Updated);

        // 7. Legitimate cancellation with SEQUENCE=1 -> Cancelled supersedes BOTH v0 and dtstamp update!
        let ics_cancel_v1 = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:CANCEL\r\nBEGIN:VEVENT\r\n",
            "UID:proj-review-01@example.org\r\nSEQUENCE:1\r\nDTSTAMP:20260107T080000Z\r\n",
            "DTSTART:20260110T100000Z\r\nSTATUS:CANCELLED\r\n",
            "ORGANIZER;CN=Alice:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Design Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        insert_cal_msg(
            &store,
            "m_cancel_ok",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Cancelled: Design Review",
            1_767_670_000,
            SenderAuthStatus::Pass,
            ics_cancel_v1,
        );
        let sup2 = store
            .find_superseding_calendar_event("acc1", "m_orig", "alice@corp.example.org", &ev_v0)
            .unwrap()
            .expect("should detect legitimate cancel");
        assert_eq!(sup2.message_id, "m_cancel_ok");
        assert_eq!(sup2.kind, CalendarSupersedingKind::Cancelled);
    }

    #[test]
    fn shared_relay_organizer_spoof_blocked_and_single_occurrence_scoped() {
        let store = StorageStore::open_in_memory().unwrap();
        seed_account_and_folders(&store, "acc1");

        // Original invite sent through shared calendar relay
        let ics_relay = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
            "UID:relay-series-1@example.org\r\nSEQUENCE:0\r\nDTSTAMP:20260201T080000Z\r\n",
            "DTSTART:20260210T090000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=TU\r\n",
            "ORGANIZER:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Weekly Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_series = insert_cal_msg(
            &store,
            "m_series",
            "acc1",
            "acc1_inbox",
            "calendar-noreply@relay.example.org",
            "Weekly Sync",
            1_770_000_000,
            SenderAuthStatus::Pass,
            ics_relay,
        );

        // Another tenant on the SAME relay tries to cancel with a different ORGANIZER -> BLOCKED
        let ics_other_tenant = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:CANCEL\r\nBEGIN:VEVENT\r\n",
            "UID:relay-series-1@example.org\r\nSEQUENCE:2\r\nDTSTAMP:20260202T080000Z\r\n",
            "DTSTART:20260210T090000Z\r\nSTATUS:CANCELLED\r\n",
            "ORGANIZER:mailto:mallory@evil.example\r\n",
            "SUMMARY:Weekly Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        insert_cal_msg(
            &store,
            "m_other_tenant",
            "acc1",
            "acc1_inbox",
            "calendar-noreply@relay.example.org",
            "Cancelled",
            1_770_010_000,
            SenderAuthStatus::Pass,
            ics_other_tenant,
        );

        // Single-occurrence RECURRENCE-ID reschedule by Alice -> MUST NOT supersede the entire series!
        let ics_single_occ = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
            "UID:relay-series-1@example.org\r\nRECURRENCE-ID:20260217T090000Z\r\n",
            "SEQUENCE:1\r\nDTSTAMP:20260203T080000Z\r\nDTSTART:20260217T100000Z\r\n",
            "ORGANIZER:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Weekly Sync (One-off move)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_occ = insert_cal_msg(
            &store,
            "m_occ",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Weekly Sync (One-off)",
            1_770_020_000,
            SenderAuthStatus::Pass,
            ics_single_occ,
        );

        assert!(
            store
                .find_superseding_calendar_event(
                    "acc1",
                    "m_series",
                    "calendar-noreply@relay.example.org",
                    &ev_series
                )
                .unwrap()
                .is_none(),
            "different relay tenant and single-occurrence exception must not supersede whole series"
        );

        // Direct cancel from Alice (matches original ORGANIZER) for the whole series -> cancels BOTH series and single occurrence!
        let ics_direct_cancel = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:CANCEL\r\nBEGIN:VEVENT\r\n",
            "UID:relay-series-1@example.org\r\nSEQUENCE:2\r\nDTSTAMP:20260204T080000Z\r\n",
            "DTSTART:20260210T090000Z\r\nSTATUS:CANCELLED\r\n",
            "ORGANIZER:mailto:alice@corp.example.org\r\n",
            "SUMMARY:Weekly Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        insert_cal_msg(
            &store,
            "m_direct_cancel",
            "acc1",
            "acc1_inbox",
            "alice@corp.example.org",
            "Cancelled: Weekly Sync",
            1_770_030_000,
            SenderAuthStatus::Pass,
            ics_direct_cancel,
        );

        let sup_series = store
            .find_superseding_calendar_event(
                "acc1",
                "m_series",
                "calendar-noreply@relay.example.org",
                &ev_series,
            )
            .unwrap()
            .expect("direct organizer cancel supersedes relay invite");
        assert_eq!(sup_series.message_id, "m_direct_cancel");
        assert_eq!(sup_series.kind, CalendarSupersedingKind::Cancelled);

        let sup_occ = store
            .find_superseding_calendar_event("acc1", "m_occ", "alice@corp.example.org", &ev_occ)
            .unwrap()
            .expect("series cancel also cancels single occurrence");
        assert_eq!(sup_occ.message_id, "m_direct_cancel");
        assert_eq!(sup_occ.kind, CalendarSupersedingKind::Cancelled);
    }
}
