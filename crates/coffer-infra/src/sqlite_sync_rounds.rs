//! `runs.db` sync round observability records and inserts (V5+ schema).

use rusqlite::{Connection, params};

use crate::sqlite::{DbCommand, DbError, RunsDb};

#[derive(Debug, Clone)]
pub struct SyncRoundFileRecord {
    pub path: String,
    pub direction: String,
    pub change: String,
}

#[derive(Debug, Clone)]
pub struct SyncRoundRecord {
    pub id: String,
    pub started_at: i64,
    pub ended_at: i64,
    pub trigger: String,
    pub actor: String,
    pub status: String,
    pub local_before: String,
    pub remote_before: String,
    pub result_commit: String,
    pub pushed: bool,
    pub files_in: i64,
    pub files_out: i64,
    pub conflicts_new: i64,
    pub holds: i64,
    pub error_code: String,
    pub detail: String,
    pub files: Vec<SyncRoundFileRecord>,
}

impl RunsDb {
    pub async fn record_sync_round(&self, record: SyncRoundRecord) -> Result<(), DbError> {
        self.send(|reply| DbCommand::RecordSyncRound { record, reply })
            .await
    }
}

pub(crate) fn insert_sync_round(
    conn: &Connection,
    record: &SyncRoundRecord,
) -> Result<(), DbError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO sync_rounds
         (id, started_at, ended_at, trigger, actor, status, local_before, remote_before,
          result_commit, pushed, files_in, files_out, conflicts_new, holds, error_code, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(id) DO UPDATE SET
           started_at = excluded.started_at,
           ended_at = excluded.ended_at,
           trigger = excluded.trigger,
           actor = excluded.actor,
           status = excluded.status,
           local_before = excluded.local_before,
           remote_before = excluded.remote_before,
           result_commit = excluded.result_commit,
           pushed = excluded.pushed,
           files_in = excluded.files_in,
           files_out = excluded.files_out,
           conflicts_new = excluded.conflicts_new,
           holds = excluded.holds,
           error_code = excluded.error_code,
           detail = excluded.detail",
        params![
            record.id,
            record.started_at,
            record.ended_at,
            record.trigger,
            record.actor,
            record.status,
            record.local_before,
            record.remote_before,
            record.result_commit,
            i64::from(record.pushed),
            record.files_in,
            record.files_out,
            record.conflicts_new,
            record.holds,
            record.error_code,
            record.detail
        ],
    )?;
    tx.execute(
        "DELETE FROM sync_round_files WHERE round_id = ?1",
        params![record.id],
    )?;
    for file in &record.files {
        tx.execute(
            "INSERT OR REPLACE INTO sync_round_files (round_id, path, direction, change)
             VALUES (?1, ?2, ?3, ?4)",
            params![record.id, file.path, file.direction, file.change],
        )?;
    }
    tx.commit()?;
    Ok(())
}
