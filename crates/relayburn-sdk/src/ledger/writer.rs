//! Append-only writer paths. Each verb runs its inserts inside a single
//! transaction; SQLite WAL serializes concurrent writers without any
//! user-space lock.
//!
//! All inserts use `INSERT OR IGNORE` against the table's primary key —
//! re-ingesting the same upstream bytes is a no-op (layer-1 dedup). For
//! turns we additionally check for renamed messages in the same session
//! using the `content_fingerprint` index.

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::reader::{
    CompactionEvent, ContentRecord, Inference, SessionRelationshipRecord, ToolResultEventRecord,
    TurnRecord, UserTurnRecord,
};

use crate::ledger::error::{LedgerError, Result};
use crate::ledger::fingerprint::{
    compaction_id_fingerprint, content_blob_fingerprint, relationship_id_fingerprint,
    tool_result_event_id_fingerprint, turn_content_fingerprint, user_turn_id_fingerprint,
};
use crate::ledger::paths::is_valid_session_id;
use crate::ledger::stamp::Stamp;

mod grok;
mod projects;

/// Sortable monotonic application-clock token used to stamp `written_at`
/// and content `created_at`. Format is `ts:{secs:020}.{nanos:09}` — NOT
/// ISO-8601. Ordering (lex == chronological) is the only contract; we
/// don't pay for a calendar-formatting dep just for stamps. The widths
/// matter — anything narrower flips the lex sort. See `format_cutoff_ts`
/// in `relayburn-cli/src/commands/state.rs` for the matching cutoff
/// helper.
fn now_lex_token() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let secs = nanos / 1_000_000_000;
    let nanos_part = nanos % 1_000_000_000;
    format!("ts:{:020}.{:09}", secs, nanos_part)
}

/// Live writes get an immediate transaction and advance freshness only
/// when derived data changes. Bootstrap calls the same insert functions
/// inside its own transaction and seeds freshness from event time.
pub(super) fn live<T>(
    conn: &mut Connection,
    records: &[T],
    insert: fn(&Transaction<'_>, &[T]) -> Result<usize>,
) -> Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let appended = insert(&tx, records)?;
    if appended > 0 {
        touch_last_write(&tx)?;
    }
    tx.commit()?;
    Ok(appended)
}

fn touch_last_write(tx: &Transaction<'_>) -> Result<()> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    tx.execute(
        "UPDATE archive_state SET last_write_at_ms = ? WHERE id = 1",
        params![now_ms],
    )?;
    Ok(())
}

