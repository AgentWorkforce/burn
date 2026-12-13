//! Delegated subagents billed with the session that spawned them.

use std::path::Path;

use ai_hist::{ProviderRoots, SessionIdentity, SessionRef, SessionStore, StoreOptions};

use super::*;
use crate::analyze::pricing::load_builtin_pricing;
use crate::query_verbs::subagent_tree_for_session;
use crate::reader::Harness;
use crate::session_metrics::turn_total_tokens;
use crate::source::fixtures::fixtures_root;
use crate::source::locate::{discover, read_evidence, HistoryStoreOptions};
use crate::source::stage::stage_path;
use crate::{analyze_session, AnalyzeSessionOptions, SessionLocator};

/// The root evidence of a staged transcript and its delegated children.
fn load(harness: Harness, path: &Path) -> (SessionEvidence, Vec<SessionEvidence>) {
    let staged = stage_path(harness, path).unwrap();
    let store = staged.open_store().unwrap();
    let reference = staged.hydrate(&store).unwrap();
    let root = read_evidence(&store, &reference).unwrap();
    let children = delegated_children(&store, &root).unwrap();
    (root, children)
}

fn sidecar_session() -> (SessionEvidence, Vec<SessionEvidence>) {
    load(
        Harness::ClaudeCode,
        &fixtures_root().join("claude-sidecars/sidecar-session.jsonl"),
    )
}

#[test]
fn subagent_turns_are_billed_once_as_turns_of_the_root_session() {
    let (root, children) = sidecar_session();
    let ids: Vec<&str> = children
        .iter()
        .map(|c| c.session.session_id.as_str())
        .collect();
    assert_eq!(ids, ["a1", "a2"]);
    let records = records_with_children(&root, &children, &Billing::settled());
    let turns: Vec<(&str, u64, Option<&str>, Option<&str>)> = records
        .turns
        .iter()
        .map(|t| {
            let sub = t.subagent.as_ref();
            (
                t.message_id.as_str(),
                t.turn_index,
                sub.and_then(|s| s.agent_id.as_deref()),
                sub.and_then(|s| s.parent_agent_id.as_deref()),
            )
        })
        .collect();
    assert_eq!(
        turns,
        [
            ("msg_main_1", 0, None, None),
            ("msg_main_2", 1, None, None),
            ("msg_sub1_1", 2, Some("a1"), Some("sidecar-session")),
            ("msg_sub1_2", 3, Some("a1"), Some("sidecar-session")),
            ("msg_sub2_1", 4, Some("a2"), Some("a1")),
        ]
    );
    assert!(records
        .turns
        .iter()
        .all(|t| t.session_id == "sidecar-session"));
    let reviewer = records.turns[4].subagent.as_ref().unwrap();
    assert_eq!(reviewer.parent_tool_use_id.as_deref(), Some("toolu_review"));
    assert_eq!(reviewer.subagent_type.as_deref(), Some("code-reviewer"));
    assert_eq!(reviewer.description.as_deref(), Some("Review the map"));
    assert!(records
        .content
        .iter()
        .all(|c| c.session_id == "sidecar-session"));
    assert!(records
        .user_turns
        .iter()
        .all(|u| u.session_id == "sidecar-session"));
    assert_eq!(records.request_id_lookup.len(), 5);
}

