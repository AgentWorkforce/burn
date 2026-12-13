//! A tool result can be paid for after the session changes projects.
//! Keep the original session chronology through attribution. Only then
//! group tool charges by caller and remaining spend by paying project.

use super::*;
use crate::analyze::hotspots::{
    attribute_with_remainders, HotspotsResult as Charges, SessionTotals, ToolAttribution,
};
use crate::reader::UserTurnBlockKind;
use indexmap::IndexMap;

#[derive(Default)]
struct Project {
    sessions: IndexMap<String, SessionTotals>,
    calls: Vec<ToolAttribution>,
}

impl Project {
    fn session(&mut self, id: &str) -> &mut SessionTotals {
        self.sessions
            .entry(id.to_owned())
            .or_insert_with(|| SessionTotals {
                session_id: id.to_owned(),
                grand_cost: 0.0,
                attributed_cost: 0.0,
                unattributed_cost: 0.0,
                attribution_method: AttributionMethod::EvenSplit,
            })
    }

    fn finish(self) -> Charges {
        let mut attributed_total = 0.0;
        let mut unattributed_total = 0.0;
        let mut session_totals: Vec<_> = self.sessions.into_values().collect();
        for session in &mut session_totals {
            session.grand_cost = session.attributed_cost + session.unattributed_cost;
            attributed_total += session.attributed_cost;
            unattributed_total += session.unattributed_cost;
        }
        Charges {
            attributions: self.calls,
            session_totals,
            grand_total: attributed_total + unattributed_total,
            attributed_total,
            unattributed_total,
        }
    }
}

pub(super) fn shared_session_charges(
    handle: &LedgerHandle,
    turns: &[TurnRecord],
    q: &Query,
    pricing: &PricingTable,
) -> Result<HashMap<String, Charges>> {
    let mut first = HashMap::new();
    let shared = turns.iter().any(|t| {
        *first
            .entry((t.source, &t.session_id))
            .or_insert_with(|| project_label(t))
            != project_label(t)
    });
    if !shared {
        return Ok(HashMap::new());
    }
    let mut sources = IndexMap::<_, Vec<_>>::new();
    for t in turns.iter().filter(|t| turn_passes_hotspots_coverage(t)) {
        sources.entry(t.source).or_default().push(t.clone());
    }
    let mut projects = HashMap::<String, Project>::new();
    for turns in sources.into_values() {
        let (mut users, mut events) = slice_side_records(handle, &turns, q.since.as_deref())?;
        compute::retain_project_records(&turns, &mut users, &mut events);
        let user_turns = group_by_session(&users, |u| &u.session_id, None);
        let tool_events = group_by_session(&events, |e| &e.session_id, None);
        let charges = attribute_with_remainders(
            &turns,
            &AnalyzeHotspotsOptions {
                pricing,
                content_by_session: None,
                user_turns_by_session: Some(&user_turns),
                tool_result_events_by_session: Some(&tool_events),
            },
            |turn, remainder| {
                let project = projects.entry(project_label(turn).to_owned()).or_default();
                project.session(&turn.session_id).unattributed_cost += remainder;
            },
        );
        // Size evidence in one project cannot upgrade a different project's
        // attribution method, even in a shared session.
        let sized: HashSet<_> = users
            .iter()
            .flat_map(|user| {
                user.blocks
                    .iter()
                    .filter(|b| b.kind == UserTurnBlockKind::ToolResult)
                    .filter_map(|b| Some((user.session_id.as_str(), b.tool_use_id.as_deref()?)))
            })
            .collect();
        for call in charges.attributions {
            let label = call
                .project_key
                .as_deref()
                .or(call.project.as_deref())
                .unwrap_or("(unknown project)");
            let project = projects.entry(label.to_owned()).or_default();
            let session = project.session(&call.session_id);
            session.attributed_cost += call.total_cost;
            if sized.contains(&(call.session_id.as_str(), call.tool_use_id.as_str())) {
                session.attribution_method = AttributionMethod::Sized;
            }
            project.calls.push(call);
        }
    }
    Ok(projects
        .into_iter()
        .map(|(name, p)| (name, p.finish()))
        .collect())
}