fn renamed_turn(
    lookup: &mut rusqlite::Statement<'_>,
    fingerprint: &str,
    turn: &TurnRecord,
) -> Result<bool> {
    let mut rows = lookup.query(params![
        fingerprint,
        turn.source.wire_str(),
        turn.session_id,
        turn.message_id
    ])?;
    while let Some(row) = rows.next()? {
        let held = serde_json::from_str(&row.get::<_, String>(0)?)?;
        if super::fingerprint::same_turn(&held, turn) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn append_turns(tx: &Transaction<'_>, turns: &[TurnRecord]) -> Result<usize> {
    if turns.is_empty() {
        return Ok(0);
    }
    let mut appended = 0usize;
    {
        let mut content_lookup = tx.prepare(
            "SELECT record_json FROM turns INDEXED BY idx_turns_content_fingerprint
             WHERE content_fingerprint = ? AND source = ? AND session_id = ? AND message_id <> ?",
        )?;
        let mut insert = tx.prepare(
            "INSERT OR IGNORE INTO turns
                 (source, session_id, message_id, ts, project, project_key,
                  record_json, content_fingerprint, stop_reason, subagent_id,
                  request_count)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?;
        for t in turns {
            let fingerprint = turn_content_fingerprint(t);
            if renamed_turn(&mut content_lookup, &fingerprint, t)? {
                continue;
            }
            let json = serde_json::to_string(t)?;
            // Denormalize `stop_reason` so summary aggregations don't have to
            // re-deserialize `record_json`. NULL for Codex (no field) and
            // pre-3.0 imports.
            let stop_reason_str = t.stop_reason.as_ref().map(|s| s.wire_str());
            // Denormalize `subagent.agent_id` into the v4 `subagent_id`
            // column so queries can count / filter subagent rows
            // structurally without deserializing `record_json`. NULL
            // when the row isn't a subagent or the parser couldn't
            // resolve the agent id (e.g. sidechain marker without a
            // chain-walk match). See AgentWorkforce/burn#435.
            let subagent_id = t.subagent.as_ref().and_then(|s| s.agent_id.as_deref());
            let changed = insert.execute(params![
                t.source.wire_str(),
                t.session_id,
                t.message_id,
                t.ts,
                t.project,
                t.project_key,
                json,
                fingerprint,
                stop_reason_str,
                subagent_id,
                t.request_count.map(|n| n as i64),
            ])?;
            if changed > 0 {
                appended += 1;
            }
        }
    }
    Ok(appended)
}

/// Rewrite held turns that predate request accounting (a NULL
/// `request_count`) or whose Grok usage was reconciled, and replace the
/// inferences of every rewritten turn with `inferences`' rows for it, in
/// one transaction. Turns the ledger does not hold are left to
/// [`append_turns`]. Returns the turns rewritten.
pub(crate) fn rewrite_turns(
    conn: &mut Connection,
    turns: &[TurnRecord],
    inferences: &[Inference],
) -> Result<usize> {
    if turns.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let changed_inferences = grok::changed_inferences(&tx, turns, inferences)?;
    let mut rewritten = std::collections::HashSet::new();
    {
        let mut update = tx.prepare(
            "UPDATE turns SET ts = ?, project = ?, project_key = ?, record_json = ?,
                 content_fingerprint = ?, stop_reason = ?, subagent_id = ?, request_count = ?
             WHERE source = ? AND session_id = ? AND message_id = ?
               AND (request_count IS NULL OR source = 'grok')
               AND (source != 'grok' OR record_json IS NOT ?4 OR ?12)",
        )?;
        let mut clear = tx.prepare(
            "DELETE FROM inferences WHERE source = ? AND session_id = ? AND turn_id = ?",
        )?;
        for t in turns {
            let key = (t.session_id.as_str(), t.message_id.as_str());
            let changed = update.execute(params![
                t.ts,
                t.project,
                t.project_key,
                serde_json::to_string(t)?,
                turn_content_fingerprint(t),
                t.stop_reason.as_ref().map(|s| s.wire_str()),
                t.subagent.as_ref().and_then(|s| s.agent_id.as_deref()),
                t.request_count.map(|n| n as i64),
                t.source.wire_str(),
                t.session_id,
                t.message_id,
                changed_inferences.contains(&key),
            ])?;
            if changed > 0 {
                clear.execute(params![t.source.wire_str(), t.session_id, t.message_id])?;
                rewritten.insert(key);
            }
        }
    }
    let replacements: Vec<Inference> = inferences
        .iter()
        .filter(|i| rewritten.contains(&(i.session_id.as_str(), i.turn_id.as_str())))
        .cloned()
        .collect();
    upsert_inferences(&tx, &replacements)?;
    if !rewritten.is_empty() {
        touch_last_write(&tx)?;
    }
    tx.commit()?;
    Ok(rewritten.len())
}

/// Drop the turns `message_ids` of one session with every row derived
/// from them, in one transaction: their inferences and tool results, the
/// user turns that led into them, the compactions that followed them, and
/// the subagent edges their tool calls filed under the sessions they
/// spawned. A retirement that drops a row records a write.
pub(crate) fn retire_turns(
    conn: &mut Connection,
    source: &str,
    session_id: &str,
    message_ids: &std::collections::HashSet<String>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut retired = 0;
    {
        let mut record = tx.prepare(
            "SELECT record_json FROM turns WHERE source = ? AND session_id = ? AND message_id = ?",
        )?;
        let mut spawned = tx.prepare(
            "DELETE FROM relationships
             WHERE source = ? AND related_session_id = ? AND relationship_type = 'subagent'
               AND json_extract(record_json, '$.parentToolUseId') = ?",
        )?;
        for id in message_ids {
            let json: Option<String> = record
                .query_row(params![source, session_id, id], |r| r.get(0))
                .optional()?;
            if let Some(json) = json {
                let turn: TurnRecord = serde_json::from_str(&json)?;
                for call in &turn.tool_calls {
                    spawned.execute(params![source, session_id, call.id])?;
                }
            }
            for sql in [
                "DELETE FROM turns WHERE source = ?1 AND session_id = ?2 AND message_id = ?3",
                "DELETE FROM inferences WHERE source = ?1 AND session_id = ?2 AND turn_id = ?3",
                "DELETE FROM tool_result_events WHERE source = ?1 AND session_id = ?2
                     AND json_extract(record_json, '$.messageId') = ?3",
                "DELETE FROM user_turns WHERE source = ?1 AND session_id = ?2
                     AND json_extract(record_json, '$.followingMessageId') = ?3",
                "DELETE FROM compactions WHERE source = ?1 AND session_id = ?2
                     AND json_extract(record_json, '$.precedingMessageId') = ?3",
            ] {
                retired += tx.execute(sql, params![source, session_id, id])?;
            }
        }
    }
    if retired > 0 {
        touch_last_write(&tx)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn append_compactions(
    tx: &Transaction<'_>,
    events: &[CompactionEvent],
) -> Result<usize> {
    if events.is_empty() {
        return Ok(0);
    }
    let mut appended = 0usize;
    {
        let mut insert = tx.prepare(
            "INSERT OR IGNORE INTO compactions
                 (id_fingerprint, source, session_id, ts, record_json)
             VALUES (?, ?, ?, ?, ?)",
        )?;
        for e in events {
            let id = compaction_id_fingerprint(e);
            let json = serde_json::to_string(e)?;
            let changed =
                insert.execute(params![id, e.source.wire_str(), e.session_id, e.ts, json])?;
            if changed > 0 {
                appended += 1;
            }
        }
    }
    Ok(appended)
}

pub(crate) fn append_relationships(
    tx: &Transaction<'_>,
    records: &[SessionRelationshipRecord],
) -> Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    let mut appended = 0usize;
    {
        let mut insert = tx.prepare(
            "INSERT OR IGNORE INTO relationships
                 (id_fingerprint, source, session_id, related_session_id,
                  relationship_type, ts, record_json)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )?;
        for r in records {
            let id = relationship_id_fingerprint(r);
            let json = serde_json::to_string(r)?;
            let changed = insert.execute(params![
                id,
                r.source.wire_str(),
                r.session_id,
                r.related_session_id,
                r.relationship_type.wire_str(),
                r.ts,
                json,
            ])?;
            if changed > 0 {
                appended += 1;
            }
        }
    }
    Ok(appended)
}

pub(crate) fn append_tool_result_events(
    tx: &Transaction<'_>,
    records: &[ToolResultEventRecord],
) -> Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    let mut appended = 0usize;
    {
        let mut insert = tx.prepare(
            "INSERT OR IGNORE INTO tool_result_events
                 (id_fingerprint, source, session_id, tool_use_id, event_index, ts,
                  record_json, output_bytes, output_truncated)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?;
        for r in records {
            let id = tool_result_event_id_fingerprint(r);
            let json = serde_json::to_string(r)?;
            let truncated_int: Option<i64> = r.output_truncated.map(|b| if b { 1 } else { 0 });
            let changed = insert.execute(params![
                id,
                r.source.wire_str(),
                r.session_id,
                r.tool_use_id,
                r.event_index as i64,
                r.ts,
                json,
                r.output_bytes.map(|n| n as i64),
                truncated_int,
            ])?;
            if changed > 0 {
                appended += 1;
            }
        }
    }
    Ok(appended)
}

/// Upsert per-API-call inferences only when persisted values differ. An
/// identical re-parse is a no-op; changed derived state must still update
/// because a re-parse may produce different `end_ts` / `usage` values
/// if the JSONL grew between runs. The composite PK
/// `(source, session_id, request_id)` is the natural identity. See issue
/// #434.
pub(super) fn upsert_inferences(
    tx: &rusqlite::Transaction<'_>,
    records: &[Inference],
) -> Result<usize> {
    let mut insert = tx.prepare(
        "INSERT INTO inferences
             (source, session_id, request_id, request_id_source, turn_id,
              model, kind, start_ts, end_ts, record_json)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (source, session_id, request_id) DO UPDATE SET
             request_id_source = excluded.request_id_source,
             turn_id = excluded.turn_id,
             model = excluded.model,
             kind = excluded.kind,
             start_ts = excluded.start_ts,
             end_ts = excluded.end_ts,
             record_json = excluded.record_json
         WHERE inferences.request_id_source IS NOT excluded.request_id_source
            OR inferences.turn_id IS NOT excluded.turn_id
            OR inferences.model IS NOT excluded.model
            OR inferences.kind IS NOT excluded.kind
            OR inferences.start_ts IS NOT excluded.start_ts
            OR inferences.end_ts IS NOT excluded.end_ts
            OR inferences.record_json IS NOT excluded.record_json",
    )?;
    let mut appended = 0usize;
    for r in records {
        let json = serde_json::to_string(r)?;
        appended += insert.execute(params![
            r.source.wire_str(),
            r.session_id,
            r.request_id,
            r.request_id_source.wire_str(),
            r.turn_id,
            r.model,
            r.kind.wire_str(),
            r.start_ts,
            r.end_ts,
            json,
        ])?;
    }
    Ok(appended)
}

pub(crate) fn append_user_turns(tx: &Transaction<'_>, records: &[UserTurnRecord]) -> Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    let mut appended = 0usize;
    {
        let mut insert = tx.prepare(
            "INSERT OR IGNORE INTO user_turns
                 (id_fingerprint, source, session_id, user_uuid, ts, record_json)
             VALUES (?, ?, ?, ?, ?, ?)",
        )?;
        for r in records {
            let id = user_turn_id_fingerprint(r);
            let json = serde_json::to_string(r)?;
            let changed = insert.execute(params![
                id,
                r.source.wire_str(),
                r.session_id,
                r.user_uuid,
                r.ts,
                json,
            ])?;
            if changed > 0 {
                appended += 1;
            }
        }
    }
    Ok(appended)
}

pub(super) fn append_stamp(conn: &mut Connection, stamp: &Stamp) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    insert_stamp(&tx, stamp)?;
    if let Some(rel) = synthesize_relationship(stamp) {
        if append_relationships(&tx, &[rel])? > 0 {
            touch_last_write(&tx)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Store the first-party stamp. During replay we restore derived edges
/// from all retained stamps, including those absent from the legacy file.
pub(super) fn insert_stamp(tx: &Transaction<'_>, stamp: &Stamp) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO stamps (source, session_id, ts, selector_json, enrichment_json, written_at)
         VALUES ('', ?, ?, ?, ?, ?)",
    )?
    .execute(params![
        stamp.selector.session_id,
        stamp.ts,
        serde_json::to_string(&stamp.selector)?,
        serde_json::to_string(&stamp.enrichment)?,
        now_lex_token(),
    ])?;
    Ok(())
}

pub(crate) fn append_content(conn: &mut Connection, records: &[ContentRecord]) -> Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut appended = 0usize;
    {
        let mut insert = tx.prepare(
            "INSERT OR IGNORE INTO content
                 (source, session_id, message_id, content_hash, body, byte_length, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )?;
        let now = now_lex_token();
        for r in records {
            if !is_valid_session_id(&r.session_id) {
                return Err(LedgerError::InvalidSessionId(r.session_id.clone()));
            }
            let body = serde_json::to_string(r)?;
            let body_bytes = body.as_bytes();
            let hash = content_blob_fingerprint(body_bytes);
            let changed = insert.execute(params![
                r.source.wire_str(),
                r.session_id,
                r.message_id,
                hash,
                body,
                body_bytes.len() as i64,
                now,
            ])?;
            if changed > 0 {
                appended += 1;
            }
        }
    }
    tx.commit()?;
    Ok(appended)
}

/// If `stamp` carries a `parentAgentId` enrichment, synthesize the
/// implied subagent relationship row. Returns `None` for stamps that
/// don't target a session or don't carry the enrichment key.
pub(crate) fn synthesize_relationship(stamp: &Stamp) -> Option<SessionRelationshipRecord> {
    use crate::reader::{RelationshipSourceKind, RelationshipType};
    let session_id = stamp.selector.session_id.clone()?;
    if session_id.is_empty() {
        return None;
    }
    let parent = stamp.enrichment.get("parentAgentId")?;
    if parent.is_empty() {
        return None;
    }
    Some(SessionRelationshipRecord {
        v: 1,
        source: RelationshipSourceKind::SpawnEnv,
        session_id,
        related_session_id: Some(parent.clone()),
        relationship_type: RelationshipType::Subagent,
        ts: Some(stamp.ts.clone()),
        source_session_id: None,
        source_version: None,
        parent_tool_use_id: None,
        agent_id: stamp.enrichment.get("agentId").cloned(),
        subagent_type: None,
        description: None,
    })
}

pub(crate) fn debug_now() -> String {
    now_lex_token()
}
