//! Resolve opaque message ids before filtering the ledger.
use super::tests::make_turn;
use super::*;
use crate::ledger::{Ledger, Query};
use crate::reader::SourceKind;
use tempfile::TempDir;

fn range_stamp(key: &str, session: Option<&str>, from: Option<&str>, to: Option<&str>) -> Stamp {
    Stamp::new(
        "2026-01-01T00:00:00Z",
        StampSelector {
            session_id: session.map(String::from),
            range: Some(MessageRange {
                from_message_id: from.map(String::from),
                to_message_id: to.map(String::from),
                ..Default::default()
            }),
            ..Default::default()
        },
        Enrichment::from([(key.to_string(), "yes".to_string())]),
    )
    .unwrap()
}

fn open(tmp: &TempDir) -> Ledger {
    Ledger::open(
        &tmp.path().join("burn.sqlite"),
        &tmp.path().join("content.sqlite"),
    )
    .unwrap()
}

fn matching(ledger: &Ledger, key: &str) -> Vec<String> {
    let query = Query {
        enrichment: Some(Enrichment::from([(key.to_string(), "yes".to_string())])),
        ..Query::default()
    };
    ledger
        .query_turns(&query)
        .unwrap()
        .into_iter()
        .map(|t| t.turn.message_id)
        .collect()
}

