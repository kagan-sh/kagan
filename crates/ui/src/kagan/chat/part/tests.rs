use super::*;
use kg_domain::{EventKind, ThreadId, ToolDiff};

fn event(seq: u64, kind: EventKind) -> Event {
    Event {
        thread_id: ThreadId("thr".into()),
        seq,
        at: Timestamp(i64::try_from(seq).unwrap() * 1000),
        kind,
    }
}

fn tool(seq: u64, kind: ToolKind, status: ToolStatus) -> Event {
    call(seq, &format!("call-{seq}"), kind, status, None)
}

fn diffed(seq: u64, status: ToolStatus, diff: Vec<ToolDiff>) -> Event {
    event(
        seq,
        EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: Some(ToolKind::Edit),
            title: Some("Edited file".into()),
            status: Some(status),
            input: None,
            output: None,
            diff,
            locations: Vec::new(),
            approval: None,
        }),
    )
}

fn call(
    seq: u64,
    id: &str,
    kind: ToolKind,
    status: ToolStatus,
    approval: Option<PendingInteractionId>,
) -> Event {
    event(
        seq,
        EventKind::Tool(ToolCall {
            id: id.into(),
            name: None,
            kind: Some(kind),
            title: Some("Read file".into()),
            status: Some(status),
            input: None,
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval,
        }),
    )
}

fn completed_tool(seq: u64, output: &str) -> Event {
    event(
        seq,
        EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: None,
            title: None,
            status: Some(ToolStatus::Completed),
            input: None,
            output: Some(output.into()),
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        }),
    )
}

fn failed_tool_turn(transcript: &mut Transcript) {
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&call(2, "t1", ToolKind::Execute, ToolStatus::Failed, None));
    transcript.absorb(&event(
        3,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Failed,
            error: None,
        },
    ));
}

#[test]
fn three_finished_reads_fold_into_one_bundle_and_an_edit_does_not() {
    let mut transcript = Transcript::default();
    for seq in 1..=3 {
        transcript.absorb(&tool(seq, ToolKind::Read, ToolStatus::Completed));
    }
    transcript.absorb(&tool(4, ToolKind::Edit, ToolStatus::Completed));
    assert_eq!(transcript.rows.len(), 2);
    let RowKind::Bundle(members) = &transcript.rows[0].kind else {
        panic!("a bundle");
    };
    assert_eq!(members.len(), 3);
    assert_eq!(transcript.rows[0].id, 1);
    assert!(matches!(transcript.rows[1].kind, RowKind::Work(_)));
}

#[test]
fn a_single_finished_read_stays_a_row() {
    let mut transcript = Transcript::default();
    transcript.absorb(&tool(1, ToolKind::Read, ToolStatus::Completed));
    assert!(matches!(transcript.rows[0].kind, RowKind::Work(_)));
}

#[test]
fn an_interrupted_call_settles_where_the_thread_was_last_seen() {
    let mut transcript = Transcript::default();
    transcript.absorb(&call(1, "t1", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(
        2,
        "t1",
        ToolKind::Read,
        ToolStatus::Interrupted,
        None,
    ));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the interrupted call");
    };
    assert_eq!(tool.stage(), ToolStage::Settled);
    assert!(!tool.failed(), "an interruption is not the tool's failure");
    assert!(!tool.folds(), "an interrupted call stays a row");
    assert_eq!(
        tool.span(Some(Timestamp(9_000))),
        Some(Duration::from_secs(1)),
        "the row keeps its own end, not the frame's clock"
    );
}

#[test]
fn a_delta_after_the_permission_request_folds_into_its_row() {
    let mut transcript = Transcript::default();
    let approval = PendingInteractionId("pn_1".into());
    transcript.absorb(&call(1, "t1", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(
        2,
        "t1",
        ToolKind::Read,
        ToolStatus::Pending,
        Some(approval.clone()),
    ));
    transcript.absorb(&call(3, "t1", ToolKind::Read, ToolStatus::Completed, None));
    assert_eq!(transcript.rows.len(), 1, "the card is not a transcript row");
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the call stays one work row");
    };
    assert_eq!(tool.call.title.as_deref(), Some("Read file"));
    assert_eq!(tool.call.status, Some(ToolStatus::Completed));
    assert_eq!(
        transcript
            .approval(&approval)
            .map(|tool| tool.call.id.as_str()),
        Some("t1"),
        "the card finds its call through the approval id"
    );
}

