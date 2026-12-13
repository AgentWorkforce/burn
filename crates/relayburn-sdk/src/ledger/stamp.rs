//! Stamp records — first-party metadata that survives `burn state rebuild`.
//!
//! A stamp annotates one or more turns with key/value enrichment data
//! (`{"role": "fix-bug"}`, `{"parentAgentId": "..."}`, …). Stamps are
//! written by the `burn stamp` CLI verb and by harness wrappers that
//! observe spawn-env signals; the analytics layer folds them onto turns
//! at query time so existing turn rows don't need to be rewritten.
//!
//! Selectors target either a specific session, a specific message, or a
//! ts/messageId range. Empty selectors are rejected by [`Stamp::new`] —
//! a stamp with no targeting clause would silently apply to every turn,
//! which is never what callers want.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::reader::TurnRecord;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_ts: Option<String>,
}

impl MessageRange {
    fn is_empty(&self) -> bool {
        self.from_message_id.is_none()
            && self.to_message_id.is_none()
            && self.from_ts.is_none()
            && self.to_ts.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StampSelector {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<MessageRange>,
}

impl StampSelector {
    pub fn is_empty(&self) -> bool {
        self.session_id.is_none()
            && self.message_id.is_none()
            && self.range.as_ref().map(|r| r.is_empty()).unwrap_or(true)
    }
}

pub type Enrichment = BTreeMap<String, String>;

/// A selector + enrichment payload. `ts` is the wall-clock timestamp the
/// caller observed; `written_at` is set by the writer at append time.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    pub ts: String,
    pub selector: StampSelector,
    pub enrichment: Enrichment,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StampError {
    #[error("stamp selector must target sessionId, messageId, or a range")]
    EmptySelector,
}

impl Stamp {
    /// Build a stamp, rejecting empty selectors. An empty selector would
    /// match every turn — we'd rather fail loud than silently apply a
    /// label across the whole ledger.
    pub fn new(
        ts: impl Into<String>,
        selector: StampSelector,
        enrichment: Enrichment,
    ) -> Result<Self, StampError> {
        if selector.is_empty() {
            return Err(StampError::EmptySelector);
        }
        Ok(Self {
            ts: ts.into(),
            selector,
            enrichment,
        })
    }
}

/// A message-id bound is an opaque pointer into a single source/session.
/// Resolve it against the complete ledger, before session, project and time
/// filters. Order is the ledger's normal insertion order, including ts ties.
struct MessageSpan {
    source: String,
    session: String,
    rows: std::ops::RangeInclusive<i64>,
}

impl MessageSpan {
    const ENDPOINTS: &str = "SELECT a.source, a.session_id, a.rowid, b.rowid
         FROM turns a JOIN turns b USING (source, session_id)
         WHERE a.message_id = ?1 AND b.message_id = ?2
           AND (?3 IS NULL OR a.session_id = ?3)
         LIMIT 2";

    fn resolve(
        conn: &rusqlite::Connection,
        session: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> rusqlite::Result<Option<Self>> {
        // For one-sided ranges, look up the single endpoint on both sides.
        // Both IDs must identify exactly one common session, even when the
        // caller didn't supply a session filter. Never guess when ambiguous.
        let mut stmt = conn.prepare_cached(Self::ENDPOINTS)?;
        let mut rows = stmt.query(rusqlite::params![from.or(to), to.or(from), session])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let first = if from.is_some() {
            row.get(2)?
        } else {
            i64::MIN
        };
        let last = if to.is_some() { row.get(3)? } else { i64::MAX };
        let span = Self {
            source: row.get(0)?,
            session: row.get(1)?,
            rows: first..=last,
        };
        Ok(rows.next()?.is_none().then_some(span))
    }
}

pub(super) struct ResolvedStamp {
    pub(super) stamp: Stamp,
    span: Option<MessageSpan>,
}

impl ResolvedStamp {
    pub(super) fn prepare(
        conn: &rusqlite::Connection,
        stamps: Vec<Stamp>,
    ) -> rusqlite::Result<Vec<Self>> {
        let mut out = Vec::with_capacity(stamps.len());
        for stamp in stamps {
            let selector = &stamp.selector;
            let range = selector.range.as_ref();
            let from = range.and_then(|r| r.from_message_id.as_deref());
            let to = range.and_then(|r| r.to_message_id.as_deref());
            let span = if from.is_some() || to.is_some() {
                let Some(span) =
                    MessageSpan::resolve(conn, selector.session_id.as_deref(), from, to)?
                else {
                    continue;
                };
                Some(span)
            } else {
                None
            };
            out.push(Self { stamp, span });
        }
        Ok(out)
    }

    pub(super) fn matches(&self, turn: &TurnRecord, rowid: i64) -> bool {
        if let Some(span) = &self.span {
            if span.source != turn.source.wire_str()
                || span.session != turn.session_id
                || !span.rows.contains(&rowid)
            {
                return false;
            }
        }
        matches_fields(&self.stamp, turn)
    }
}

fn ends_before(a: &StampSelector, b: &StampSelector) -> bool {
    let end = a.range.as_ref().and_then(|r| r.to_ts.as_ref());
    let start = b.range.as_ref().and_then(|r| r.from_ts.as_ref());
    end.zip(start).is_some_and(|(end, start)| end < start)
}

/// Preserve order whenever two selectors might address a common turn,
/// including a message that has yet to arrive in a partially read session.
pub(super) fn share_turn(
    conn: &rusqlite::Connection,
    a: &Stamp,
    b: &Stamp,
) -> rusqlite::Result<bool> {
    if a.selector == b.selector {
        return Ok(true);
    }
    let compatible = |x: &Option<String>, y: &Option<String>| {
        x.as_ref().zip(y.as_ref()).is_none_or(|(x, y)| x == y)
    };
    if !compatible(&a.selector.session_id, &b.selector.session_id)
        || !compatible(&a.selector.message_id, &b.selector.message_id)
    {
        return Ok(false);
    }
    if ends_before(&a.selector, &b.selector) || ends_before(&b.selector, &a.selector) {
        return Ok(false);
    }
    let pair = ResolvedStamp::prepare(conn, vec![a.clone(), b.clone()])?;
    let [left, right] = pair.as_slice() else {
        // An unresolved endpoint is not evidence of disjoint ranges.
        return Ok(true);
    };
    if let (Some(x), Some(y)) = (&left.span, &right.span) {
        if (&x.source, &x.session) != (&y.source, &y.session) {
            return Ok(false);
        }
    }
    let spans = [left.span.as_ref(), right.span.as_ref()];
    let session = a
        .selector
        .session_id
        .as_ref()
        .or(b.selector.session_id.as_ref());
    if let Some(id) = session {
        if spans.iter().flatten().any(|span| &span.session != id) {
            return Ok(false);
        }
    }
    // A later import can correct a turn's timestamp. Only the selectors'
    // time bounds above prove temporal separation. Intersect the resolved
    // message intervals without consulting the current turn timestamps.
    let Some(scope) = spans.into_iter().flatten().next() else {
        return Ok(true);
    };
    let mut first = i64::MIN;
    let mut last = i64::MAX;
    for span in spans.into_iter().flatten() {
        first = first.max(*span.rows.start());
        last = last.min(*span.rows.end());
    }
    if (first..=last).is_empty() {
        return Ok(false);
    }
    let Some(message) = a
        .selector
        .message_id
        .as_ref()
        .or(b.selector.message_id.as_ref())
    else {
        return Ok(true);
    };
    // A missing point target may still arrive. If present, the primary
    // key gives its exact position without scanning or decoding turns.
    conn.query_row(
        "SELECT COALESCE((SELECT rowid BETWEEN ?4 AND ?5 FROM turns
         WHERE source = ?1 AND session_id = ?2 AND message_id = ?3), 1)",
        rusqlite::params![scope.source, scope.session, message, first, last],
        |row| row.get(0),
    )
}

/// Check the remaining selector constraints after resolving message bounds.
///
/// Mirrors the TS `stampMatches` so cross-tree readers fold stamps
/// identically. Range bounds are inclusive on `ts` (string compare —
/// works because all our timestamps are ISO-8601 with fixed width).
fn matches_fields(stamp: &Stamp, turn: &TurnRecord) -> bool {
    let s = &stamp.selector;
    if let Some(ref sid) = s.session_id {
        if sid != &turn.session_id {
            return false;
        }
    }
    if let Some(ref mid) = s.message_id {
        if mid != &turn.message_id {
            return false;
        }
    }
    if let Some(ref range) = s.range {
        if let Some(ref from) = range.from_ts {
            if &turn.ts < from {
                return false;
            }
        }
        if let Some(ref to) = range.to_ts {
            if &turn.ts > to {
                return false;
            }
        }
    }
    !s.is_empty()
}

#[cfg(test)]
mod range_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::{SourceKind, Usage};

