use super::*;
use kg_domain::Timestamp;

fn event(seq: u64, kind: EventKind) -> Event {
    Event {
        thread_id: ThreadId("thr_chat".into()),
        seq,
        at: Timestamp(i64::try_from(seq).expect("a test sequence fits")),
        kind,
    }
}

fn said(text: &str) -> EventKind {
    EventKind::Message {
        role: Role::Agent,
        text: text.into(),
        message_id: Some("m1".into()),
        attachments: Vec::new(),
    }
}

#[test]
fn a_live_event_the_newest_read_already_had_is_not_said_twice() {
    let mut last = Last::default();
    last.absorb(&event(7, said("the answer")));
    last.absorb(&event(7, said("the answer")));
    assert_eq!(last.said, "the answer");
    // The same message at a newer position is the answer still streaming.
    last.absorb(&event(8, said(" and more")));
    assert_eq!(last.said, "the answer and more");
}