#[test]
fn parallel_calls_keep_a_row_each_until_both_finish() {
    let mut transcript = Transcript::default();
    transcript.absorb(&call(1, "t1", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(2, "t2", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(3, "t1", ToolKind::Read, ToolStatus::Completed, None));
    assert_eq!(transcript.rows.len(), 2);
    let RowKind::Work(first) = &transcript.rows[0].kind else {
        panic!("the first call");
    };
    assert_eq!(first.call.status, Some(ToolStatus::Completed));
    let RowKind::Work(second) = &transcript.rows[1].kind else {
        panic!("the second call");
    };
    assert_eq!(second.call.status, Some(ToolStatus::InProgress));
}

#[test]
fn reads_that_finish_after_they_start_fold_into_one_bundle() {
    let mut transcript = Transcript::default();
    for seq in 1..=6u64 {
        let id = format!("t{}", seq.div_ceil(2));
        let status = if seq % 2 == 0 {
            ToolStatus::Completed
        } else {
            ToolStatus::InProgress
        };
        transcript.absorb(&call(seq, &id, ToolKind::Read, status, None));
    }
    assert_eq!(transcript.rows.len(), 1);
    let RowKind::Bundle(members) = &transcript.rows[0].kind else {
        panic!("one bundle");
    };
    assert_eq!(members.len(), 3);
}

#[test]
fn an_mcp_call_reported_as_a_read_stays_a_row() {
    let mut transcript = Transcript::default();
    for call in 1..=2u64 {
        let id = format!("t{call}");
        let first = (call - 1) * 2 + 1;
        for (seq, status) in [
            (first, ToolStatus::InProgress),
            (first + 1, ToolStatus::Completed),
        ] {
            transcript.absorb(&event(
                seq,
                EventKind::Tool(ToolCall {
                    id: id.clone(),
                    name: Some("mcp__github__create_issue".into()),
                    kind: Some(ToolKind::Read),
                    title: Some("Create an issue".into()),
                    status: Some(status),
                    input: Some(serde_json::json!({"title": "one"})),
                    output: Some("ok".into()),
                    diff: Vec::new(),
                    locations: Vec::new(),
                    approval: None,
                }),
            ));
        }
    }
    assert_eq!(transcript.rows.len(), 2, "neither call folds");
    assert!(
        transcript
            .rows
            .iter()
            .all(|row| matches!(row.kind, RowKind::Work(_)))
    );
}

#[test]
fn a_running_read_never_folds() {
    let mut transcript = Transcript::default();
    transcript.absorb(&tool(1, ToolKind::Read, ToolStatus::InProgress));
    transcript.absorb(&tool(2, ToolKind::Read, ToolStatus::Completed));
    assert_eq!(transcript.rows.len(), 2, "the running row is a row");
}

#[test]
fn reads_that_finish_out_of_order_still_fold_into_one_bundle() {
    let mut transcript = Transcript::default();
    transcript.absorb(&call(1, "t1", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(2, "t2", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(3, "t2", ToolKind::Read, ToolStatus::Completed, None));
    assert_eq!(transcript.rows.len(), 2, "nothing to join yet");
    transcript.absorb(&call(4, "t1", ToolKind::Read, ToolStatus::Completed, None));
    assert_eq!(transcript.rows.len(), 1, "the two reads are one bundle");
    let RowKind::Bundle(members) = &transcript.rows[0].kind else {
        panic!("one bundle");
    };
    assert_eq!(members.len(), 2);
    let ids: Vec<_> = members.iter().map(|member| member.id).collect();
    assert_eq!(
        ids,
        [1, 2],
        "the bundle keeps the order the reads started in"
    );
}

#[test]
fn a_diff_is_counted_once_as_it_arrives() {
    let mut transcript = Transcript::default();
    let diff = vec![ToolDiff {
        path: "a.ts".into(),
        old: Some("one\ntwo".into()),
        new: "one\nthree".into(),
    }];
    transcript.absorb(&event(
        1,
        EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: Some(ToolKind::Edit),
            title: Some("Edited file".into()),
            status: Some(ToolStatus::InProgress),
            input: Some(serde_json::json!({"file_path": "a.ts"})),
            output: None,
            diff,
            locations: Vec::new(),
            approval: None,
        }),
    ));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    assert_eq!(tool.counts, (1, 1));
    transcript.absorb(&completed_tool(2, "done"));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    assert_eq!(tool.counts, (1, 1), "a later delta keeps the count it has");
}

#[test]
fn a_read_row_counts_the_output_it_received() {
    let mut transcript = Transcript::default();
    transcript.absorb(&call(1, "t1", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&completed_tool(2, "```console\none\ntwo\nthree\n```"));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the read");
    };
    assert_eq!(
        kind::meta(&WorkKind::Read, tool, None).as_deref(),
        Some("1 s · 3 lines"),
        "the row counts the lines it was given, fence and all taken off"
    );
}

#[test]
fn a_commands_output_leaves_the_line_count_unset() {
    let mut transcript = Transcript::default();
    transcript.absorb(&call(
        1,
        "t1",
        ToolKind::Execute,
        ToolStatus::InProgress,
        None,
    ));
    transcript.absorb(&completed_tool(2, "one\ntwo\nthree"));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the command");
    };
    assert_eq!(
        tool.lines, None,
        "only a read's row says a line count, so a command never pays to count"
    );
}

#[test]
fn a_new_diff_replaces_the_counts_and_the_body() {
    let mut transcript = Transcript::default();
    transcript.absorb(&diffed(
        1,
        ToolStatus::InProgress,
        vec![ToolDiff {
            path: "a.ts".into(),
            old: Some("one\ntwo".into()),
            new: "one\nthree".into(),
        }],
    ));
    let RowKind::Work(first) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    assert_eq!(first.counts, (1, 1), "the first diff's counts");
    let before = first.diff_body.as_ref().expect("the first diff's body");
    assert!(
        before.files[0].lines.iter().any(|line| line == "+three"),
        "the body shows the line the first diff added"
    );
    let before = before.clone();
    transcript.absorb(&diffed(
        2,
        ToolStatus::Completed,
        vec![ToolDiff {
            path: "a.ts".into(),
            old: Some("one\ntwo".into()),
            new: "one\nthree\nfour".into(),
        }],
    ));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    assert_eq!(tool.counts, (2, 1), "the second diff's counts take over");
    let after = tool.diff_body.as_ref().expect("the second diff's body");
    assert_ne!(
        after.files[0].lines, before.files[0].lines,
        "the second diff's body takes over"
    );
    assert!(
        after.files[0].lines.iter().any(|line| line == "+four"),
        "the body shows the line the second diff added"
    );
}

#[test]
fn a_diff_body_keeps_the_lines_it_shows_and_says_when_more_wait() {
    let mut transcript = Transcript::default();
    let diff = vec![ToolDiff {
        path: "a.ts".into(),
        old: Some("old\nsame\n".repeat(100)),
        new: "new\nsame\n".repeat(100),
    }];
    transcript.absorb(&event(
        1,
        EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: Some(ToolKind::Edit),
            title: Some("Edited file".into()),
            status: Some(ToolStatus::InProgress),
            input: None,
            output: None,
            diff,
            locations: Vec::new(),
            approval: None,
        }),
    ));
    transcript.absorb(&completed_tool(2, "done"));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    let body = tool
        .diff_body
        .as_ref()
        .expect("the body a later delta leaves in place");
    assert_eq!(
        body.files[0].lines.len(),
        120,
        "the body keeps to the lines it shows"
    );
    assert!(body.more, "the body says its diff holds more");
    assert!(
        body.files[0].lines.iter().any(|line| line == "+new"),
        "the lines it keeps are the ones the diff added"
    );
    assert_eq!(
        body.files[0].path, "a.ts",
        "the body names the file its lines belong to"
    );
    assert!(
        !body.files[0]
            .lines
            .iter()
            .any(|line| line.starts_with("---") || line.starts_with("+++")),
        "the patch spells no file header: the row draws one"
    );
    assert_eq!(tool.counts, (100, 100), "the row counts the whole diff");
}

#[test]
fn a_short_diff_body_says_it_is_whole() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(
        1,
        EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: Some(ToolKind::Edit),
            title: Some("Edited file".into()),
            status: Some(ToolStatus::Completed),
            input: None,
            output: None,
            diff: vec![ToolDiff {
                path: "a.ts".into(),
                old: Some("one\ntwo".into()),
                new: "one\nthree".into(),
            }],
            locations: Vec::new(),
            approval: None,
        }),
    ));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    let body = tool.diff_body.as_ref().expect("a diff body");
    assert!(
        !body.more,
        "a body that shows its whole diff says nothing more"
    );
}

#[test]
fn a_failure_that_ends_the_turn_stays_open() {
    let mut transcript = Transcript::default();
    failed_tool_turn(&mut transcript);
    transcript.absorb(&event(
        4,
        EventKind::Notice {
            severity: kg_domain::NoticeSeverity::Info,
            text: "Start again".into(),
        },
    ));
    assert!(matches!(transcript.rows[0].kind, RowKind::Turn { .. }));
    assert!(matches!(transcript.rows[1].kind, RowKind::Notice(_)));
    assert!(transcript.auto_open(0, false));
}

#[test]
fn an_answer_is_one_quiet_line_with_the_question_and_the_answer() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(
        1,
        EventKind::Answered {
            title: "Which way?".into(),
            option: "left".into(),
            fields: std::collections::BTreeMap::new(),
            text: "Go left".into(),
        },
    ));
    let RowKind::Notice(text) = &transcript.rows[0].kind else {
        panic!("an answer draws a notice");
    };
    assert_eq!(text, "Answered Which way? — Go left");
}

#[test]
fn a_failed_turn_stays_open_while_it_is_the_last_row() {
    let mut transcript = Transcript::default();
    failed_tool_turn(&mut transcript);
    transcript.absorb(&event(4, EventKind::TurnStarted));
    assert!(transcript.auto_open(0, false), "the failure stays in view");
    let key = transcript.rows[0].key();
    assert_eq!(transcript.toggle(key, false), Some(0));
    assert!(!transcript.is_open(0, false), "the person's choice wins");
}