    pub(super) fn make_turn(session: &str, message: &str, ts: &str) -> TurnRecord {
        TurnRecord {
            v: 1,
            source: SourceKind::ClaudeCode,
            session_id: session.into(),
            session_path: None,
            message_id: message.into(),
            turn_index: 0,
            request_count: None,
            ts: ts.into(),
            model: "m".into(),
            project: None,
            project_key: None,
            usage: Usage::default(),
            tool_calls: vec![],
            files_touched: None,
            subagent: None,
            stop_reason: None,
            activity: None,
            retries: None,
            has_edits: None,
            fidelity: None,
            reasoning: None,
        }
    }

    #[test]
    fn empty_selector_rejected() {
        let err = Stamp::new(
            "2025-01-01T00:00:00Z".to_string(),
            StampSelector::default(),
            Enrichment::new(),
        )
        .unwrap_err();
        assert_eq!(err, StampError::EmptySelector);
    }

    #[test]
    fn session_selector_matches_only_that_session() {
        let s = Stamp::new(
            "2025-01-01T00:00:00Z",
            StampSelector {
                session_id: Some("a".into()),
                ..Default::default()
            },
            Enrichment::new(),
        )
        .unwrap();
        assert!(matches_fields(
            &s,
            &make_turn("a", "m1", "2025-01-01T00:00:00Z")
        ));
        assert!(!matches_fields(
            &s,
            &make_turn("b", "m1", "2025-01-01T00:00:00Z")
        ));
    }

    #[test]
    fn range_bounds_are_inclusive() {
        let s = Stamp::new(
            "2025-01-01T00:00:00Z",
            StampSelector {
                session_id: Some("a".into()),
                range: Some(MessageRange {
                    from_ts: Some("2025-01-01T00:00:00Z".into()),
                    to_ts: Some("2025-01-02T00:00:00Z".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            Enrichment::new(),
        )
        .unwrap();
        assert!(matches_fields(
            &s,
            &make_turn("a", "m", "2025-01-01T00:00:00Z")
        ));
        assert!(matches_fields(
            &s,
            &make_turn("a", "m", "2025-01-02T00:00:00Z")
        ));
        assert!(!matches_fields(
            &s,
            &make_turn("a", "m", "2024-12-31T23:59:59Z")
        ));
        assert!(!matches_fields(
            &s,
            &make_turn("a", "m", "2025-01-02T00:00:01Z")
        ));
    }
}
