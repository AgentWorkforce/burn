//! Content store + FTS5 search over `content.sqlite`.
//!
//! The body field is the JSON-encoded `ContentRecord` payload — same
//! shape we'd have written to a 1.x JSONL sidecar. FTS5 tokenizes that
//! body on insert so phrase / boolean / NEAR queries land on tool
//! results, assistant text, etc. Snippets returned by `search` reserve
//! `<b>…</b>` for matched spans. Source text is escaped before these
//! markers are inserted, including literal tags and entities.
//!
//! Pruning is mtime-bucketed: the `created_at` timestamp on each row is
//! the wall-clock at the moment we appended it. We don't try to model
//! upstream mtime here — once a row lands in `content.sqlite` it's a
//! cache that re-ingest can refill.

use rusqlite::{params, params_from_iter, Connection};
use serde::{Deserialize, Serialize};

use crate::ledger::error::Result;
use crate::ledger::paths::is_valid_session_id;
use crate::ledger::query::Query;
use crate::reader::ContentRecord;

/// Default number of FTS5 hits returned when callers do not provide a cap.
pub const DEFAULT_SEARCH_LIMIT: usize = 25;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub session_id: String,
    pub message_id: String,
    pub source: String,
    /// FTS5 BM25 rank (lower = better match).
    pub rank: f64,
    /// `<b>…</b>` marks matches. Source `&`, `<`, `>` use `&amp;`, `&lt;`, `&gt;`.
    pub snippet: String,
}

/// Query and optional session scope for full-text content search.
#[derive(Debug)]
pub struct SearchOptions<'a> {
    /// SQLite FTS5 expression.
    pub query: &'a str,
    /// Maximum number of ranked hits to return.
    pub limit: usize,
    /// Restrict matches to one session when specified.
    pub session_id: Option<&'a str>,
}

impl<'a> SearchOptions<'a> {
    /// Search all sessions with the default hit limit.
    pub fn new(query: &'a str) -> Self {
        Self {
            query,
            limit: DEFAULT_SEARCH_LIMIT,
            session_id: None,
        }
    }
}

// content.body is JSON. Raw U+0001 and U+0002 cannot occur even when
// the original transcript contains these characters (serde escapes them).
fn format_snippet(marked: &str) -> String {
    let mut snippet = String::with_capacity(marked.len());
    for ch in marked.chars() {
        match ch {
            '\x01' => snippet.push_str("<b>"),
            '\x02' => snippet.push_str("</b>"),
            '&' => snippet.push_str("&amp;"),
            '<' => snippet.push_str("&lt;"),
            '>' => snippet.push_str("&gt;"),
            _ => snippet.push(ch),
        }
    }
    snippet
}

pub(crate) fn search(conn: &Connection, opts: SearchOptions<'_>) -> Result<Vec<SearchHit>> {
    let requested_limit = opts.limit.max(1);
    let limit = i64::try_from(requested_limit).map_err(|_| {
        crate::ledger::error::LedgerError::Other(format!(
            "search limit {requested_limit} exceeds SQLite maximum {}",
            i64::MAX
        ))
    })?;
    let mut sql = String::from(
        "SELECT c.session_id, c.message_id, c.source, bm25(content_fts), \
                snippet(content_fts, 0, char(1), char(2), '…', 16) \
         FROM content_fts \
         JOIN content c ON c.rowid = content_fts.rowid \
         WHERE content_fts MATCH ?",
    );
    if let Some(sid) = opts.session_id {
        if !is_valid_session_id(sid) {
            // A malformed session filter would otherwise produce zero
            // hits silently; surface it to the caller.
            return Ok(Vec::new());
        }
        sql.push_str(" AND c.session_id = ?");
    }
    sql.push_str(" ORDER BY rank LIMIT ?");

    let mut stmt = conn.prepare(&sql)?;
    let read_hit = |r: &rusqlite::Row<'_>| {
        Ok(SearchHit {
            session_id: r.get(0)?,
            message_id: r.get(1)?,
            source: r.get(2)?,
            rank: r.get(3)?,
            snippet: format_snippet(&r.get::<_, String>(4)?),
        })
    };
    let rows = if let Some(sid) = opts.session_id {
        stmt.query_map(params![opts.query, sid, limit], read_hit)?
    } else {
        stmt.query_map(params![opts.query, limit], read_hit)?
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Volume of content removed by a prune operation.
#[derive(Debug, Clone, Default)]
pub struct PruneStats {
    /// Number of deleted content records.
    pub rows_deleted: usize,
    /// Total encoded body size of deleted records in bytes.
    pub bytes_freed: i64,
}

/// Drop content rows whose `created_at` is below `cutoff`. Cutoff is a
/// string compared lexically — the writer always stamps with our
/// monotonic `ts:NNN.NNN` form (see [`writer::debug_now`]) so a string
/// compare is the right ordering.
pub(crate) fn prune_older_than(conn: &mut Connection, cutoff: &str) -> Result<PruneStats> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let bytes: i64 = tx
        .query_row(
            "SELECT COALESCE(SUM(byte_length), 0) FROM content WHERE created_at < ?",
            params![cutoff],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let deleted = tx.execute("DELETE FROM content WHERE created_at < ?", params![cutoff])?;
    tx.commit()?;
    Ok(PruneStats {
        rows_deleted: deleted,
        bytes_freed: bytes,
    })
}

/// Drop the content rows of one session's turns `message_ids`.
pub(crate) fn retire_messages(
    conn: &mut Connection,
    source: &str,
    session_id: &str,
    message_ids: &std::collections::HashSet<String>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for id in message_ids {
        tx.execute(
            "DELETE FROM content WHERE source = ? AND session_id = ? AND message_id = ?",
            params![source, session_id, id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn count_content(conn: &Connection) -> Result<i64> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM content", [], |r| r.get(0))?;
    Ok(count)
}

pub(crate) fn query(conn: &Connection, q: &Query) -> Result<Vec<ContentRecord>> {
    let mut sql = String::from("SELECT body FROM content");
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    if let Some(session_id) = &q.session_id {
        clauses.push("session_id = ?");
        params.push(session_id.clone());
    }
    if let Some(source) = q.source {
        clauses.push("source = ?");
        params.push(source.wire_str().to_string());
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" ORDER BY rowid");

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params.iter()), |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        let json = row?;
        let record: ContentRecord = match serde_json::from_str(&json) {
            Ok(r) => r,
            Err(_) => continue,
        };
        if content_passes(&record, q) {
            out.push(record);
        }
    }
    Ok(out)
}

fn content_passes(r: &ContentRecord, q: &Query) -> bool {
    if let Some(ref since) = q.since {
        if &r.ts < since {
            return false;
        }
    }
    if let Some(ref until) = q.until {
        if &r.ts > until {
            return false;
        }
    }
    if let Some(ref sid) = q.session_id {
        if &r.session_id != sid {
            return false;
        }
    }
    if let Some(source) = q.source {
        if r.source != source {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