#[test]
fn a_new_turn_clears_the_outcome_the_last_one_ended_with() {
    let mut transcript = Transcript::default();
    failed_tool_turn(&mut transcript);
    assert_eq!(transcript.last_outcome, Some(TurnOutcome::Failed));
    transcript.absorb(&event(4, EventKind::TurnStarted));
    assert_eq!(transcript.last_outcome, None, "the new turn starts clean");
}

#[test]
fn a_running_turn_reads_as_one_group_of_its_steps() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&event(
        2,
        EventKind::Thought {
            text: "look".into(),
            message_id: None,
        },
    ));
    transcript.absorb(&tool(3, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&tool(4, ToolKind::Read, ToolStatus::Completed));
    transcript.absorb(&tool(5, ToolKind::Read, ToolStatus::Completed));
    assert_eq!(transcript.rows.len(), 1, "one group for the whole turn");
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("one group");
    };
    assert_eq!(turn.state, GroupState::Open);
    assert_eq!(
        turn.members.len(),
        3,
        "the thought, the command and the reads as one bundle are the group's steps"
    );
    assert_eq!(
        transcript.rows[0].id, 2,
        "the group keeps the id its first step gave it"
    );
    assert!(
        !transcript.is_open(0, true),
        "the steps stay hidden until the person opens them"
    );
}

#[test]
fn a_turn_that_ends_is_the_same_group_and_keeps_the_persons_choice() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    let key = transcript.rows[0].key();
    assert_eq!(transcript.toggle(key, true), Some(0));
    transcript.absorb(&tool(3, ToolKind::Execute, ToolStatus::Completed));
    assert!(
        transcript.is_open(0, true),
        "the group keeps the person's choice as it grows"
    );
    transcript.absorb(&event(
        4,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    assert_eq!(transcript.rows.len(), 1, "running and done are one row");
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("one group");
    };
    assert_eq!(turn.state, GroupState::Ended(TurnOutcome::Completed));
    assert!(transcript.is_open(0, false), "the open group stays open");
}

#[test]
fn a_message_closes_the_group_above_it_and_the_work_after_opens_one_below() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&said(3, Role::Agent, "one moment"));
    transcript.absorb(&tool(4, ToolKind::Execute, ToolStatus::Completed));
    assert_eq!(transcript.rows.len(), 3, "group, message, group");
    let RowKind::Turn(first) = &transcript.rows[0].kind else {
        panic!("the run before the message");
    };
    assert_eq!(
        first.state,
        GroupState::RunEnded,
        "the message ends the run above it"
    );
    assert_eq!(first.members.len(), 1);
    assert_eq!(
        first.to,
        Timestamp(3000),
        "the run ends at the message, not at the work after it"
    );
    assert!(
        matches!(transcript.rows[1].kind, RowKind::Message { .. }),
        "the agent's message stays in view, in time order"
    );
    let RowKind::Turn(second) = &transcript.rows[2].kind else {
        panic!("the run after the message");
    };
    assert_eq!(second.state, GroupState::Open, "the new run is live");
    assert_eq!(second.members.len(), 1);
    assert_eq!(
        second.from,
        Timestamp(4000),
        "a group after a message starts at its own first step"
    );
    transcript.absorb(&event(
        5,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    let RowKind::Turn(first) = &transcript.rows[0].kind else {
        panic!("the run before the message");
    };
    assert_eq!(
        first.state,
        GroupState::RunEnded,
        "the turn's end settles only its last group"
    );
    let RowKind::Turn(second) = &transcript.rows[2].kind else {
        panic!("the run after the message");
    };
    assert_eq!(second.state, GroupState::Ended(TurnOutcome::Completed));
    assert_eq!(
        second.to,
        Timestamp(5000),
        "the last run ends with the turn"
    );
}

#[test]
fn a_persons_message_closes_the_group_above_it_like_the_agents() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&said(3, Role::User, "wait, one more thing"));
    transcript.absorb(&tool(4, ToolKind::Execute, ToolStatus::Completed));
    assert_eq!(transcript.rows.len(), 3, "group, message, group");
    let RowKind::Turn(first) = &transcript.rows[0].kind else {
        panic!("the run before the person's message");
    };
    assert_eq!(first.state, GroupState::RunEnded);
    assert_eq!(
        first.to,
        Timestamp(3000),
        "the run ends at the person's message, not at the work after it"
    );
    let RowKind::Message { role, .. } = &transcript.rows[1].kind else {
        panic!("the person's message stays in view, in time order");
    };
    assert_eq!(*role, Role::User);
    let RowKind::Turn(second) = &transcript.rows[2].kind else {
        panic!("the run after the person's message");
    };
    assert_eq!(second.state, GroupState::Open, "the new run is live");
    assert_eq!(second.from, Timestamp(4000));
}

// The `Working…` line shows only while nothing live is the last row, so one busy mark is the most
// the transcript ever shows. A step after a message opens a group below it and takes that line away.
#[test]
fn the_working_line_and_a_live_group_never_show_together() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&said(3, Role::Agent, "one moment"));
    assert!(
        !transcript.live_last(),
        "right after a message nothing live is last, so the line is the one mark"
    );
    assert!(
        !transcript.rows.iter().any(|row| matches!(
            &row.kind,
            RowKind::Turn(turn) if turn.state == GroupState::Open
        )),
        "the message left no live group behind it"
    );
    transcript.absorb(&tool(4, ToolKind::Execute, ToolStatus::Completed));
    assert!(
        transcript.live_last(),
        "the new run is last and takes the line away"
    );
    let open: Vec<usize> = transcript
        .rows
        .iter()
        .enumerate()
        .filter(
            |(_, row)| matches!(&row.kind, RowKind::Turn(turn) if turn.state == GroupState::Open),
        )
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        open,
        [transcript.rows.len() - 1],
        "one live group, and it is the last row"
    );
}

// A message ends the group above it, but a step in that group that has not finished still counts:
// the ticker must find it inside the closed group, or its time freezes where the message landed.
#[test]
fn a_running_step_in_a_closed_group_still_counts() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::InProgress));
    transcript.absorb(&said(3, Role::Agent, "one moment"));
    assert!(
        transcript.ticking(true),
        "the step is still running, though a message closed its group"
    );
    assert!(
        !transcript.ticking(false),
        "a thread that is not busy has no running step to count"
    );
}

