//! Rebuild the records of changed sessions and append them to the ledger.
//!
//! A change names the session a record is stored under. For a Claude
//! subagent that is its own agent id, but burn bills a subagent with the
//! session that spawned it, so a change there rebuilds the root session it
//! belongs to (with every delegated child folded in). Codex child threads
//! and OpenCode child sessions are sessions of their own in burn.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use ai_hist::SessionStore;
use ai_hist::{DiscoveryState, SessionEvidence, SessionIdentity, SessionRef, Source};

use super::pending_stamps::{
    resolve_pending_stamps_for_session_in, PendingStampHarness, PendingStampSessionCandidate,
};
use super::IngestReport;
use crate::ledger::Ledger;
use crate::reader::{ContentStoreMode, SourceKind, TurnRecord};
use crate::source::SessionRecords;
use crate::source::{
    delegated_children, records_from_evidence, records_query, records_with_children, source_kind,
    Billing,
};

pub(super) struct ImportContext<'a> {
    pub content_mode: ContentStoreMode,
    pub ledger_home: Option<&'a Path>,
    /// The moment sessions are read at: an open trailing Codex task is
    /// billed once its rollout has been quiet long enough before it.
    pub now_ms: i64,
}

pub(super) struct Imported {
    pub report: IngestReport,
    /// Every session landed; the watermark may advance past them.
    pub complete: bool,
    /// Sessions that landed with a trailing task still pending.
    pub pending: BTreeSet<SessionIdentity>,
    /// Sessions that landed with nothing pending.
    pub settled: BTreeSet<SessionIdentity>,
}

pub(super) fn import_sessions(
    ledger: &mut Ledger,
    store: &SessionStore,
    ctx: &ImportContext<'_>,
    changed: BTreeSet<SessionIdentity>,
) -> anyhow::Result<Imported> {
    let mut imported = Imported {
        report: IngestReport::empty(),
        complete: true,
        pending: BTreeSet::new(),
        settled: BTreeSet::new(),
    };
    for session in billed_sessions(store, changed)? {
        match import_one(ledger, store, ctx, &session) {
            Ok((report, pending)) => {
                imported.report.merge(&report);
                let bucket = if pending {
                    &mut imported.pending
                } else {
                    &mut imported.settled
                };
                bucket.insert(session);
            }
            Err(error) => {
                eprintln!(
                    "[burn] skipping {} session {}: {error:#}",
                    session.source_name, session.session_id
                );
                imported.complete = false;
            }
        }
    }
    Ok(imported)
}

/// The sessions burn bills the changed ones under: a Claude subagent's root
/// session in place of the subagent, every other session as itself (one
/// of a source burn does not account for imports nothing).
fn billed_sessions(
    store: &SessionStore,
    changed: BTreeSet<SessionIdentity>,
) -> anyhow::Result<BTreeSet<SessionIdentity>> {
    let mut billed = BTreeSet::new();
    for session in changed {
        match session.source() {
            Some(Source::Claude) => billed.extend(delegation_roots(store, session)?),
            Some(_) => {
                billed.insert(session);
            }
            None => {}
        }
    }
    Ok(billed)
}

/// The sessions at the top of `session`'s delegation chain; `session`
/// itself when nothing delegated to it.
fn delegation_roots(
    store: &SessionStore,
    session: SessionIdentity,
) -> anyhow::Result<Vec<SessionIdentity>> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut frontier = vec![session];
    while let Some(next) = frontier.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        let parents = store.delegated_by(&next)?;
        if parents.is_empty() {
            roots.push(next);
        } else {
            frontier.extend(parents);
        }
    }
    Ok(roots)
}

/// Append one session's new records; also whether a trailing task of it
/// is still pending.
fn import_one(
    ledger: &mut Ledger,
    store: &SessionStore,
    ctx: &ImportContext<'_>,
    session: &SessionIdentity,
) -> anyhow::Result<(IngestReport, bool)> {
    let unchanged = Ok((IngestReport::empty(), false));
    let Some((source, kind)) = session.source().and_then(|s| Some((s, source_kind(s)?))) else {
        return unchanged;
    };
    let reference = SessionRef::id(source, session.session_id.clone());
    let Some(evidence) = store.session(&reference, records_query())? else {
        return unchanged;
    };
    // A Claude subagent with no spawner on record has no session to be
    // billed with.
    if source == Source::Claude && evidence.session.discovery_state == DiscoveryState::Delegated {
        return unchanged;
    }
    let billing = Billing {
        grok_covered: Billing::grok_coverage(&evidence, || {
            store.hydrate(&reference, Default::default()).ok()
        }),
        now_ms: ctx.now_ms,
        billed: ledger.turn_message_ids(kind, &evidence.session.session_id)?,
    };
    let mut records = match source {
        Source::Claude => {
            let children = delegated_children(store, &evidence)?;
            records_with_children(&evidence, &children, &billing)
        }
        _ => records_from_evidence(&evidence, &billing),
    };
    // The evidence carries its text whatever the content mode: activity
    // classification and user-turn blocks are derived from it. The mode
    // decides only whether the text itself is kept.
    if ctx.content_mode != ContentStoreMode::Full {
        records.content.clear();
    }
    retire_copied_turns(
        ledger,
        kind,
        &evidence.session.session_id,
        &records,
        &billing.billed,
    )?;
    // Grok's unified log can arrive after a turn. Relayhistory then
    // replaces the turn's usage with the measured per-request breakdown.
    // Refresh held rows before adding the new ones to avoid billing both.
    if (source == Source::Grok && !billing.billed.is_empty())
        || (source == Source::Codex && ledger.awaits_request_accounting(&session.session_id)?)
    {
        ledger.rewrite_turns(&records.turns, &records.inferences())?;
    }
    if !billing.billed.is_empty() {
        ledger.refresh_projects(project_updates(&records, &evidence.session))?;
    }
    let mut report = IngestReport {
        scanned_sessions: 1,
        ..IngestReport::empty()
    };
    report.appended_turns = append_new_turns(ledger, &records, &billing.billed)?;
    if report.appended_turns > 0 {
        report.ingested_sessions = 1;
        report.applied_pending_stamps = resolve_stamps(ledger, ctx, &evidence, &records);
    }
    append_derived(ledger, &records)?;
    Ok((report, records.pending))
}

