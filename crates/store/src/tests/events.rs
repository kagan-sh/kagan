use std::time::{Duration, Instant};

use kg_domain::{EventKind, Order, Role, Timestamp, TurnOutcome};
use serde_json::json;

use super::{id, store, thread};
use crate::OpenTurn;
use crate::store::SeqRange;

#[test]
fn last_started_is_the_newest_started_event() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    assert_eq!(store.last_started(&id("thr_1")).unwrap(), None);
    store
        .append_events(&id("thr_1"), Timestamp(5), [EventKind::Started])
        .unwrap();
    store
        .append_events(
            &id("thr_1"),
            Timestamp(9),
            [EventKind::Started, EventKind::Idle],
        )
        .unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(12), [EventKind::Idle])
        .unwrap();
    assert_eq!(
        store.last_started(&id("thr_1")).unwrap(),
        Some(Timestamp(9))
    );
}

fn model(value: &str) -> EventKind {
    let names = [("sonnet", "Sonnet"), ("opus", "Opus")];
    EventKind::Options {
        options: vec![kg_domain::ThreadOption {
            id: "model".into(),
            name: "Model".into(),
            category: None,
            description: None,
            value: value.into(),
            values: names
                .iter()
                .map(|(value, name)| kg_domain::ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: None,
                })
                .collect(),
        }],
    }
}

#[test]
fn latest_options_is_the_newest_choice_of_that_agents_threads() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    let mut other = thread("thr_2", 2);
    other.provider = "codex".into();
    store.put_thread(&other).unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(5), [model("sonnet")])
        .unwrap();
    store
        .append_events(&id("thr_2"), Timestamp(9), [model("opus")])
        .unwrap();
    assert_eq!(
        store.latest_options("claude-code").unwrap().unwrap()[0].value,
        "sonnet",
        "another agent's newer choice is not this agent's"
    );
    store
        .append_events(&id("thr_1"), Timestamp(12), [model("opus")])
        .unwrap();
    assert_eq!(
        store.latest_options("claude-code").unwrap().unwrap()[0].value,
        "opus"
    );
    assert_eq!(store.latest_options("aider").unwrap(), None);
}

#[test]
fn events_number_per_thread_and_read_back() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.put_thread(&thread("thr_2", 1)).unwrap();
    let first = store
        .append_events(
            &id("thr_1"),
            Timestamp(1),
            [
                EventKind::Created,
                EventKind::Message {
                    role: Role::User,
                    text: "hi".into(),
                    message_id: None,
                    attachments: Vec::new(),
                },
            ],
        )
        .unwrap();
    let second = store
        .append_events(
            &id("thr_1"),
            Timestamp(2),
            [EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                error: None,
            }],
        )
        .unwrap();
    let other = store
        .append_events(&id("thr_2"), Timestamp(2), [EventKind::Created])
        .unwrap();
    assert_eq!(
        first
            .iter()
            .chain(&second)
            .map(|e| e.seq)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(other[0].seq, 1);

    let all = store
        .events(&id("thr_1"), SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert_eq!(all, [first, second.clone()].concat());
    assert_eq!(
        store
            .events(&id("thr_1"), SeqRange::ALL, Some(1), Order::Desc, None)
            .unwrap(),
        second
    );
    assert_eq!(
        store
            .events(&id("thr_1"), SeqRange::after(1), None, Order::Asc, None)
            .unwrap(),
        all[1..]
    );
}

#[test]
fn an_event_moves_the_threads_updated_at_and_never_back() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(40), [EventKind::Idle])
        .unwrap();
    assert_eq!(
        store.thread(&id("thr_1")).unwrap().unwrap().updated_at,
        Timestamp(40)
    );
    store
        .append_events(&id("thr_1"), Timestamp(30), [EventKind::Idle])
        .unwrap();
    assert_eq!(
        store.thread(&id("thr_1")).unwrap().unwrap().updated_at,
        Timestamp(40),
        "an event older than the last one moves nothing"
    );
}

