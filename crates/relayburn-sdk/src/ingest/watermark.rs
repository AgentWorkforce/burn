//! The ledger's position in the relayhistory change feed.
//!
//! The watermark lives in the ledger (`archive_state`'s ingest cursors), not
//! as a named cursor in the store: it describes what this ledger holds, so a
//! reset ledger, a second `RELAYBURN_HOME` or a copied one each resume from
//! their own position. A ledger with no watermark, or one the store never
//! issued (its database was replaced), resyncs every session the store
//! holds; appends are idempotent, so that is a reconciliation, never a
//! duplicate. Beside it the ledger names the store database it was
//! ingested from, so reads that need the store's delegation edges consult
//! the same store, and the sessions whose trailing task is still pending:
//! the change feed reports a session when it is written, not when it
//! settles, so those are read again on every ingest until they do.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ai_hist::{ChangeKind, ChangeQuery, IdentityQuery, SessionIdentity, SessionStore, Watermark};
use serde_json::{json, Value};

use crate::ledger::Ledger;

const KEY: &str = "relayhistory";
const STORE_KEY: &str = "relayhistoryStore";
const PENDING_KEY: &str = "relayhistoryPending";
const COPIES_KEY: &str = "copiedHistoryChecked";
const SOURCES_PROJECTS_KEY: &str = "sourcesAndProjectsImported";
const TURN_SCOPE_KEY: &str = "sessionScopedTurnsChecked";

/// Change kinds that move a session's records: its catalog row and its
/// evidence. Prompt history, presences and connector observations do not.
const KINDS: [ChangeKind; 6] = [
    ChangeKind::Session,
    ChangeKind::SessionEvent,
    ChangeKind::ToolCall,
    ChangeKind::FileEdit,
    ChangeKind::SessionMarker,
    ChangeKind::Relationship,
];

fn cursors(ledger: &Ledger) -> Option<Value> {
    serde_json::from_str(&ledger.read_cursors().ok()?).ok()
}

pub(super) fn stored(ledger: &Ledger) -> Option<Watermark> {
    serde_json::from_value(cursors(ledger)?.get(KEY)?.clone()).ok()
}

/// Earlier ledgers deduplicated by shape across unrelated sessions.
/// Their inference rows still identify the sessions to re-read. Use the
/// existing change-feed import so unavailable transcripts are left alone.
pub(super) fn backfill(
    ledger: &Ledger,
    store: &SessionStore,
    changed: &mut BTreeSet<SessionIdentity>,
) -> anyhow::Result<bool> {
    let saved = cursors(ledger).unwrap_or_default();
    let check_turns = saved[TURN_SCOPE_KEY] != true;
    if check_turns {
        for (kind, id) in ledger.sessions_missing_turns()? {
            let source = ai_hist::Source::ALL.iter().find(|&&source| {
                crate::source::source_kind(source).is_some_and(|s| s.wire_str() == kind)
            });
            if let Some(source) = source {
                changed.insert(SessionIdentity::new(source.as_str(), id));
            }
        }
    }
    if saved[SOURCES_PROJECTS_KEY] == true {
        return Ok(check_turns);
    }
    backfill_sources_and_projects(store, changed)?;
    Ok(true)
}

/// On upgrade, include the two newly supported harnesses and delegated
/// work whose project an older ledger may have attributed to a scratch
/// directory. Revisit their evidence once alongside ordinary changes.
fn backfill_sources_and_projects(
    store: &SessionStore,
    changed: &mut BTreeSet<SessionIdentity>,
) -> anyhow::Result<()> {
    // Uncatalogued identities include Claude sidecars and Codex child
    // threads. Their own evidence can carry an inherited key.
    let mut candidates = every_session(store)?;
    let mut query = ai_hist::CatalogQuery::default();
    query.scope = ai_hist::SessionScope::All;
    for row in store.sessions(query) {
        let row = row?;
        if !matches!(row.source, ai_hist::Source::Cursor | ai_hist::Source::Grok)
            && crate::source::canonical_project(&row).is_none()
        {
            candidates.remove(&SessionIdentity::new(row.source.as_str(), row.session_id));
        }
    }
    changed.extend(candidates);
    Ok(())
}

/// The store database the ledger was last ingested from.
pub(crate) fn ingested_store(ledger: &Ledger) -> Option<PathBuf> {
    cursors(ledger)?.get(STORE_KEY)?.as_str().map(PathBuf::from)
}

