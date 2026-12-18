use kg_core::WorkspaceEvent;
use kg_domain::{ThreadId, ThreadIndicator, WindowOp};

use super::{refreshes, tone};
use crate::theme::Tone;

#[test]
fn only_the_events_that_change_attention_refresh_it() {
    let id = ThreadId("thr_1".into());
    assert!(refreshes(&WorkspaceEvent::Changed));
    assert!(refreshes(&WorkspaceEvent::Waiting(id.clone())));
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