#[test]
fn open_turn_is_the_turn_no_end_follows_with_its_unfinished_calls() {
    let mut store = store();
    let thread = thread("thr_1", 1);
    store.put_thread(&thread).unwrap();
    assert_eq!(store.open_turn(&thread.id).unwrap(), None);
    let call = |id: &str, status: kg_domain::ToolStatus| {
        EventKind::Tool(kg_domain::ToolCall {
            id: id.into(),
            status: Some(status),
            ..Default::default()
        })
    };
    store
        .append_events(
            &thread.id,
            Timestamp(1),
            [
                EventKind::TurnStarted,
                call("one", kg_domain::ToolStatus::Completed),
                call("two", kg_domain::ToolStatus::InProgress),
                call("three", kg_domain::ToolStatus::Pending),
            ],
        )
        .unwrap();
    assert_eq!(
        store.open_turn(&thread.id).unwrap(),
        Some(OpenTurn {
            last_at: Timestamp(1),
            calls: vec!["three".to_owned(), "two".to_owned()],
        })
    );
    store
        .append_events(
            &thread.id,
            Timestamp(2),
            [EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                error: None,
            }],
        )
        .unwrap();
    assert_eq!(store.open_turn(&thread.id).unwrap(), None);
}

#[test]
fn events_are_append_only() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(1), [EventKind::Created])
        .unwrap();
    for sql in [
        "UPDATE events SET at = 2",
        "DELETE FROM events WHERE seq = 1",
    ] {
        assert!(store.conn.execute(sql, []).is_err(), "{sql}");
    }
    assert!(
        store
            .append_events(&id("thr_missing"), Timestamp(1), [EventKind::Created])
            .is_err()
    );
}
#[test]
fn rewind_keeps_the_log_append_only_and_never_resurrects_discarded_turns() {
    let mut store = store();
    let thread = thread("thr_1", 1);
    store.put_thread(&thread).unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(1),
            [
                EventKind::Created,
                EventKind::TurnStarted,
                EventKind::TurnEnded {
                    outcome: kg_domain::TurnOutcome::Completed,
                    error: None,
                },
                EventKind::TurnStarted,
            ],
        )
        .unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(2),
            [EventKind::Rewound { before_seq: 4 }],
        )
        .unwrap();
    store
        .append_events(&thread.id, Timestamp(3), [EventKind::TurnStarted])
        .unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(4),
            [EventKind::Rewound { before_seq: 2 }],
        )
        .unwrap();
    let events = store
        .events(&thread.id, SeqRange::ALL, None, kg_domain::Order::Asc, None)
        .unwrap();
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        [1, 7]
    );
    let newest = store
        .events(
            &thread.id,
            SeqRange::after(1),
            Some(1),
            kg_domain::Order::Desc,
            None,
        )
        .unwrap();
    assert_eq!(
        newest.iter().map(|event| event.seq).collect::<Vec<_>>(),
        [7],
        "the limit counts the rows that are still current"
    );
    let raw: u64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(raw, 7);
    assert!(
        store
            .conn
            .execute("DELETE FROM events WHERE seq = 4", [])
            .is_err()
    );
}
// The range a rewind took back opens at its `beforeSeq` and closes at the rewind's own seq. Read
// the two ends in the other order and the range is empty, which brings the discarded turns back.
#[test]
fn a_rewind_hides_the_range_between_its_before_seq_and_its_own_seq() {
    let mut store = store();
    let thread = thread("thr_1", 1);
    store.put_thread(&thread).unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(1),
            [
                EventKind::Created,
                EventKind::Idle,
                EventKind::Idle,
                EventKind::Idle,
                EventKind::Idle,
            ],
        )
        .unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(2),
            [EventKind::Rewound { before_seq: 3 }],
        )
        .unwrap();
    let events = store
        .events(&thread.id, SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        [1, 2, 6],
        "the range opens at beforeSeq 3 and closes at the rewind at 6, so 3, 4 and 5 are gone"
    );
}