#[test]
fn reopening_an_existing_ledger_indexes_message_endpoints() {
    let tmp = TempDir::new().unwrap();
    let mut ledger = open(&tmp);
    ledger
        .append_turns(&[make_turn("s", "first", "1"), make_turn("s", "last", "2")])
        .unwrap();
    ledger
        .conns
        .burn
        .execute_batch("DROP INDEX IF EXISTS idx_turns_message")
        .unwrap();
    drop(ledger);

    let ledger = open(&tmp);
    let sql = format!("EXPLAIN QUERY PLAN {}", MessageSpan::ENDPOINTS);
    let mut stmt = ledger.conns.burn.prepare(&sql).unwrap();
    let details = stmt
        .query_map(rusqlite::params!["first", "last", None::<&str>], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(
        details
            .iter()
            .any(|line| line.contains("idx_turns_message")),
        "{details:?}"
    );
    assert!(
        !details.iter().any(|line| line.starts_with("SCAN ")),
        "{details:?}"
    );
}

#[test]
fn overlap_checks_include_ties_and_future_messages_but_exclude_distinct_sessions() {
    let tmp = TempDir::new().unwrap();
    let mut ledger = open(&tmp);
    ledger
        .append_turns(&[
            make_turn("s", "earlier", "0"),
            make_turn("s", "one", "1"),
            make_turn("t", "other", "1"),
        ])
        .unwrap();
    let overlaps = |a: &Stamp, b: &Stamp| share_turn(&ledger.conns.burn, a, b).unwrap();
    let mut first = range_stamp("a", None, Some("one"), None);
    let mut other = range_stamp("b", None, Some("other"), None);
    assert!(!overlaps(&first, &other));
    other.selector.session_id = Some("t".into());
    other.selector.range = None;
    assert!(!overlaps(&first, &other));
    other.selector.session_id = Some("s".into());
    assert!(overlaps(&first, &other));
    let mut point = other.clone();
    point.selector.message_id = Some("one".into());
    assert!(overlaps(&first, &point));
    point.selector.message_id = Some("earlier".into());
    assert!(!overlaps(&first, &point));
    point.selector.message_id = Some("later".into());
    assert!(overlaps(&point, &first));
    let missing = range_stamp("future", None, Some("unseen"), Some("later"));
    assert!(overlaps(&missing, &other));

    first.selector.range.as_mut().unwrap().to_ts = Some("2".into());
    for (start, expected) in [("1", true), ("2", true), ("3", false)] {
        other.selector.range = Some(MessageRange {
            from_ts: Some(start.into()),
            ..Default::default()
        });
        assert_eq!(overlaps(&first, &other), expected);
        assert_eq!(overlaps(&other, &first), expected);
    }
}

#[test]
fn ranges_are_inclusive_in_session_order_even_across_timestamp_ties_and_filter_windows() {
    let tmp = TempDir::new().unwrap();
    let mut ledger = open(&tmp);
    let mut interleaved = make_turn("s", "other-source", "2");
    interleaved.source = SourceKind::Codex;
    let mut last = make_turn("s", "a", "2");
    last.usage.input = 42;
    ledger
        .append_turns(&[
            make_turn("s", "before", "0"),
            make_turn("s", "z", "1"),
            make_turn("other-session", "foreign", "2"),
            interleaved,
            make_turn("s", "m", "2"),
            last,
            make_turn("s", "after", "3"),
        ])
        .unwrap();

    let full = range_stamp("full", None, Some("z"), Some("a"));
    let mut constrained = range_stamp("constrained", Some("s"), Some("z"), Some("a"));
    constrained.selector.range.as_mut().unwrap().from_ts = Some("2".into());
    constrained.selector.message_id = Some("m".into());
    for stamp in [
        full.clone(),
        constrained,
        range_stamp("single", None, Some("m"), Some("m")),
        range_stamp("start", Some("s"), Some("m"), None),
        range_stamp("end", None, None, Some("m")),
    ] {
        ledger.append_stamp(&stamp).unwrap();
    }

    assert_eq!(matching(&ledger, "full"), ["z", "m", "a"]);
    assert_eq!(matching(&ledger, "single"), ["m"]);
    assert_eq!(matching(&ledger, "constrained"), ["m"]);
    assert_eq!(matching(&ledger, "start"), ["m", "a", "after"]);
    assert_eq!(matching(&ledger, "end"), ["before", "z", "m"]);

    let query = Query {
        since: Some("2".into()),
        until: Some("2".into()),
        enrichment: Some(full.enrichment),
        ..Query::default()
    };
    let scoped = ledger
        .query_turns_in_sessions(&query, &["s".into(), "other-session".into()])
        .unwrap();
    assert_eq!(scoped, ledger.query_turns(&query).unwrap());
    assert_eq!(
        scoped
            .iter()
            .map(|t| t.turn.message_id.as_str())
            .collect::<Vec<_>>(),
        ["m", "a"]
    );
}

#[test]
fn missing_reversed_cross_session_or_ambiguous_bounds_never_broaden_a_stamp() {
    let tmp = TempDir::new().unwrap();
    let mut ledger = open(&tmp);
    ledger
        .append_turns(&[
            make_turn("first", "shared", "1"),
            make_turn("first", "end", "2"),
            make_turn("second", "shared", "3"),
            make_turn("second", "foreign", "4"),
        ])
        .unwrap();
    for stamp in [
        range_stamp("wrong-session", Some("first"), Some("foreign"), None),
        range_stamp("reversed", None, Some("end"), Some("shared")),
        range_stamp("cross", None, Some("end"), Some("foreign")),
        range_stamp("ambiguous", None, Some("shared"), None),
        range_stamp("future", Some("first"), Some("end"), Some("later")),
    ] {
        ledger.append_stamp(&stamp).unwrap();
    }
    let all = ledger.query_turns(&Query::default()).unwrap();
    assert!(all.iter().all(|row| row.enrichment.is_empty()));
    let scoped = ledger.query_turns(&Query::for_session("first")).unwrap();
    assert!(scoped.iter().all(|row| row.enrichment.is_empty()));

    ledger
        .append_stamp(&range_stamp(
            "explicit",
            Some("second"),
            Some("shared"),
            None,
        ))
        .unwrap();
    ledger
        .append_turns(&[make_turn("first", "later", "5")])
        .unwrap();
    assert_eq!(matching(&ledger, "explicit"), ["shared", "foreign"]);
    assert_eq!(matching(&ledger, "future"), ["end", "later"]);
    assert!(matching(&ledger, "ambiguous").is_empty());
}
