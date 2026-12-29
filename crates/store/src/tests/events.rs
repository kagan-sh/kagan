use std::time::{Duration, Instant};

use kg_domain::{EventKind, Order, Role, ThreadId, Timestamp, TurnOutcome};
use serde_json::json;

use super::{id, store, thread};
use crate::column::Text;
use crate::store::SeqRange;
use crate::{OpenTurn, Store};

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

// A rewind takes a start back, so the run it opened is not the one ends belong to.
#[test]
fn a_rewound_start_is_not_the_latest_start() {
    let mut store = store();
    let thread = thread("thr_1", 1);
    store.put_thread(&thread).unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(9),
            [EventKind::Started, EventKind::Stopped],
        )
        .unwrap();
    store
        .append_events(&thread.id, Timestamp(10), [EventKind::Started])
        .unwrap();
    store
        .append_events(
            &thread.id,
            Timestamp(11),
            [EventKind::Rewound { before_seq: 3 }],
        )
        .unwrap();
    store
        .append_events(&thread.id, Timestamp(12), [EventKind::Stopped])
        .unwrap();
    assert_eq!(store.last_started(&thread.id).unwrap(), Some(Timestamp(9)));
    assert_eq!(
        store.endings().unwrap(),
        vec![(
            thread.id.clone(),
            vec![EventKind::Stopped, EventKind::Stopped]
        )],
        "the second run's start is gone, so both stops end the run that is left"
    );
}