#[test]
fn a_grandchild_nests_under_the_subagent_that_spawned_it() {
    let (root, children) = sidecar_session();
    let records = records_with_children(&root, &children, &Billing::settled());
    let edges: Vec<(&str, Option<&str>, Option<&str>)> = records
        .relationships
        .iter()
        .filter(|r| r.relationship_type == RelationshipType::Subagent)
        .map(|r| {
            (
                r.session_id.as_str(),
                r.related_session_id.as_deref(),
                r.agent_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        edges,
        [
            ("sidecar-session", Some("sidecar-session"), Some("a1")),
            ("sidecar-session", Some("a1"), Some("a2")),
        ]
    );

    let pricing = load_builtin_pricing();
    let tree = subagent_tree_for_session(
        &records.turns,
        &records.relationships,
        &pricing,
        "sidecar-session",
    )
    .unwrap();
    let total: u64 = records.turns.iter().map(turn_total_tokens).sum();
    assert_eq!(tree.cumulative_turns, 5);
    assert_eq!(tree.cumulative_tokens, total);
    assert_eq!(tree.self_tokens, 120 + 260);
    let explore = &tree.children[0];
    assert_eq!(explore.node_id, "a1");
    assert_eq!(explore.self_turns, 2);
    assert_eq!(explore.self_tokens, 330 + 440);
    let reviewer = &explore.children[0];
    assert_eq!(reviewer.node_id, "a2");
    assert_eq!(reviewer.label, "code-reviewer");
    assert_eq!(reviewer.cumulative_tokens, 225);
    let costs = [tree.self_cost, explore.self_cost, reviewer.self_cost];
    let sum: f64 = costs.iter().map(|c| c.expect("priced")).sum();
    assert!((tree.cumulative_cost.unwrap() - sum).abs() < 1e-12);
}

#[test]
fn analyze_bills_subagents_and_pairs_them_into_the_flow() {
    let analysis = analyze_session(AnalyzeSessionOptions::new(SessionLocator::Path {
        harness: Harness::ClaudeCode,
        path: fixtures_root().join("claude-sidecars/sidecar-session.jsonl"),
    }))
    .unwrap();
    let metrics = analysis.metrics.data().unwrap();
    assert_eq!(metrics.turn_count, 5);
    assert_eq!(metrics.usage.total_tokens, 120 + 260 + 330 + 440 + 225);
    let flow = analysis.flow.data().unwrap();
    assert_eq!((flow.turns, flow.subagents), (2, 2));
    let tree = analysis.subagents.data().unwrap();
    assert_eq!(tree.children[0].children[0].node_id, "a2");
}

#[test]
fn a_session_without_subagents_is_unchanged() {
    let (root, children) = load(
        Harness::ClaudeCode,
        &fixtures_root().join("claude/simple-turn.jsonl"),
    );
    assert!(children.is_empty());
    let value = |r: &SessionRecords| serde_json::to_value(r).unwrap();
    assert_eq!(
        value(&records_with_children(
            &root,
            &children,
            &Billing::settled()
        )),
        value(&records_from_evidence(&root, &Billing::settled()))
    );
}

/// A Codex install holding a parent rollout and the subagent thread it
/// spawned.
fn codex_install(home: &Path) -> SessionStore {
    let roots = ProviderRoots::from_home(
        home.to_path_buf(),
        home.join(".local/share/opencode/opencode.db"),
    );
    let day = roots.codex.join("sessions/2026/04/23");
    std::fs::create_dir_all(&day).unwrap();
    for (fixture, name) in [
        ("with-spawn-agent.jsonl", "rollout-parent.jsonl"),
        (
            "../codex-delegated/subagent-child.jsonl",
            "rollout-child.jsonl",
        ),
    ] {
        std::fs::copy(fixtures_root().join("codex").join(fixture), day.join(name)).unwrap();
    }
    let mut options = StoreOptions::default();
    options.db_path = Some(home.join("ai-history.db"));
    options.roots = Some(roots);
    SessionStore::open(options).unwrap()
}

#[test]
fn a_codex_child_thread_is_not_folded_into_its_parent() {
    let home = tempfile::tempdir().unwrap();
    let store = codex_install(home.path());
    discover(&store, Source::Codex).unwrap();
    let parent = SessionRef::id(Source::Codex, "sess_spawn_1");
    store.hydrate(&parent, Default::default()).unwrap();
    let root = read_evidence(&store, &parent).unwrap();
    // relayhistory reaches the child through delegation; burn bills it as
    // its own session.
    let reached = store
        .delegated_descendants(&[SessionIdentity::new("codex", "sess_spawn_1")])
        .unwrap();
    assert_eq!(reached, [SessionIdentity::new("codex", "agent_inv_42")]);
    let children = delegated_children(&store, &root).unwrap();
    assert!(children.is_empty());
    let records = records_with_children(&root, &children, &Billing::settled());
    assert_eq!(records.turns.len(), 1);
    assert!(records.turns.iter().all(|t| t.session_id == "sess_spawn_1"));
}

#[test]
fn a_codex_child_rollout_analyzes_by_path_as_its_own_session() {
    let analysis = analyze_session(AnalyzeSessionOptions::new(SessionLocator::Path {
        harness: Harness::Codex,
        path: fixtures_root().join("codex-delegated/subagent-child.jsonl"),
    }))
    .unwrap();
    assert_eq!(analysis.session.session_id, "agent_inv_42");
    assert_eq!(analysis.metrics.data().unwrap().turn_count, 1);
}

#[test]
fn a_codex_child_thread_analyzes_by_id_from_a_fresh_store() {
    let home = tempfile::tempdir().unwrap();
    drop(codex_install(home.path()));
    let mut options = AnalyzeSessionOptions::new(SessionLocator::Id {
        harness: Harness::Codex,
        session_id: "agent_inv_42".into(),
    });
    options.store = HistoryStoreOptions {
        db_path: Some(home.path().join("ai-history.db")),
        home: Some(home.path().to_path_buf()),
    };
    let analysis = analyze_session(options).unwrap();
    assert_eq!(analysis.session.session_id, "agent_inv_42");
    assert_eq!(analysis.metrics.data().unwrap().turn_count, 1);
}

#[test]
fn a_child_hangs_off_the_delegation_edge_that_spawned_it() {
    let (root, mut children) = sidecar_session();
    let a1 = &mut children[0];
    let spawn = a1
        .relationships
        .iter()
        .find(|r| r.side == RelationshipSide::Child && r.relationship == "delegated")
        .cloned()
        .unwrap();
    let mut local = spawn.clone();
    local.relationship = "materialized_local".to_string();
    local.child_agent_type = Some("Local".to_string());
    let mut grandchild = spawn.clone();
    grandchild.side = RelationshipSide::Parent;
    grandchild.parent_session_id = "a1".to_string();
    grandchild.child_session_id = Some("g1".to_string());
    grandchild.child_agent_type = Some("Grand".to_string());
    a1.relationships.insert(0, local);
    a1.relationships.insert(0, grandchild);
    let records = records_with_children(&root, &children, &Billing::settled());
    let types: Vec<Option<&str>> = records
        .turns
        .iter()
        .filter_map(|t| t.subagent.as_ref())
        .filter(|s| s.agent_id.as_deref() == Some("a1"))
        .map(|s| s.subagent_type.as_deref())
        .collect();
    assert!(!types.is_empty());
    assert!(
        types
            .iter()
            .all(|t| *t == spawn.child_agent_type.as_deref()),
        "{types:?}"
    );
}

#[test]
fn a_child_spawned_from_outside_the_tree_hangs_under_the_root() {
    let (root, mut children) = sidecar_session();
    for edge in &mut children[1].relationships {
        if edge.side == RelationshipSide::Child {
            edge.parent_session_id = "not-loaded".to_string();
        }
    }
    let records = records_with_children(&root, &children, &Billing::settled());
    let parents: Vec<Option<&str>> = records
        .turns
        .iter()
        .filter_map(|t| t.subagent.as_ref())
        .filter(|s| s.agent_id.as_deref() == Some("a2"))
        .map(|s| s.parent_agent_id.as_deref())
        .collect();
    assert!(!parents.is_empty());
    assert!(
        parents.iter().all(|p| *p == Some("sidecar-session")),
        "{parents:?}"
    );
}

#[test]
fn a_childs_request_ids_are_keyed_under_the_root_session() {
    let (root, children) = sidecar_session();
    let records = records_with_children(&root, &children, &Billing::settled());
    let child_turns: std::collections::HashSet<&str> = records
        .turns
        .iter()
        .filter(|t| t.subagent.is_some())
        .map(|t| t.message_id.as_str())
        .collect();
    let child_keys: Vec<&str> = records
        .request_id_lookup
        .keys()
        .filter(|k| child_turns.contains(k.message_id.as_str()))
        .map(|k| k.session_id.as_str())
        .collect();
    assert!(!child_keys.is_empty());
    assert!(
        child_keys.iter().all(|s| *s == "sidecar-session"),
        "{child_keys:?}"
    );
}

#[test]
fn fold_child_finds_the_first_main_turn_with_project_evidence() {
    let (root, children) = sidecar_session();
    let billing = Billing::settled();
    let child = &children[0];
    let sub = subagent_of(child, &HashSet::new(), &root.session.session_id).unwrap();
    let mut records = records_from_evidence(&root, &billing);
    records.turns[0].project = None;
    records.turns[0].project_key = None;
    records.turns[1].project = Some("/repo".into());
    records.turns[1].project_key = Some("github.com/example/root".into());
    let mut sidechain = records.turns[1].clone();
    sidechain.subagent = Some(sub.clone());
    sidechain.project_key = Some("github.com/example/other".into());
    records.turns.insert(1, sidechain);
    let before = records.turns.len();
    fold_child(
        &mut records,
        &root.session.session_id,
        sub,
        records_from_evidence(child, &billing),
    );
    assert!(records.turns.len() > before);
    for turn in &records.turns[before..] {
        assert_eq!(turn.project.as_deref(), Some("/repo"));
        assert_eq!(turn.project_key.as_deref(), Some("github.com/example/root"));
    }
}

#[test]
fn captured_project_survives_local_remote_changes() {
    let (mut root, _) = sidecar_session();
    let dir = tempfile::tempdir().unwrap();
    let git = dir.path().join(".git");
    std::fs::create_dir(&git).unwrap();
    std::fs::write(
        git.join("config"),
        "[remote \"origin\"]\nurl = git@github.com:local/other.git\n",
    )
    .unwrap();
    let cwd = dir.path().display().to_string();
    root.session.cwd = Some(cwd.clone());
    let nested = dir.path().join("src");
    std::fs::create_dir(&nested).unwrap();
    let nested = nested.display().to_string();
    root.session.project_key = Some("github.com/example/root".into());
    for working_dir in [cwd, nested] {
        for message in &mut root.messages {
            message.cwd = Some(working_dir.clone());
        }
        for (method, expected) in [
            ("remote", "github.com/example/root"),
            ("inherited", "github.com/example/root"),
            ("path", "github.com/local/other"),
        ] {
            root.session.project_key_method = Some(method.into());
            let records = records_from_evidence(&root, &Billing::settled());
            assert_eq!(records.turns[0].project_key.as_deref(), Some(expected));
            assert_eq!(
                records.turns[0].project.as_deref(),
                Some(working_dir.as_str())
            );
        }
    }

    // A checkout with no remaining origin still has a shared Git directory.
    let detached = tempfile::tempdir().unwrap();
    std::fs::create_dir(detached.path().join(".git")).unwrap();
    let path = detached.path().display().to_string();
    root.session.cwd = Some(path.clone());
    root.session.project_key_method = Some("remote".into());
    for current in [format!("{path}/"), format!("{path}/src")] {
        for message in &mut root.messages {
            message.cwd = Some(current.clone());
        }
        let records = records_from_evidence(&root, &Billing::settled());
        assert_eq!(records.turns[0].project_key, root.session.project_key);
    }

    // Some stores only expose the working directory on messages.
    root.session.cwd = None;
    root.session.project_key_method = Some("remote".into());
    let last = root
        .messages
        .iter_mut()
        .rev()
        .find(|m| m.role == ai_hist::Role::Assistant)
        .unwrap();
    let scratch = tempfile::tempdir().unwrap();
    last.cwd = Some(scratch.path().display().to_string());
    let records = records_from_evidence(&root, &Billing::settled());
    assert_eq!(records.turns[0].project_key, root.session.project_key);
    assert_eq!(records.turns[1].project_key, None);
}
