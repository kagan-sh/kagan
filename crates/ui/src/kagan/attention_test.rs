use kg_core::WorkspaceEvent;
use kg_domain::{
    Event, EventKind, ProjectId, Role, ThreadId, ThreadIndicator, Timestamp, ToolCall, TurnOutcome,
    WindowOp,
};

use super::refreshes;
use crate::theme::Tone;
use kg_ui_shared::thread_list::view::indicator_tone as tone;

fn thread_event(id: &ThreadId, kind: EventKind) -> WorkspaceEvent {
    WorkspaceEvent::Event {
        event: Box::new(Event {
            thread_id: id.clone(),
            seq: 1,
            at: Timestamp(1),
            kind,
        }),
        project_id: ProjectId("prj_1".into()),
    }
}

#[test]
fn only_the_events_that_change_attention_refresh_it() {
    let id = ThreadId("thr_1".into());
    assert!(refreshes(&WorkspaceEvent::Changed));
    assert!(refreshes(&WorkspaceEvent::Waiting(id.clone())));
    assert!(refreshes(&thread_event(&id, EventKind::Stopped)));
    assert!(refreshes(&thread_event(
        &id,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        }
    )));
    assert!(!refreshes(&thread_event(
        &id,
        EventKind::Message {
            role: Role::Agent,
            text: "chunk".into(),
            message_id: None,
            attachments: Vec::new(),
            origin: None,
        }
    )));
    assert!(!refreshes(&thread_event(
        &id,
        EventKind::Thought {
            text: "thinking".into(),
            message_id: None,
        }
    )));
    assert!(!refreshes(&thread_event(
        &id,
        EventKind::Tool(ToolCall::default())
    )));
    assert!(!refreshes(&WorkspaceEvent::Finished(id)));
    assert!(!refreshes(&WorkspaceEvent::Window(WindowOp::Quit)));
}

#[test]
fn each_thread_indicator_draws_its_sidebar_tone() {
    let cases = [
        (ThreadIndicator::Needs, Tone::Needs),
        (ThreadIndicator::Failed, Tone::Failed),
        (ThreadIndicator::Working, Tone::Busy),
        (ThreadIndicator::Ended, Tone::Ended),
        (ThreadIndicator::Unread, Tone::Done),
        (ThreadIndicator::Idle, Tone::Idle),
    ];
    for (indicator, expected) in cases {
        assert_eq!(tone(indicator), expected);
    }
}