fn created_thread(store: &mut Store, kinds: impl IntoIterator<Item = EventKind>) -> ThreadId {
    let thread = thread("thr_1", 1);
    store.put_thread(&thread).unwrap();
    store
        .append_events(&thread.id, Timestamp(1), kinds)
        .unwrap();
    thread.id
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
                    origin: None,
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
    let thread = created_thread(
        &mut store,
        [
            EventKind::Created,
            EventKind::TurnStarted,
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
            EventKind::TurnStarted,
        ],
    );
    store
        .append_events(
            &thread,
            Timestamp(2),
            [EventKind::Rewound { before_seq: 4 }],
        )
        .unwrap();
    store
        .append_events(&thread, Timestamp(3), [EventKind::TurnStarted])
        .unwrap();
    store
        .append_events(
            &thread,
            Timestamp(4),
            [EventKind::Rewound { before_seq: 2 }],
        )
        .unwrap();
    let events = store
        .events(&thread, SeqRange::ALL, None, kg_domain::Order::Asc, None)
        .unwrap();
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        [1, 7]
    );
    let newest = store
        .events(
            &thread,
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

// The range a rewind took back opens at its `beforeSeq` and closes at its own seq. Read
// the two ends in the other order and the range is empty, which brings the discarded turns back.
#[test]
fn a_rewind_hides_the_range_between_its_before_seq_and_its_own_seq() {
    let mut store = store();
    let thread = created_thread(
        &mut store,
        [
            EventKind::Created,
            EventKind::Idle,
            EventKind::Idle,
            EventKind::Idle,
            EventKind::Idle,
        ],
    );
    store
        .append_events(
            &thread,
            Timestamp(2),
            [EventKind::Rewound { before_seq: 3 }],
        )
        .unwrap();
    let events = store
        .events(&thread, SeqRange::ALL, None, Order::Asc, None)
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
        origin: None,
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

    for (seq, kind) in [
        (1i64, json!({ "type": "idle" })),
        (2, json!({ "type": "rewound", "data": { "beforeSeq": 1 } })),
        (
            3,
            json!({ "type": "file.predicted", "data": { "path": "a.rs", "line": "renames it" } }),
        ),
        (4, json!({ "type": "opened" })),
    ] {
        store
            .conn
            .execute(
                "INSERT INTO events (thread_id, seq, at, kind) VALUES (?1, ?2, 1, ?3)",
                rusqlite::params!["thr_1", seq, kind.to_string()],
            )
            .unwrap();
    }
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
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        [2, 5],
        "the rewind hides the idle row at seq 1, and the experiment rows never load"
    );
    assert_eq!(events[0].kind, EventKind::Rewound { before_seq: 1 });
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
fn a_rewound_ending_is_not_an_ending() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .append_events(
            &id("thr_1"),
            Timestamp(1),
            [EventKind::Started, EventKind::Stopped],
        )
        .unwrap();
    store
        .append_events(
            &id("thr_1"),
            Timestamp(2),
            [EventKind::Rewound { before_seq: 2 }],
        )
        .unwrap();
    assert!(
        store.endings().unwrap().is_empty(),
        "the stop inside the rewound range is not the run's end"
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
    // An ending with no start before it still counts: the starts join leaves this thread at 0.
    store.put_thread(&thread("thr_3", 1)).unwrap();
    store
        .append_events(
            &id("thr_3"),
            Timestamp(3),
            [EventKind::Failed {
                error: Some("no start".into()),
            }],
        )
        .unwrap();
    assert_eq!(
        store.endings().unwrap(),
        vec![
            (id("thr_1"), vec![failed.clone(), exited]),
            (
                id("thr_3"),
                vec![EventKind::Failed {
                    error: Some("no start".into()),
                }]
            ),
        ]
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

// A small log with every shape the indexes serve: chat threads whose replies stream in, one
// later long thread, terminal threads, and a rewind in each chat thread. Every row goes through
// `append_events`, so the numbering and shapes are the store's own.
const LOG_THREADS: usize = 3;
const LOG_EVENTS: usize = 16;
const LONG_EVENTS: usize = 24;
const TERMINAL_THREADS: usize = 2;
const TERMINAL_EVENTS: usize = 4;
// The long thread's clock is later than every other thread's, so a choice it holds is the
// newest one a provider has.
const LONG_AT: i64 = 10_000;
const CHUNK: &str = "a streamed reasoning step, the line the agent is working through now. ";

fn long_chunk() -> String {
    "a long line the agent streamed back, with what the command printed. ".repeat(4)
}

// One chat thread's run: a start, thoughts, an option every quarter of the log, a rewind that
// takes the last quarter's choices back, and the run's stop, idle and failure. A rewind opens at
// its `beforeSeq` and closes at its own seq, so the choices at `3/4` are hidden and the one at
// `1/2` is the newest a reader sees.
fn chat_events(events: usize, chunk: &str) -> Vec<EventKind> {
    let hidden_from = events / 2 + 1;
    (1..=events)
        .map(|seq| match seq {
            1 => EventKind::Started,
            seq if seq == events - 2 => EventKind::Stopped,
            seq if seq == events - 1 => EventKind::Idle,
            seq if seq == events => EventKind::Failed {
                error: Some("boom".into()),
            },
            seq if seq == events - 3 => EventKind::Rewound {
                before_seq: hidden_from as u64,
            },
            seq if seq.is_multiple_of(events / 4) => model(&format!("model-{seq}")),
            _ => EventKind::Thought {
                text: chunk.to_owned(),
                message_id: Some(format!("th{seq}")),
            },
        })
        .collect()
}

// A terminal thread's run, ends included, so a read that spans every kind still sees one.
fn terminal_events(events: usize) -> Vec<EventKind> {
    (1..=events)
        .map(|seq| match seq {
            1 => EventKind::Started,
            seq if seq == events => EventKind::Exited {
                code: Some(0),
                signal: None,
            },
            _ => EventKind::Idle,
        })
        .collect()
}

fn busy_log() -> Store {
    let mut store = store();
    for index in 0..LOG_THREADS {
        let thread_id = format!("thr_chat_{index:03}");
        store.put_thread(&thread(&thread_id, 1)).unwrap();
        store
            .append_events(
                &id(&thread_id),
                Timestamp(1),
                chat_events(LOG_EVENTS, CHUNK),
            )
            .unwrap();
    }
    store.put_thread(&thread("thr_long", 1)).unwrap();
    store
        .append_events(
            &id("thr_long"),
            Timestamp(LONG_AT),
            chat_events(LONG_EVENTS, &long_chunk()),
        )
        .unwrap();
    for index in 0..TERMINAL_THREADS {
        let thread_id = format!("thr_term_{index}");
        store.put_thread(&thread(&thread_id, 1)).unwrap();
        store
            .append_events(
                &id(&thread_id),
                Timestamp(1),
                terminal_events(TERMINAL_EVENTS),
            )
            .unwrap();
    }
    store
}

fn plan(store: &Store, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Vec<String> {
    store
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map(params, |row| row.get::<_, String>("detail"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[test]
fn endings_of_a_log_use_the_endings_index() {
    let store = busy_log();
    let endings = store.endings().unwrap();
    assert_eq!(endings.len(), LOG_THREADS + 1 + TERMINAL_THREADS);
    assert_eq!(
        endings[0].1,
        [
            EventKind::Failed {
                error: Some("boom".into()),
            },
            EventKind::Stopped,
        ],
        "a chat thread's newest ends, newest first"
    );
    assert_eq!(
        endings.last().unwrap().1,
        [EventKind::Exited {
            code: Some(0),
            signal: None,
        }],
        "a terminal thread's end is still there"
    );
    let sql = "WITH starts AS MATERIALIZED ( \
                 SELECT thread_id, MAX(seq) AS seq FROM events INDEXED BY events_started \
                 WHERE json_extract(kind, '$.type') = 'started' AND NOT EXISTS ( \
                     SELECT 1 FROM events AS rewind INDEXED BY events_rewinds \
                     WHERE rewind.thread_id = events.thread_id \
                       AND json_extract(rewind.kind, '$.type') = 'rewound' \
                       AND events.seq >= json_extract(rewind.kind, '$.data.beforeSeq') \
                       AND events.seq < rewind.seq) \
                 GROUP BY thread_id) \
             SELECT thread_id, kind FROM ( \
                 SELECT e.thread_id, e.kind, \
                     ROW_NUMBER() OVER (PARTITION BY e.thread_id ORDER BY e.seq DESC) AS n \
                 FROM events e INDEXED BY events_endings \
                 LEFT JOIN starts s ON s.thread_id = e.thread_id \
                 WHERE json_extract(e.kind, '$.type') IN ('stopped', 'exited', 'failed') \
                     AND e.seq > COALESCE(s.seq, 0)) WHERE n <= 4 ORDER BY thread_id, n";
    let plan = plan(&store, sql, &[]);
    assert!(
        plan.iter().any(|line| line.contains("events_started"))
            && plan.iter().any(|line| line.contains("events_endings")),
        "{plan:?}"
    );
}

#[test]
fn latest_start_uses_the_started_index() {
    let store = busy_log();
    let latest = store.last_started(&id("thr_long")).unwrap();
    assert_eq!(latest, Some(Timestamp(LONG_AT)));
    let sql = "SELECT at FROM events WHERE thread_id = ?1 AND seq = \
               (SELECT MAX(start.seq) FROM events AS start INDEXED BY events_started \
                WHERE start.thread_id = ?1 AND json_extract(start.kind, '$.type') = 'started')";
    let plan = plan(&store, sql, &[&Text("thr_long")]);
    assert!(
        plan.iter().any(|line| line.contains("events_started")),
        "{plan:?}"
    );
}

#[test]
fn last_options_uses_the_options_index_and_skips_rewound_rows() {
    let store = busy_log();
    let options = store.last_options(&id("thr_long")).unwrap().unwrap();
    assert_eq!(
        options[0].value, "model-12",
        "the choice the rewind took back is not the last one"
    );
    let sql = "WITH rewinds AS MATERIALIZED ( \
                   SELECT json_extract(kind, '$.data.beforeSeq') AS since, seq AS until \
                   FROM events INDEXED BY events_rewinds \
                   WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'rewound') \
               SELECT kind FROM events INDEXED BY events_options \
               WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'options' \
                 AND NOT EXISTS (SELECT 1 FROM rewinds WHERE events.seq >= since AND events.seq < until) \
               ORDER BY seq DESC LIMIT 1";
    let plan = plan(&store, sql, &[&Text("thr_long")]);
    assert!(
        plan.iter().any(|line| line.contains("events_options")),
        "{plan:?}"
    );
}

#[test]
fn latest_options_across_threads_uses_the_options_index() {
    let store = busy_log();
    let options = store.latest_options("claude-code").unwrap().unwrap();
    assert_eq!(
        options[0].value, "model-12",
        "the newest choice the provider's threads still show"
    );
    let sql = "SELECT kind FROM events INDEXED BY events_options \
               WHERE json_extract(kind, '$.type') = 'options' \
                 AND thread_id IN (SELECT id FROM threads WHERE provider = ?1) \
                 AND NOT EXISTS (SELECT 1 FROM events AS rewind INDEXED BY events_rewinds \
                   WHERE rewind.thread_id = events.thread_id \
                     AND json_extract(rewind.kind, '$.type') = 'rewound' \
                     AND events.seq >= json_extract(rewind.kind, '$.data.beforeSeq') \
                     AND events.seq < rewind.seq) \
               ORDER BY at DESC, seq DESC LIMIT 1";
    let plan = plan(&store, sql, &[&"claude-code"]);
    assert!(
        plan.iter().any(|line| line.contains("events_options")),
        "{plan:?}"
    );
}

#[test]
fn a_kind_filter_on_events_uses_the_type_index() {
    let store = busy_log();
    let events = store
        .events(
            &id("thr_long"),
            SeqRange::ALL,
            Some(1),
            Order::Desc,
            Some("options"),
        )
        .unwrap();
    assert_eq!(events.len(), 1);
    let EventKind::Options { options } = &events[0].kind else {
        panic!("an options event");
    };
    assert_eq!(options[0].value, "model-12");
    let sql = "WITH rewinds AS MATERIALIZED ( \
                   SELECT json_extract(kind, '$.data.beforeSeq') AS since, seq AS until \
                   FROM events INDEXED BY events_rewinds \
                   WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'rewound') \
               SELECT thread_id, seq, at, kind FROM events INDEXED BY events_thread_type_seq \
               WHERE thread_id = ?1 AND seq > 0 \
                 AND json_extract(kind, '$.type') = 'options' \
                 AND NOT EXISTS (SELECT 1 FROM rewinds WHERE events.seq >= since AND events.seq < until) \
               ORDER BY seq DESC LIMIT 1";
    let plan = plan(&store, sql, &[&Text("thr_long")]);
    assert!(
        plan.iter()
            .any(|line| line.contains("events_thread_type_seq")),
        "{plan:?}"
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
