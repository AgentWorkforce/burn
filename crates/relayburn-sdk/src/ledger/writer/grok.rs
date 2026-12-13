//! Reconcile Grok inference rows even when the chat record did not change.

use std::collections::{HashMap, HashSet};

use super::{params, Inference, Result, TurnRecord};
use crate::reader::SourceKind;

/// Match by request ID so the order of inferences has no effect on freshness.
pub(super) fn changed_inferences<'a>(
    tx: &rusqlite::Transaction<'_>,
    turns: &'a [TurnRecord],
    inferences: &[Inference],
) -> Result<HashSet<(&'a str, &'a str)>> {
    let mut changes = HashSet::new();
    let mut grok = turns
        .iter()
        .filter(|t| t.source == SourceKind::Grok)
        .peekable();
    if grok.peek().is_none() {
        return Ok(changes);
    }
    let mut expected = HashMap::<_, HashMap<String, String>>::new();
    for row in inferences.iter().filter(|r| r.source == SourceKind::Grok) {
        expected
            .entry((row.session_id.as_str(), row.turn_id.as_str()))
            .or_default()
            .insert(row.request_id.clone(), serde_json::to_string(row)?);
    }
    let mut held = tx.prepare(
        "SELECT request_id, record_json FROM inferences
         WHERE source = 'grok' AND session_id = ? AND turn_id = ?",
    )?;
    for t in grok {
        let key = (t.session_id.as_str(), t.message_id.as_str());
        let current = held
            .query_map(params![t.session_id, t.message_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<HashMap<String, String>>>()?;
        if current != expected.remove(&key).unwrap_or_default() {
            changes.insert(key);
        }
    }
    Ok(changes)
}