#[test]
fn a_kind_filter_keeps_one_type_newest_first_and_still_drops_a_rewind() {
    let mut store = store();
    let thread = thread("thr_1", 1);
    store.put_thread(&thread).unwrap();
    let message = |text: &str| EventKind::Message {
        role: Role::Agent,
        text: text.into(),
        message_id: None,
        attachments: Vec::new(),
    };
    store
        .append_events(
            &thread.id,
            Timestamp(1),
            [
                EventKind::Created,
                message("one"),
                EventKind::Idle,
                message("two"),
                message("hidden"),
                EventKind::Rewound { before_seq: 5 },
                message("three"),
            ],
        )
        .unwrap();
    let events = store
        .events(
            &thread.id,
            SeqRange::ALL,
            Some(2),
            Order::Desc,
            Some("message"),
        )
        .unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| (event.seq, event.kind.type_name()))
            .collect::<Vec<_>>(),
        [(7, "message"), (4, "message")],
        "the newest two messages, and the rewind still hides its own range"
    );
}

#[test]
fn old_experiment_rows_and_the_predict_setting_still_load() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.set_setting("predict", &json!(true)).unwrap();
    assert_eq!(store.setting("predict").unwrap(), Some(json!(true)));

    let predicted = EventKind::FilePredicted {
        path: "a.rs".into(),
        line: "renames it".into(),
    };
    store
        .append_events(&id("thr_1"), Timestamp(1), [predicted])
        .unwrap();
    let answered: EventKind = serde_json::from_value(json!({
        "type": "answered",
        "data": { "title": "Allow?", "option": "allow", "line": "because" }
    }))
    .unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(2), [answered])
        .unwrap();

    let events = store
        .events(&id("thr_1"), SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert!(matches!(
        &events[0].kind,
        EventKind::FilePredicted { path, line } if path == "a.rs" && line == "renames it"
    ));
    assert_eq!(
        events[1].kind,
        EventKind::Answered {
            title: "Allow?".into(),
            option: "allow".into(),
            fields: std::collections::BTreeMap::new(),
            // A row written before `text` existed keeps no words; the transcript falls back to
            // the option id rather than inventing a label.
            text: String::new(),
        }
    );
}

#[test]
fn endings_are_the_newest_ends_since_the_latest_start() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.put_thread(&thread("thr_2", 1)).unwrap();
    let exited = EventKind::Exited {
        code: Some(1),
        signal: None,
    };
    let failed = EventKind::Failed {
        error: Some("boom".into()),
    };
    store
        .append_events(
            &id("thr_1"),
            Timestamp(1),
            [EventKind::Started, EventKind::Stopped, EventKind::Started],
        )
        .unwrap();
    store
        .append_events(
            &id("thr_1"),
            Timestamp(2),
            [exited.clone(), EventKind::Idle, failed.clone()],
        )
        .unwrap();
    store
        .append_events(&id("thr_2"), Timestamp(1), [EventKind::Started])
        .unwrap();
    assert_eq!(
        store.endings().unwrap(),
        vec![(id("thr_1"), vec![failed, exited])]
    );
}

// Reading the `current_events` view asks, per row, whether a rewind took that row back, and no
// index answers it, so one read of a busy log walked every later event for every event: 4,000
// events took seconds. This is the guard that keeps a chat opening in one pass.
#[test]
fn a_five_thousand_event_log_reads_in_under_a_budget() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    let kinds = (0..5_000).map(|chunk| EventKind::Thought {
        text: format!("step {chunk} of the reasoning "),
        message_id: Some(format!("th{}", chunk / 100)),
    });
    store
        .append_events(&id("thr_1"), Timestamp(1), kinds)
        .unwrap();
    let started = Instant::now();
    let events = store
        .events(&id("thr_1"), SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    let read = started.elapsed();
    assert_eq!(events.len(), 5_000);
    assert!(
        read < Duration::from_millis(300),
        "a 5,000-event log read in {read:?}"
    );
}

#[test]
fn a_read_before_a_seq_pages_back_from_it() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(1), (0..6).map(|_| EventKind::Idle))
        .unwrap();
    let page = store
        .events(
            &id("thr_1"),
            SeqRange::before(5),
            Some(2),
            Order::Desc,
            None,
        )
        .unwrap();
    assert_eq!(
        page.iter().map(|event| event.seq).collect::<Vec<_>>(),
        [4, 3],
        "the page above the seq, newest first"
    );
}