/// Only reconsider main turns when we have captured project evidence.
/// A folded child can also inherit its parent's path without a remote.
fn project_updates<'a>(
    records: &'a SessionRecords,
    session: &ai_hist::CatalogSession,
) -> impl Iterator<Item = &'a TurnRecord> {
    let canonical = crate::source::canonical_project(session).is_some();
    records.turns.iter().filter(move |t| {
        canonical || (t.subagent.is_some() && (t.project_key.is_some() || t.project.is_some()))
    })
}

/// Retire the turns a session holds that it copied from one it descends
/// from (a Codex fork or subagent replaying its parent's history): held by
/// that ancestor under the same id, and absent from the session's records,
/// which leave the copy out. A turn that is only absent stays billed.
fn retire_copied_turns(
    ledger: &mut Ledger,
    kind: SourceKind,
    session_id: &str,
    records: &SessionRecords,
    held: &HashSet<String>,
) -> anyhow::Result<()> {
    let rebuilt: HashSet<&str> = records
        .turns
        .iter()
        .map(|t| t.message_id.as_str())
        .collect();
    let absent: Vec<&String> = held
        .iter()
        .filter(|id| !rebuilt.contains(id.as_str()))
        .collect();
    if absent.is_empty() {
        return Ok(());
    }
    let mut copied = HashSet::new();
    for ancestor in ledger.ancestor_sessions(kind, session_id)? {
        let theirs = ledger.turn_message_ids(kind, &ancestor)?;
        copied.extend(
            absent
                .iter()
                .filter(|id| theirs.contains(id.as_str()))
                .map(|id| id.to_string()),
        );
    }
    if !copied.is_empty() {
        ledger.retire_turns(kind, session_id, &copied)?;
    }
    Ok(())
}

/// Append the turns the ledger does not hold yet. A session is rebuilt
/// whole on every change, so most of its turns are already there; they are
/// set aside by key up front rather than each re-offered to the insert.
fn append_new_turns(
    ledger: &mut Ledger,
    records: &SessionRecords,
    held: &HashSet<String>,
) -> anyhow::Result<usize> {
    let fresh: Vec<TurnRecord> = records
        .turns
        .iter()
        .filter(|t| !held.contains(&t.message_id))
        .cloned()
        .collect();
    Ok(ledger.append_turns(&fresh)?)
}

/// Fold any pending launcher stamp onto a session that just gained turns.
fn resolve_stamps(
    ledger: &mut Ledger,
    ctx: &ImportContext<'_>,
    evidence: &SessionEvidence,
    records: &SessionRecords,
) -> usize {
    let harness = match evidence.session.source {
        Source::Claude => PendingStampHarness::Claude,
        Source::Codex => PendingStampHarness::Codex,
        Source::OpenCode => PendingStampHarness::Opencode,
        Source::Cursor => PendingStampHarness::Cursor,
        Source::Grok => PendingStampHarness::Grok,
        // No launcher stamps a session it cannot name before spawn.
        _ => return 0,
    };
    let candidate = PendingStampSessionCandidate {
        harness,
        session_id: evidence.session.session_id.clone(),
        session_path: evidence.session.raw_path.clone(),
        session_mtime_ms: written_at_ms(evidence),
        cwd: evidence
            .session
            .cwd
            .clone()
            .or_else(|| records.turns.first().and_then(|t| t.project.clone())),
    };
    match resolve_pending_stamps_for_session_in(ledger, &candidate, ctx.ledger_home) {
        Ok(resolved) => resolved.applied,
        Err(err) => {
            eprintln!(
                "[burn] pending stamp resolution failed for {}: {err}",
                candidate.session_id
            );
            0
        }
    }
}

/// When the session was last written: its transcript's mtime, else its
/// last recorded activity.
fn written_at_ms(evidence: &SessionEvidence) -> Option<i64> {
    let modified = evidence
        .session
        .raw_path
        .as_deref()
        .and_then(|path| std::fs::metadata(path).ok()?.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    modified.or(evidence.session.last_activity_ms)
}

/// Append every record bucket beside the turns, plus one inference per
/// model request of them. Each append skips what the ledger already holds.
fn append_derived(ledger: &mut Ledger, records: &SessionRecords) -> anyhow::Result<()> {
    ledger.append_content(&records.content)?;
    ledger.append_compactions(&records.compactions)?;
    ledger.append_relationships(&records.relationships)?;
    ledger.append_tool_result_events(&records.tool_result_events)?;
    ledger.append_user_turns(&records.user_turns)?;
    ledger.append_inferences(&records.inferences())?;
    Ok(())
}