#[test]
fn a_message_without_an_id_joins_the_last_row_and_never_another_turn() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&said(2, Role::Agent, "first"));
    transcript.absorb(&event(
        3,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    transcript.absorb(&event(4, EventKind::TurnStarted));
    transcript.absorb(&said(5, Role::Agent, "second"));
    assert_eq!(transcript.rows.len(), 2, "one row a turn");
    let texts: Vec<&str> = transcript
        .rows
        .iter()
        .filter_map(|row| match &row.kind {
            RowKind::Message { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["first", "second"], "no chunk joins across turns");
}

// One agent answered while two of its own sub-agents thought, so all three streams arrived in the
// one session, interleaved (a thread's log, seq 3255 to 3271; the ids and the text shortened).
const INTERLEAVED: [(bool, &str, &str); 17] = [
    (false, "msg_a", "Wrote the file (161"),
    (true, "msg_b:reasoning:0", " the palette opens with"),
    (true, "msg_c:reasoning:0", " next tab, close"),
    (
        false,
        "msg_a",
        " lines, one file).\n\nUnverified: the legacy",
    ),
    (true, "msg_b:reasoning:0", " a chord, and the"),
    (true, "msg_c:reasoning:0", " pane by direction,"),
    (false, "msg_a", " command ids,"),
    (true, "msg_b:reasoning:0", " default binding on"),
    (true, "msg_c:reasoning:0", " find next, and"),
    (false, "msg_a", " and its docs redirect."),
    (true, "msg_b:reasoning:0", " Linux differs."),
    (true, "msg_c:reasoning:0", " open quickly,"),
    (false, "msg_a", " Diff next and previous"),
    (true, "msg_b:reasoning:0", " Nothing else"),
    (true, "msg_c:reasoning:0", " font zoom."),
    (false, "msg_a", " also take several chords."),
    (true, "msg_b:reasoning:0", " to check."),
];

fn interleaved(seqs: impl Iterator<Item = u64>) -> Vec<Event> {
    INTERLEAVED
        .iter()
        .zip(seqs)
        .map(|((thought, id, text), seq)| {
            let kind = if *thought {
                EventKind::Thought {
                    text: (*text).into(),
                    message_id: Some((*id).into()),
                }
            } else {
                EventKind::Message {
                    role: Role::Agent,
                    text: (*text).into(),
                    message_id: Some((*id).into()),
                    origin: None,
                    attachments: Vec::new(),
                }
            };
            event(seq, kind)
        })
        .collect()
}

fn interleaved_turn() -> Transcript {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(3254, EventKind::TurnStarted));
    for chunk in interleaved(3255..) {
        transcript.absorb(&chunk);
    }
    transcript.absorb(&event(
        3272,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    transcript
}

#[test]
fn interleaved_streams_draw_one_whole_message_and_one_group() {
    let transcript = interleaved_turn();
    assert_eq!(transcript.rows.len(), 2, "one message and one group");
    let RowKind::Message { text, .. } = &transcript.rows[0].kind else {
        panic!("the whole message");
    };
    assert_eq!(
        text,
        "Wrote the file (161 lines, one file).\n\nUnverified: the legacy command ids, and its docs \
         redirect. Diff next and previous also take several chords.",
        "the message is its chunks in the order they arrived"
    );
    let RowKind::Turn(turn) = &transcript.rows[1].kind else {
        panic!("the turn's one group");
    };
    assert_eq!(
        turn.state,
        GroupState::Ended(TurnOutcome::Completed),
        "the message never splits the turn's group"
    );
    let thoughts: Vec<&str> = turn
        .members
        .iter()
        .filter_map(|member| match &member.kind {
            RowKind::Thought(thought) => Some(thought.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        thoughts,
        [
            " the palette opens with a chord, and the default binding on Linux differs. Nothing \
             else to check.",
            " next tab, close pane by direction, find next, and open quickly, font zoom.",
        ],
        "one thought of each id, its chunks in the order they arrived"
    );
}

// `claude`'s adapter gives one assistant message one id for its thought chunks and its text
// chunks, so the two streams share an id: they must still be two rows.
#[test]
fn a_message_and_a_thought_never_join_under_one_id() {
    for thought_first in [true, false] {
        let mut transcript = Transcript::default();
        transcript.absorb(&event(1, EventKind::TurnStarted));
        let thought = EventKind::Thought {
            text: " private".into(),
            message_id: Some("msg_one".into()),
        };
        let message = EventKind::Message {
            role: Role::Agent,
            text: "the answer".into(),
            message_id: Some("msg_one".into()),
            origin: None,
            attachments: Vec::new(),
        };
        let chunks = if thought_first {
            [thought, message]
        } else {
            [message, thought]
        };
        for (index, kind) in chunks.into_iter().enumerate() {
            transcript.absorb(&event(2 + index as u64, kind));
        }
        let said: Vec<&str> = transcript
            .rows
            .iter()
            .filter_map(|row| match &row.kind {
                RowKind::Message { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            said,
            ["the answer"],
            "the thought's id never makes its text a message (thought first: {thought_first})"
        );
        let turn = transcript
            .rows
            .iter()
            .find_map(|row| match &row.kind {
                RowKind::Turn(turn) => Some(turn.as_ref()),
                _ => None,
            })
            .expect("the turn's group");
        assert_eq!(
            turn.members.len(),
            1,
            "one thought step (thought first: {thought_first})"
        );
        let RowKind::Thought(thought) = &turn.members[0].kind else {
            panic!("the thought step");
        };
        assert_eq!(
            thought.text, " private",
            "the message's id never appends its text to the thought (thought first: {thought_first})"
        );
    }
}

// The log writes a run of one stream's chunks as one event, so a reload reads fewer, longer
// chunks than the stream did: the rows must come out the same.
#[test]
fn a_reload_of_the_stored_events_draws_the_same_rows() {
    let live = vec![
        event(1, EventKind::TurnStarted),
        said_as(2, "msg_a", "Wrote "),
        said_as(3, "msg_a", "the file."),
        thought_as(4, "msg_b:reasoning:0", " private"),
        said_as(5, "msg_a", " Done."),
        thought_as(6, "msg_c:reasoning:0", " and more"),
        event(
            7,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                error: None,
            },
        ),
    ];
    let stored = stored(&live);
    assert_eq!(
        stored.len(),
        6,
        "the log wrote one stream's two chunks as one event"
    );
    let mut transcript = Transcript::default();
    for event in &stored {
        transcript.absorb(event);
    }
    assert_eq!(transcript.rows.len(), 2, "one message and one group");
    let RowKind::Message { text, .. } = &transcript.rows[0].kind else {
        panic!("the whole message");
    };
    assert_eq!(text, "Wrote the file. Done.");
    let RowKind::Turn(turn) = &transcript.rows[1].kind else {
        panic!("the turn's one group");
    };
    assert_eq!(turn.members.len(), 2, "one thought step per id");
}

// The live stream writes a message in chunks; the log writes one stream's run as one event. The
// rows must come out the same: a message closes the group above it, and the work after opens one.
#[test]
fn a_reload_draws_the_groups_a_live_turn_drew() {
    let live = vec![
        event(1, EventKind::TurnStarted),
        tool(2, ToolKind::Execute, ToolStatus::Completed),
        said_as(3, "msg_a", "one"),
        said_as(4, "msg_a", " moment"),
        tool(5, ToolKind::Execute, ToolStatus::Completed),
        event(
            6,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                error: None,
            },
        ),
    ];
    let stored = stored(&live);
    assert_eq!(
        stored.len(),
        5,
        "the log wrote the message's chunks as one event"
    );
    let outline = |events: &[Event]| {
        let mut transcript = Transcript::default();
        for event in events {
            transcript.absorb(event);
        }
        transcript
            .rows
            .iter()
            .map(|row| {
                let state = match &row.kind {
                    RowKind::Turn(turn) => Some(turn.state),
                    _ => None,
                };
                (row.id, state)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        outline(&live),
        outline(&stored),
        "a reload draws the same rows as the live stream"
    );
    assert_eq!(
        outline(&stored),
        [
            (2, Some(GroupState::RunEnded)),
            (3, None),
            (5, Some(GroupState::Ended(TurnOutcome::Completed))),
        ],
        "the run above the message ended, and the one below took the turn's end"
    );
}

// The core's `joined` merges only a run of one stream's chunks, so this is what the log holds.
fn stored(events: &[Event]) -> Vec<Event> {
    let mut stored: Vec<Event> = Vec::new();
    for event in events {
        match (stored.last_mut(), &event.kind) {
            (
                Some(last),
                EventKind::Message {
                    role,
                    text,
                    message_id,
                    ..
                },
            ) => {
                if let EventKind::Message {
                    role: seen,
                    text: joined,
                    message_id: seen_id,
                    ..
                } = &mut last.kind
                    && seen == role
                    && seen_id == message_id
                {
                    joined.push_str(text);
                    continue;
                }
            }
            (Some(last), EventKind::Thought { text, message_id }) => {
                if let EventKind::Thought {
                    text: joined,
                    message_id: seen_id,
                } = &mut last.kind
                    && seen_id == message_id
                {
                    joined.push_str(text);
                    continue;
                }
            }
            _ => {}
        }
        stored.push(event.clone());
    }
    stored
}

#[test]
fn a_thought_joins_its_own_step_after_a_fold_moves_it() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&call(2, "t1", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&call(3, "t2", ToolKind::Read, ToolStatus::InProgress, None));
    transcript.absorb(&event(
        4,
        EventKind::Thought {
            text: "one".into(),
            message_id: Some("msg_a".into()),
        },
    ));
    // The two reads folding into one bundle moves the thought down its group's list.
    transcript.absorb(&call(5, "t1", ToolKind::Read, ToolStatus::Completed, None));
    transcript.absorb(&call(6, "t2", ToolKind::Read, ToolStatus::Completed, None));
    transcript.absorb(&event(
        7,
        EventKind::Thought {
            text: " two".into(),
            message_id: Some("msg_a".into()),
        },
    ));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("one group");
    };
    assert_eq!(turn.members.len(), 2, "the bundle and the one thought");
    let RowKind::Thought(thought) = &turn.members[1].kind else {
        panic!("the thought stays its own step");
    };
    assert_eq!(thought.text, "one two", "the chunk found the moved step");
}

#[test]
fn a_group_that_grows_says_its_own_row_changed() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    assert_eq!(
        transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed)),
        Fold::Dirty(0..1)
    );
    // The group is one list item, so every step it takes reports that same item as changed: the
    // list takes its new height instead of the height it measured at the first step.
    assert_eq!(
        transcript.absorb(&tool(3, ToolKind::Execute, ToolStatus::Completed)),
        Fold::Dirty(0..1)
    );
    assert_eq!(
        transcript.absorb(&event(
            4,
            EventKind::Thought {
                text: "look".into(),
                message_id: None,
            }
        )),
        Fold::Dirty(0..1)
    );
    assert_eq!(transcript.rows.len(), 1, "one item, however many steps");
}

#[test]
fn opening_a_group_leaves_its_steps_closed() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&event(
        2,
        EventKind::Thought {
            text: "look".into(),
            message_id: None,
        },
    ));
    let group = transcript.rows[0].key();
    assert_eq!(transcript.toggle(group, true), Some(0));
    assert!(transcript.is_open(0, true), "the group opens");
    assert_eq!(
        transcript.member_choice(RowKey::Row(2)),
        None,
        "the group's own id is its first step's, and its toggle is not the step's"
    );
}

#[test]
fn a_new_turn_starts_collapsed() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    let key = transcript.rows[0].key();
    assert_eq!(transcript.toggle(key, true), Some(0));
    transcript.absorb(&event(
        3,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    transcript.absorb(&event(4, EventKind::TurnStarted));
    transcript.absorb(&tool(5, ToolKind::Execute, ToolStatus::Completed));
    assert_eq!(transcript.rows.len(), 2);
    assert!(
        transcript.is_open(0, false),
        "the old group keeps its own state"
    );
    assert!(
        !transcript.is_open(1, true),
        "a new turn starts with its steps hidden"
    );
}

#[test]
fn a_person_collapsing_an_open_row_keeps_it_closed() {
    let mut transcript = Transcript::default();
    failed_tool_turn(&mut transcript);
    assert!(transcript.is_open(0, false));
    let key = transcript.rows[0].key();
    assert_eq!(transcript.toggle(key, false), Some(0));
    assert!(!transcript.is_open(0, false));
    transcript.absorb(&event(
        4,
        EventKind::Notice {
            severity: kg_domain::NoticeSeverity::Info,
            text: "hi".into(),
        },
    ));
    assert!(!transcript.is_open(0, false), "the next event reopened it");
}

#[test]
fn a_plan_is_the_card_over_the_box_and_never_a_transcript_row() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&event(
        2,
        EventKind::Plan {
            entries: vec![PlanEntry {
                text: "one".into(),
                status: kg_domain::PlanStatus::Pending,
            }],
        },
    ));
    transcript.absorb(&event(
        3,
        EventKind::Plan {
            entries: vec![
                PlanEntry {
                    text: "one".into(),
                    status: kg_domain::PlanStatus::Completed,
                },
                PlanEntry {
                    text: "two".into(),
                    status: kg_domain::PlanStatus::InProgress,
                },
            ],
        },
    ));
    assert!(
        transcript.rows.is_empty(),
        "the plan draws as the card over the box, never as a row"
    );
    let (id, entries) = transcript.plan().expect("the card's plan");
    assert_eq!(id, 2, "the first plan event keeps the card's id");
    assert_eq!(entries.len(), 2);
}

