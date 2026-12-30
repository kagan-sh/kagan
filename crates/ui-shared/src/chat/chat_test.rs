use super::composer::{Shown, Turn};
use super::ids;
use super::part::Transcript;
use super::part::model::RowKey;
use super::rail::{self, Step};
use super::search;
use kg_domain::{Event, EventKind, Role, ThreadId, Timestamp, ToolCall, ToolStatus};

fn ev(seq: u64, kind: EventKind) -> Event {
    Event {
        seq,
        thread_id: ThreadId("thr_test".into()),
        at: Timestamp(seq.cast_signed() * 1000),
        kind,
    }
}

fn msg(seq: u64, role: Role, text: &str) -> Event {
    ev(
        seq,
        EventKind::Message {
            role,
            text: text.to_owned(),
            message_id: None,
            attachments: Vec::new(),
            origin: None,
        },
    )
}

#[test]
fn ids_order_places_rows_blocks_and_parts_in_document_order() {
    let first = ids::order(1, 0, 0);
    let next_place = ids::order(1, 1, 0);
    let next_row = ids::order(2, 0, 0);
    assert!(first < next_place);
    assert!(next_place < next_row);
    assert_eq!(ids::order(1, 0, 1), first + 1);
}

#[test]
fn composer_turn_states_follow_answering_running_and_stopping() {
    assert!(matches!(Turn::of(true, true), Turn::Answering));
    assert!(matches!(Turn::of(false, true), Turn::Waiting));
    assert!(matches!(Turn::of(false, false), Turn::Stopped));
    assert!(Turn::Waiting.running());
    assert!(!Turn::Stopped.running());
}

#[test]
fn composer_chip_shows_only_for_running_unarchived_turns() {
    let shown = |turn, archived| Shown {
        turn,
        ready: true,
        focused: false,
        archived,
    };
    assert!(shown(Turn::Waiting, false).chip());
    assert!(!shown(Turn::Stopped, false).chip());
    assert!(!shown(Turn::Waiting, true).chip());
}

#[test]
fn rail_marks_step_and_merge_dense_user_messages() {
    let mut transcript = Transcript::default();
    transcript.fold_from(&[
        msg(1, Role::User, "First prompt\nsecond line"),
        msg(2, Role::Agent, "First answer"),
        msg(3, Role::User, "Second prompt"),
        msg(4, Role::Agent, "Second answer"),
        msg(5, Role::User, "Third prompt"),
    ]);
    let marks = rail::user_marks(&transcript.rows);
    assert_eq!(marks.len(), 3);
    assert_eq!(marks[0].label.as_ref(), "First prompt");
    assert_eq!(marks[0].index, 0);
    assert_eq!(marks[1].index, 2);
    assert_eq!(marks[2].index, 4);

    assert_eq!(rail::active_mark(&marks, 0), Some(1));
    assert_eq!(rail::active_mark(&marks, 1), Some(1));
    assert_eq!(rail::active_mark(&marks, 2), Some(3));
    assert_eq!(rail::active_mark(&marks, 4), Some(5));

    assert_eq!(rail::step_mark(&marks, 0, Step::Next), Some(2));
    assert_eq!(rail::step_mark(&marks, 2, Step::Next), Some(4));
    assert_eq!(rail::step_mark(&marks, 4, Step::Next), None);
    assert_eq!(rail::step_mark(&marks, 4, Step::Previous), Some(2));
    assert_eq!(rail::step_mark(&marks, 1, Step::Previous), Some(0));
    assert_eq!(rail::step_mark(&marks, 0, Step::Previous), None);

    let wide = rail::plot(&marks, transcript.rows.len(), 400.);
    assert_eq!(wide.len(), 3);
    let tight = rail::plot(&marks, transcript.rows.len(), 12.);
    assert!(tight.len() < 3);
    assert_eq!(tight.iter().map(|entry| entry.count).sum::<usize>(), 3);

    assert!(!rail::fits_width(None));
    assert!(!rail::fits_width(Some(760.)));
    assert!(rail::fits_width(Some(920.)));
}

#[test]
fn search_matches_messages_and_nested_turn_work_case_insensitively() {
    let mut transcript = Transcript::default();
    let call = ToolCall {
        id: "call_1".into(),
        name: Some("read".into()),
        title: Some("Read config".into()),
        kind: None,
        status: Some(ToolStatus::Completed),
        input: None,
        output: Some("needle_in_output".into()),
        diff: Vec::new(),
        locations: Vec::new(),
        approval: None,
    };
    transcript.fold_from(&[
        msg(1, Role::User, "Hello Alpha"),
        ev(2, EventKind::TurnStarted),
        ev(3, EventKind::Tool(call)),
        msg(4, Role::Agent, "Found ALPHA in file"),
    ]);

    let alpha = search::find_matches(&transcript.rows, "alpha");
    assert_eq!(alpha.len(), 2);
    assert_eq!(alpha[0].row_id, 1);
    assert!(alpha[0].expand.is_empty());
    assert_eq!(alpha[1].row_id, 4);

    let work = search::find_matches(&transcript.rows, "NEEDLE_IN_OUTPUT");
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].row_id, 3);
    assert_eq!(work[0].expand, vec![RowKey::Turn(3), RowKey::Row(3)]);

    let narrowed = search::narrow_matches(&transcript.rows, &alpha, "alpha in");
    assert_eq!(narrowed.len(), 1);
    assert_eq!(narrowed[0].row_id, 4);

    assert!(search::contains_ci("Grüße aus Berlin", "grüße"));
    assert!(search::contains_ci("\u{212A}elvin", "k"));
    assert!(!search::contains_ci("abc", "abcd"));

    assert_eq!(search::status_text(true, 0, None, false), "");
    assert_eq!(search::status_text(true, 0, None, true), "Loading history…");
    assert_eq!(search::status_text(false, 0, None, false), "No matches");
    assert_eq!(search::status_text(false, 3, Some(1), false), "2 of 3");
    assert_eq!(
        search::status_text(false, 3, Some(1), true),
        "2 of 3 · loading…"
    );
}