/// The sessions an earlier ingest left with a trailing task pending.
pub(super) fn pending(ledger: &Ledger) -> BTreeSet<SessionIdentity> {
    let Some(Value::Array(entries)) = cursors(ledger).and_then(|c| c.get(PENDING_KEY).cloned())
    else {
        return BTreeSet::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let [source, session] = entry.as_array()?.as_slice() else {
                return None;
            };
            Some(SessionIdentity::new(source.as_str()?, session.as_str()?))
        })
        .collect()
}

fn pending_json(pending: &BTreeSet<SessionIdentity>) -> Value {
    pending
        .iter()
        .map(|s| json!([s.source_name, s.session_id]))
        .collect()
}

/// Where an ingest left the ledger: the change-feed position it read up
/// to, the store it read, and the sessions still pending.
pub(super) fn store(
    ledger: &mut Ledger,
    watermark: Watermark,
    store_db: &Path,
    pending: &BTreeSet<SessionIdentity>,
) -> anyhow::Result<()> {
    let mut cursors = cursors(ledger)
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    cursors[KEY] = json!(watermark);
    cursors[SOURCES_PROJECTS_KEY] = json!(true);
    cursors[TURN_SCOPE_KEY] = json!(true);
    cursors[STORE_KEY] = json!(store_db);
    cursors[PENDING_KEY] = pending_json(pending);
    ledger.write_cursors(&cursors.to_string())?;
    Ok(())
}

/// Whether every session the ledger holds was checked for history it
/// copied from a session it descends from. A ledger written before burn
/// retired such copies was not.
pub(super) fn copies_checked(ledger: &Ledger) -> bool {
    cursors(ledger).is_some_and(|c| c.get(COPIES_KEY) == Some(&json!(true)))
}

/// Record that every session the ledger holds was checked for copied
/// history.
pub(super) fn mark_copies_checked(ledger: &mut Ledger) -> anyhow::Result<()> {
    let mut cursors = cursors(ledger)
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    cursors[COPIES_KEY] = json!(true);
    ledger.write_cursors(&cursors.to_string())?;
    Ok(())
}

/// Name `store_db` as the ledger's store and `pending` as its pending
/// sessions, keeping its watermark.
pub(super) fn remember(
    ledger: &mut Ledger,
    store_db: &Path,
    pending: &BTreeSet<SessionIdentity>,
) -> anyhow::Result<()> {
    let mut cursors = cursors(ledger)
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let before = cursors.clone();
    cursors[STORE_KEY] = json!(store_db);
    cursors[PENDING_KEY] = pending_json(pending);
    if cursors != before {
        ledger.write_cursors(&cursors.to_string())?;
    }
    Ok(())
}

/// The sessions the store changed after `from`, and the head they were read
/// up to. Without a usable `from`, every session the store holds.
pub(super) fn changed_since(
    store: &SessionStore,
    from: Option<Watermark>,
) -> anyhow::Result<(BTreeSet<SessionIdentity>, Watermark)> {
    if let Some(from) = from {
        let query = ChangeQuery::default()
            .kinds(KINDS)
            .batch(ai_hist::MAX_CHANGE_BATCH);
        match store.changes_since(from, query) {
            Ok(changes) => return drain(changes),
            Err(ai_hist::Error::WatermarkAheadOfStore(_)) => {}
            Err(error) => return Err(error.into()),
        }
    }
    // The head is read before the walk: a session written during it is
    // read again next time rather than missed.
    let head = store.head_revision()?;
    Ok((every_session(store)?, head))
}

fn drain(mut changes: ai_hist::Changes) -> anyhow::Result<(BTreeSet<SessionIdentity>, Watermark)> {
    let mut sessions = BTreeSet::new();
    for change in changes.by_ref() {
        let change = change?;
        if !change.session_id.is_empty() {
            sessions.insert(SessionIdentity::new(change.source_name, change.session_id));
        }
    }
    Ok((sessions, changes.head()))
}

fn every_session(store: &SessionStore) -> anyhow::Result<BTreeSet<SessionIdentity>> {
    let mut sessions = BTreeSet::new();
    let mut after: Option<SessionIdentity> = None;
    loop {
        let mut query = IdentityQuery::default().limit(PAGE);
        if let Some(last) = after.take() {
            query = query.after(last);
        }
        let page = store.session_identities(query)?;
        let Some(last) = page.last().cloned() else {
            return Ok(sessions);
        };
        sessions.extend(page);
        after = Some(last);
    }
}

const PAGE: usize = 10_000;
