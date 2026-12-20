use rusqlite::params;

use super::{StorageError, StorageStore};

pub struct McpAuditRecord<'a> {
    pub ts: i64,
    pub transport: &'a str,
    pub tool_name: &'a str,
    pub account_id: Option<&'a str>,
    pub args_digest: &'a str,
    pub allowed: bool,
    pub outcome: &'a str,
    pub detail: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendSlotReservation {
    Reserved { audit_id: i64 },
    RateLimited { recent_sends: u32 },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct AuditLogEntry {
    pub id: i64,
    pub ts: i64,
    pub transport: String,
    pub tool_name: String,
    pub account_id: Option<String>,
    pub args_digest: String,
    pub allowed: bool,
    pub outcome: String,
    pub detail: String,
}

impl StorageStore {
    pub fn count_recent_mcp_sends(&self, since_ts: i64) -> Result<u32, StorageError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM mcp_audit_log
             WHERE tool_name IN ('send_email', 'reply_email', 'forward_email')
               AND allowed = 1
               AND ts >= ?1",
            params![since_ts],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    pub fn record_mcp_audit(&self, rec: &McpAuditRecord<'_>) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                rec.ts,
                rec.transport,
                rec.tool_name,
                rec.account_id,
                rec.args_digest,
                i32::from(rec.allowed),
                rec.outcome,
                rec.detail
            ],
        )?;
        Ok(())
    }

    pub fn reserve_mcp_send_slot(
        &self,
        since_ts: i64,
        max_sends_per_hour: u32,
        rec: &McpAuditRecord<'_>,
    ) -> Result<SendSlotReservation, StorageError> {
        self.begin_tx()?;
        let res = (|| -> Result<SendSlotReservation, StorageError> {
            let count: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM mcp_audit_log
                 WHERE tool_name IN ('send_email', 'reply_email', 'forward_email')
                   AND allowed = 1
                   AND ts >= ?1",
                params![since_ts],
                |r| r.get(0),
            )?;
            let recent_sends = count.max(0) as u32;
            if recent_sends >= max_sends_per_hour {
                self.conn.execute(
                    "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 'rate_limited', 'max_sends_per_hour')",
                    params![
                        rec.ts,
                        rec.transport,
                        rec.tool_name,
                        rec.account_id,
                        rec.args_digest
                    ],
                )?;
                return Ok(SendSlotReservation::RateLimited { recent_sends });
            }
            self.conn.execute(
                "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 'pending', ?6)",
                params![
                    rec.ts,
                    rec.transport,
                    rec.tool_name,
                    rec.account_id,
                    rec.args_digest,
                    rec.detail
                ],
            )?;
            let audit_id = self.conn.last_insert_rowid();
            Ok(SendSlotReservation::Reserved { audit_id })
        })();
        match res {
            Ok(slot) => {
                self.commit_tx()?;
                Ok(slot)
            }
            Err(e) => {
                self.rollback_tx()?;
                Err(e)
            }
        }
    }

    pub fn update_mcp_audit_outcome(
        &self,
        audit_id: i64,
        allowed: bool,
        outcome: &str,
        detail: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE mcp_audit_log SET allowed = ?1, outcome = ?2, detail = ?3 WHERE id = ?4",
            params![i32::from(allowed), outcome, detail, audit_id],
        )?;
        Ok(())
    }

    pub fn list_mcp_audit_log(&self, limit: usize) -> Result<Vec<AuditLogEntry>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail
             FROM mcp_audit_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |r| {
            Ok(AuditLogEntry {
                id: r.get(0)?,
                ts: r.get(1)?,
                transport: r.get(2)?,
                tool_name: r.get(3)?,
                account_id: r.get(4)?,
                args_digest: r.get(5)?,
                allowed: r.get::<_, i32>(6)? != 0,
                outcome: r.get(7)?,
                detail: r.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}