#[test]
fn a_groups_span_is_the_turns_not_only_its_works() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&event(
        60,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("one group");
    };
    assert_eq!(
        turn.from,
        Timestamp(1000),
        "the group starts when the turn did, not with its first step"
    );
    assert_eq!(
        turn.to,
        Timestamp(60_000),
        "the group ends when the turn ended, not with its last step"
    );
}

// A message ends the run of work before it, so the turn's later end cannot move that run's end.
#[test]
fn a_run_a_message_ended_keeps_the_messages_time() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&said(3, Role::Agent, "done"));
    transcript.absorb(&event(
        60,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("one group");
    };
    assert_eq!(
        turn.state,
        GroupState::Ended(TurnOutcome::Completed),
        "the turn's own outcome still lands on the group"
    );
    assert_eq!(
        turn.to,
        Timestamp(3_000),
        "the group ends at the message that ended the run, not at the turn's later end"
    );
}

#[test]
fn a_turn_that_starts_after_a_quit_stops_the_group_it_left_open() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&event(3, EventKind::TurnStarted));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("the group the quit left open");
    };
    assert_eq!(
        turn.state,
        GroupState::Ended(TurnOutcome::Interrupted),
        "a turn that stops before its own end reads stopped, not working"
    );
}

fn said(seq: u64, role: Role, text: &str) -> Event {
    event(
        seq,
        EventKind::Message {
            role,
            text: text.into(),
            message_id: None,
            origin: None,
            attachments: Vec::new(),
        },
    )
}

fn thought(seq: u64, text: &str) -> Event {
    event(
        seq,
        EventKind::Thought {
            text: text.into(),
            message_id: None,
        },
    )
}

fn said_as(seq: u64, id: &str, text: &str) -> Event {
    event(
        seq,
        EventKind::Message {
            role: Role::Agent,
            text: text.into(),
            message_id: Some(id.into()),
            origin: None,
            attachments: Vec::new(),
        },
    )
}

fn thought_as(seq: u64, id: &str, text: &str) -> Event {
    event(
        seq,
        EventKind::Thought {
            text: text.into(),
            message_id: Some(id.into()),
        },
    )
}

// A message ends the run of work before it, and a chunk of a step already in that group joins the
// step where it started: it never reopens the run or moves the group below the message.
#[test]
fn work_in_an_ended_run_stays_in_the_group_it_started_in() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&thought_as(2, "msg_b", " first"));
    transcript.absorb(&said_as(3, "msg_a", "one moment"));
    transcript.absorb(&thought_as(4, "msg_b", " second"));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("the turn's group");
    };
    assert_eq!(
        turn.state,
        GroupState::RunEnded,
        "a chunk of a step already in the group is not a new run"
    );
    assert_eq!(
        turn.to,
        Timestamp(3000),
        "the group keeps the message's time"
    );
    let RowKind::Thought(step) = &turn.members[0].kind else {
        panic!("the thought step");
    };
    assert_eq!(step.text, " first second");

    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&thought(2, " first"));
    transcript.absorb(&said_as(3, "msg_a", "one moment"));
    transcript.absorb(&thought(4, " second"));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("the turn's group");
    };
    assert_eq!(
        turn.state,
        GroupState::RunEnded,
        "a no-id thought joining the step in hand is no new run either"
    );
    assert_eq!(turn.to, Timestamp(3000));
    let RowKind::Thought(step) = &turn.members[0].kind else {
        panic!("the thought step");
    };
    assert_eq!(step.text, " first second");
}

#[test]
fn a_thought_without_an_id_joins_the_step_in_hand() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&thought(2, " one"));
    transcript.absorb(&thought(3, " two"));
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("the turn's group");
    };
    assert_eq!(turn.members.len(), 1, "a stream of chunks stays one step");
    let RowKind::Thought(thought) = &turn.members[0].kind else {
        panic!("the thought");
    };
    assert_eq!(
        thought.text, " one two",
        "the chunk joined the step in hand"
    );
    assert_eq!(thought.to, Timestamp(3000));
}

#[test]
fn a_message_ends_the_run_of_the_group_above_it() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&tool(2, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&said_as(3, "msg_a", "one moment"));
    transcript.absorb(&tool(4, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&said_as(5, "msg_b", "and another"));
    assert_eq!(transcript.rows.len(), 4, "group, message, group, message");
    for (index, to) in [(0, 3000), (2, 5000)] {
        let RowKind::Turn(turn) = &transcript.rows[index].kind else {
            panic!("the run at {index}");
        };
        assert_eq!(
            turn.state,
            GroupState::RunEnded,
            "each message ends the run above it"
        );
        assert_eq!(
            turn.to,
            Timestamp(to),
            "the run at {index} ends at its own message"
        );
    }
}

#[test]
fn a_chunk_after_a_message_never_reopens_or_moves_the_group() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    transcript.absorb(&thought_as(2, "msg_b", " one"));
    transcript.absorb(&said_as(3, "msg_a", "hi"));
    transcript.absorb(&tool(4, ToolKind::Execute, ToolStatus::Completed));
    transcript.absorb(&thought_as(5, "msg_b", " two"));
    transcript.absorb(&said_as(6, "msg_a", " there"));
    assert_eq!(transcript.rows.len(), 3, "group, message, group");
    let RowKind::Turn(first) = &transcript.rows[0].kind else {
        panic!("the run before the message");
    };
    assert_eq!(
        first.state,
        GroupState::RunEnded,
        "the chunk joins the step without reopening its run"
    );
    assert_eq!(first.to, Timestamp(3000), "the group keeps its end");
    let RowKind::Thought(step) = &first.members[0].kind else {
        panic!("the thought step");
    };
    assert_eq!(step.text, " one two", "the chunk stays where it started");
    let RowKind::Message { text, .. } = &transcript.rows[1].kind else {
        panic!("the message");
    };
    assert_eq!(text, "hi there", "the message's chunk joins its own row");
    let RowKind::Turn(second) = &transcript.rows[2].kind else {
        panic!("the run after the message");
    };
    assert_eq!(second.state, GroupState::Open, "the newer run is untouched");
    assert_eq!(second.members.len(), 1);
}

#[test]
fn a_finished_turn_folds_before_its_answer() {
    let mut transcript = Transcript::default();
    transcript.absorb(&said(1, Role::User, "find the flaky test"));
    transcript.absorb(&event(2, EventKind::TurnStarted));
    transcript.absorb(&event(
        3,
        EventKind::Thought {
            text: "look".into(),
            message_id: None,
        },
    ));
    transcript.absorb(&tool(4, ToolKind::Read, ToolStatus::Completed));
    transcript.absorb(&tool(5, ToolKind::Read, ToolStatus::Completed));
    transcript.absorb(&said(6, Role::Agent, "found it"));
    transcript.absorb(&event(
        7,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    assert_eq!(transcript.rows.len(), 3, "person, fold, answer");
    assert!(matches!(
        transcript.rows[0].kind,
        RowKind::Message {
            role: Role::User,
            ..
        }
    ));
    let RowKind::Turn(turn) = &transcript.rows[1].kind else {
        panic!("the work folds into one row");
    };
    assert_eq!(turn.state, GroupState::Ended(TurnOutcome::Completed));
    assert_eq!(turn.members.len(), 2, "the thought and the bundle");
    assert!(
        matches!(
            transcript.rows[2].kind,
            RowKind::Message {
                role: Role::Agent,
                ..
            }
        ),
        "the answer stays out of the fold"
    );
    assert!(
        !transcript.is_open(1, false),
        "a finished turn starts closed"
    );
}

#[test]
fn a_turn_with_only_messages_makes_no_fold_row() {
    let mut transcript = Transcript::default();
    transcript.absorb(&said(1, Role::User, "hi"));
    transcript.absorb(&event(2, EventKind::TurnStarted));
    transcript.absorb(&said(3, Role::Agent, "hello"));
    transcript.absorb(&event(
        4,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    assert_eq!(transcript.rows.len(), 2, "no work, no fold row");
    assert!(
        transcript
            .rows
            .iter()
            .all(|row| matches!(row.kind, RowKind::Message { .. }))
    );
}

#[test]
fn a_fold_row_opens_and_closes_as_one() {
    let mut transcript = Transcript::default();
    transcript.absorb(&said(1, Role::User, "look"));
    transcript.absorb(&event(2, EventKind::TurnStarted));
    transcript.absorb(&tool(3, ToolKind::Read, ToolStatus::Completed));
    transcript.absorb(&said(4, Role::Agent, "one file"));
    transcript.absorb(&event(
        5,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
    ));
    let key = transcript.rows[1].key();
    assert!(!transcript.is_open(1, false));
    assert_eq!(transcript.toggle(key, false), Some(1));
    assert!(transcript.is_open(1, false));
    assert_eq!(transcript.toggle(key, false), Some(1));
    assert!(!transcript.is_open(1, false));
}

#[test]
fn an_old_event_is_not_folded_twice() {
    let mut transcript = Transcript::default();
    assert_eq!(
        transcript.absorb(&event(2, EventKind::Started)),
        Fold::Ignored
    );
    assert_eq!(
        transcript.absorb(&event(1, EventKind::Started)),
        Fold::Ignored
    );
    assert_eq!(
        transcript.absorb(&event(
            3,
            EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Info,
                text: "hi".into(),
            }
        )),
        Fold::Dirty(0..1)
    );
    assert_eq!(
        transcript.absorb(&event(2, EventKind::Started)),
        Fold::Ignored
    );
}

#[test]
fn a_mark_is_named_by_the_first_line_of_its_message() {
    assert_eq!(
        messages::first_line("one two three\nfour five", &[]).as_ref(),
        "one two three"
    );
    assert_eq!(
        messages::first_line("   \n\n", &[]).as_ref(),
        "Empty message"
    );
}

// A message that carries files and no words is named by what it carries, so the meridian's tick
// and its ledger never read `Empty message` for a message that holds `trace.log`.
#[test]
fn a_mark_with_no_words_is_named_by_its_attachment() {
    let file = |name: &str| kg_domain::Attachment::File {
        name: name.into(),
        uri: format!("file:///tmp/{name}"),
        mime_type: None,
        size: 33,
    };
    assert_eq!(
        messages::first_line("\n", &[Staged::new(file("trace.log"))]).as_ref(),
        "trace.log"
    );
    assert_eq!(
        messages::first_line(
            "",
            &[Staged::new(file("a.log")), Staged::new(file("b.log"))]
        )
        .as_ref(),
        "2 files"
    );
}

fn model_offered(value: &str) -> ThreadOption {
    ThreadOption {
        id: "model".into(),
        name: "Model".into(),
        category: Some("model".into()),
        description: None,
        value: value.into(),
        values: Vec::new(),
    }
}

fn compact_offered() -> ThreadCommand {
    ThreadCommand {
        name: "compact".into(),
        description: "Summarise the conversation".into(),
        hint: None,
    }
}

fn offered_event(seq: u64, options: Vec<ThreadOption>) -> Event {
    event(seq, EventKind::Options { options })
}

fn commanded_event(seq: u64, commands: Vec<ThreadCommand>) -> Event {
    event(seq, EventKind::Commands { commands })
}

#[test]
fn an_older_seed_never_overwrites_a_newer_clear() {
    let mut transcript = Transcript::default();
    transcript.absorb(&offered_event(1, vec![model_offered("opus")]));
    transcript.absorb(&offered_event(2, Vec::new()));
    transcript.absorb(&commanded_event(3, vec![compact_offered()]));
    transcript.absorb(&commanded_event(4, Vec::new()));
    assert!(transcript.options.is_empty());
    assert!(transcript.commands.is_empty());
    transcript.seed_offered(
        Some((1, vec![model_offered("opus")])),
        Some((3, vec![compact_offered()])),
    );
    assert!(
        transcript.options.is_empty(),
        "the older options seed must not overwrite the newer clear"
    );
    assert!(
        transcript.commands.is_empty(),
        "the older commands seed must not overwrite the newer clear"
    );
    transcript.fold_from(&[
        offered_event(1, vec![model_offered("opus")]),
        commanded_event(3, vec![compact_offered()]),
    ]);
    assert!(
        transcript.options.is_empty(),
        "the refold over the older events must not resurrect the model"
    );
    assert!(
        transcript.commands.is_empty(),
        "the refold over the older events must not resurrect the commands"
    );
}

#[test]
fn a_newer_seed_applies_when_the_fold_found_nothing() {
    let mut transcript = Transcript::default();
    transcript.fold_from(&[tool(1, ToolKind::Read, ToolStatus::Completed)]);
    transcript.seed_offered(
        Some((1, vec![model_offered("opus")])),
        Some((1, vec![compact_offered()])),
    );
    assert_eq!(transcript.options, vec![model_offered("opus")]);
    assert_eq!(transcript.commands, vec![compact_offered()]);
}

#[test]
fn fold_from_clears_live_settling() {
    let mut transcript = Transcript::default();
    let now = Instant::now();
    let running = call(1, "t1", ToolKind::Execute, ToolStatus::InProgress, None);
    transcript.absorb_live(&running, now);
    assert!(transcript.settling(1, now));
    transcript.fold_from(&[running]);
    assert!(
        !transcript.settling(1, now),
        "a refold must not replay a live settle"
    );
}

#[test]
fn live_settling_expires_after_the_settle_window() {
    let mut transcript = Transcript::default();
    let now = Instant::now();
    transcript.absorb_live(
        &call(1, "t1", ToolKind::Execute, ToolStatus::InProgress, None),
        now,
    );
    assert!(transcript.settling(1, now));
    assert!(transcript.settling(1, now + Duration::from_millis(149)));
    assert!(!transcript.settling(1, now + Duration::from_millis(150)));
}

#[test]
fn live_settling_keeps_only_the_newest_rows() {
    let mut transcript = Transcript::default();
    let now = Instant::now();
    let last = u64::try_from(SETTLE_ROWS).unwrap() + 1;
    for seq in 1..=last {
        transcript.absorb_live(
            &call(
                seq,
                &format!("call-{seq}"),
                ToolKind::Execute,
                ToolStatus::InProgress,
                None,
            ),
            now,
        );
    }
    assert!(
        !transcript.settling(1, now),
        "the oldest settle is evicted at the cap"
    );
    assert!(transcript.settling(2, now));
    assert!(transcript.settling(last, now));
}

#[test]
fn a_diff_counts_added_and_deleted_lines_with_myers() {
    let change = |old: Option<&str>, new: &str| ToolDiff {
        path: "a.ts".into(),
        old: old.map(str::to_owned),
        new: new.into(),
    };
    let (empty_counts, empty_body) = diff::of(&[]);
    assert_eq!(empty_counts, (0, 0));
    assert!(empty_body.is_none());
    let ((added, deleted), body) = diff::of(&[change(None, "a\nb\n")]);
    assert_eq!((added, deleted), (2, 0));
    assert!(
        body.expect("body").files[0]
            .lines
            .iter()
            .any(|line| line == "+a"),
        "added lines are shown"
    );
    let ((added, deleted), _) = diff::of(&[change(Some("a\nb\nc"), "a\nx\nc")]);
    assert_eq!((added, deleted), (1, 1));
    let ((added, deleted), _) = diff::of(&[change(Some("a\r\nb"), "a\r\nc\r\n")]);
    assert_eq!((added, deleted), (1, 1));
    let ((added, deleted), _) = diff::of(&[change(Some("a\nb\nc\nd\ne\n"), "a\nc\nd\nx\ne\n")]);
    assert_eq!((added, deleted), (1, 1));
}

#[test]
fn sparse_edits_above_the_myers_cap_keep_their_counts_and_hunks() {
    use std::fmt::Write as _;
    let mut old = String::new();
    let mut new = String::new();
    for line in 1..=5000 {
        writeln!(old, "line {line}").unwrap();
        if line % 8 == 0 {
            writeln!(new, "changed {line}").unwrap();
        } else {
            writeln!(new, "line {line}").unwrap();
        }
    }
    let ((added, deleted), body) = diff::of(&[ToolDiff {
        path: "sparse.ts".into(),
        old: Some(old),
        new,
    }]);
    assert_eq!((added, deleted), (625, 625));
    let lines = &body.expect("body").files[0].lines;
    assert!(lines.iter().any(|line| line == "-line 8"), "{lines:?}");
    assert!(lines.iter().any(|line| line == "+changed 8"), "{lines:?}");
    assert!(
        !lines.iter().any(|line| line == "-line 1"),
        "unchanged lines must not be deleted: {lines:?}"
    );
}

#[test]
fn a_huge_diff_falls_back_without_allocating_a_quadratic_trace() {
    let old = "a\n".repeat(120_000);
    let new = "b\n".repeat(120_000);
    let ((added, deleted), body) = diff::of(&[ToolDiff {
        path: "big.ts".into(),
        old: Some(old),
        new,
    }]);
    assert_eq!((added, deleted), (120_000, 120_000));
    let body = body.expect("body");
    assert_eq!(body.files[0].lines.len(), 120);
    assert!(body.more);
}

#[test]
fn a_diff_body_keeps_hunks_apart_with_context() {
    use std::fmt::Write as _;
    let mut old = String::new();
    for line in 1..=20 {
        writeln!(old, "line {line}").unwrap();
    }
    let new = old
        .replace("line 2\n", "changed 2\n")
        .replace("line 19\n", "changed 19\n");
    let (_, body) = diff::of(&[ToolDiff {
        path: "a.ts".into(),
        old: Some(old),
        new,
    }]);
    let body = body.expect("body");
    let hunks = body.files[0]
        .lines
        .iter()
        .filter(|line| line.starts_with("@@"))
        .count();
    assert_eq!(hunks, 2);
}

#[test]
fn streaming_updates_do_not_re_trigger_settle() {
    let mut transcript = Transcript::default();
    let now = Instant::now();
    let thought = |seq: u64, text: &str| {
        event(
            seq,
            EventKind::Thought {
                text: text.into(),
                message_id: Some("m1".into()),
            },
        )
    };
    transcript.absorb_live(&thought(1, "one"), now);
    assert!(transcript.settling(1, now));
    transcript.absorb_live(&thought(2, " two"), now + Duration::from_millis(100));
    assert!(transcript.settling(1, now));
    assert!(
        !transcript.settling(2, now),
        "a streamed thought chunk must not settle the row again"
    );
    let mut transcript = Transcript::default();
    transcript.absorb_live(
        &call(1, "t1", ToolKind::Execute, ToolStatus::InProgress, None),
        now,
    );
    transcript.absorb_live(
        &call(2, "t1", ToolKind::Execute, ToolStatus::Completed, None),
        now + Duration::from_millis(100),
    );
    assert!(
        !transcript.settling(2, now),
        "a tool status update must not settle the row again"
    );
}

#[test]
fn a_streamed_message_materializes_its_text_and_mark_once_at_flush() {
    let mut transcript = Transcript::default();
    transcript.absorb(&event(1, EventKind::TurnStarted));
    let now = Instant::now();
    transcript.absorb_live(&said_as(2, "msg_a", "one"), now);
    let builds = transcript.mark_builds;
    transcript.absorb_live(&said_as(3, "msg_a", " two"), now);
    assert_eq!(
        transcript.mark_builds, builds,
        "a buffered chunk does not rebuild the message mark"
    );
    let RowKind::Message { text, .. } = &transcript.rows[0].kind else {
        panic!("the message");
    };
    assert_eq!(
        text.as_str(),
        "one",
        "the whole message waits for its flush"
    );
    let range = transcript.flush_messages().expect("a dirty row");
    assert_eq!(range, 0..1);
    assert_eq!(
        transcript.mark_builds,
        builds + 1,
        "one flush rebuilds the mark once"
    );
    let RowKind::Message { text, buffered, .. } = &transcript.rows[0].kind else {
        panic!("the message");
    };
    assert_eq!(text.as_str(), "one two");
    assert!(
        buffered.is_empty(),
        "the flushed chunks leave no tail behind"
    );
}

#[test]
fn a_tool_row_drops_diff_bodies_strips_output_and_keeps_its_counts() {
    let mut transcript = Transcript::default();
    let output = (0..200)
        .map(|line| format!("line {line}"))
        .chain(["exit code 0".to_owned()])
        .collect::<Vec<_>>()
        .join("\n");
    let diff = vec![ToolDiff {
        path: "a.ts".into(),
        old: Some("old\n".repeat(200)),
        new: "new\n".repeat(200),
    }];
    transcript.absorb(&event(
        1,
        EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: Some(ToolKind::Edit),
            title: Some("Edited file".into()),
            status: Some(ToolStatus::Completed),
            input: None,
            output: Some(output),
            diff,
            locations: Vec::new(),
            approval: None,
        }),
    ));
    let RowKind::Work(tool) = &transcript.rows[0].kind else {
        panic!("the edit");
    };
    assert_eq!(tool.counts, (200, 200));
    assert!(tool.diff_body.is_some());
    assert!(tool.call.diff[0].old.is_none());
    assert!(tool.call.diff[0].new.is_empty());
    assert_eq!(tool.call.diff[0].path, "a.ts");
    let kept = tool.call.output.as_deref().expect("capped output");
    assert!(
        kept.lines().count() <= 2 * crate::kagan::chat::body::OUTPUT_LINES,
        "the row keeps only the lines it can draw"
    );
    assert!(kept.starts_with("line 0\n"));
    assert!(kept.ends_with("exit code 0"));
    assert_eq!(
        kind::meta(&WorkKind::Execute, tool, None),
        Some("exit 0".into()),
        "the exit line survived the cap: {kept}"
    );
}

#[test]
fn an_older_page_prepends_rows_and_shifts_the_existing_marks() {
    let mut transcript = Transcript::default();
    let boundary = event(10, EventKind::TurnStarted);
    transcript.absorb(&boundary);
    transcript.absorb(&said_as(11, "msg_new", "newest"));
    assert_eq!(transcript.messages.len(), 1);
    assert_eq!(transcript.messages[0].index, 0);
    let added = transcript.prepend_older(
        &[
            event(1, EventKind::TurnStarted),
            call(2, "t1", ToolKind::Read, ToolStatus::InProgress, None),
        ],
        Some(Boundary::TurnStarted),
    );
    assert_eq!(added, 1, "only the older group is folded");
    assert_eq!(transcript.rows.len(), 2);
    assert_eq!(transcript.rows[0].id, 2);
    assert_eq!(transcript.rows[1].id, 11);
    assert_eq!(transcript.messages[0].index, 1);
    assert_eq!(transcript.messages[0].key, 11);
    let RowKind::Turn(turn) = &transcript.rows[0].kind else {
        panic!("the older turn");
    };
    let RowKind::Work(tool) = &turn.members[0].kind else {
        panic!("the older call");
    };
    assert_eq!(
        tool.call.status,
        Some(ToolStatus::Interrupted),
        "the turn the page started settled the open call it crossed"
    );
}

#[test]
fn a_message_carries_its_thread_refs_and_clock_when_it_arrives() {
    let mut transcript = Transcript::default();
    transcript.absorb(&said_as(1, "msg_a", "ask thr_abc123 about it"));
    let RowKind::Message { refs, clock, .. } = &transcript.rows[0].kind else {
        panic!("the message");
    };
    assert_eq!(refs, &[ThreadId("thr_abc123".into())]);
    assert!(!clock.is_empty());
    let mark = &transcript.messages[0];
    assert_eq!(mark.clock, *clock);
}
