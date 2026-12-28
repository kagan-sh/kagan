use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

use crate::host::database::Result;

use super::{Fixture, idle_thread, op, program, started};

async fn wait_event(
    id: &ThreadId,
    kind: &str,
    after_seq: Option<u64>,
    timeout_ms: u64,
    cx: &mut TestAppContext,
) -> Result<OpResult> {
    op(
        Op::Thread(ThreadOp::WaitEvent {
            id: id.clone(),
            kind: kind.into(),
            after_seq,
            timeout_ms,
        }),
        cx,
    )
    .await
}

#[kg_test]
async fn an_unknown_event_kind_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let error = wait_event(&id, "nope", None, 10, cx).await.unwrap_err();
    assert!(
        matches!(error, OpError::Invalid(ref message) if message.contains("unknown event type")),
        "{error}"
    );
}

#[kg_test]
async fn wait_event_takes_the_prefix_and_skips_events_at_or_before_after_seq(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let OpResult::Event(Some(started)) = wait_event(&id, "thread.started", None, 1_000, cx)
        .await
        .unwrap()
    else {
        panic!("started")
    };
    assert_eq!(started.kind, EventKind::Started);
    let OpResult::Event(None) = wait_event(&id, "started", Some(started.seq), 0, cx)
        .await
        .unwrap()
    else {
        panic!("an event at after_seq must not repeat")
    };
}

#[kg_test]
async fn a_timeout_returns_no_event(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let OpResult::Event(None) = wait_event(&id, "answered", None, 0, cx).await.unwrap() else {
        panic!("timeout")
    };
}

#[kg_test]
async fn events_read_takes_one_kind_and_the_thread_prefix(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let project = fixture.project.clone();
    fixture
        .restart(cx, move |store| {
            let record = idle_thread("thr_kind", project);
            store.put_thread(&record).unwrap();
            let id = ThreadId("thr_kind".into());
            store
                .append_events(
                    &id,
                    Timestamp(1),
                    [
                        EventKind::Created,
                        EventKind::Message {
                            role: Role::Agent,
                            text: "the answer".into(),
                            message_id: None,
                            origin: None,
                            attachments: Vec::new(),
                        },
                        EventKind::Idle,
                    ],
                )
                .unwrap();
        })
        .await;
    let OpResult::Events(events) = op(
        Op::Thread(ThreadOp::Events {
            id: ThreadId("thr_kind".into()),
            after_seq: None,
            before_seq: None,
            limit: None,
            order: None,
            kind: Some("thread.message".into()),
            all: false,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("events")
    };
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.type_name())
            .collect::<Vec<_>>(),
        ["message"],
        "only the messages, whether the kind is named plain or with its prefix"
    );
}

#[kg_test]
async fn wait_event_for_a_missing_thread_is_not_found(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let error = wait_event(&ThreadId("thr_missing".into()), "started", None, 0, cx)
        .await
        .unwrap_err();
    assert!(matches!(error, OpError::NotFound(_)), "{error}");
}

async fn read_events(
    id: &ThreadId,
    before_seq: Option<u64>,
    limit: Option<u32>,
    order: Option<Order>,
    all: bool,
    cx: &mut TestAppContext,
) -> Result<OpResult> {
    op(
        Op::Thread(ThreadOp::Events {
            id: id.clone(),
            after_seq: None,
            before_seq,
            limit,
            order,
            kind: None,
            all,
        }),
        cx,
    )
    .await
}

#[kg_test]
async fn an_events_read_answers_one_page_and_all_when_it_asks(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let project = fixture.project.clone();
    fixture
        .restart(cx, move |store| {
            let record = idle_thread("thr_page", project);
            store.put_thread(&record).unwrap();
            store
                .append_events(
                    &ThreadId("thr_page".into()),
                    Timestamp(1),
                    (0..500).map(|_| EventKind::Idle),
                )
                .unwrap();
        })
        .await;
    let id = ThreadId("thr_page".into());
    let seqs = |result: Result<OpResult>| {
        let OpResult::Events(events) = result.unwrap() else {
            panic!("events")
        };
        events.iter().map(|event| event.seq).collect::<Vec<_>>()
    };

    assert_eq!(
        seqs(read_events(&id, None, None, None, false, cx).await),
        (1..=u64::from(EVENTS_PAGE)).collect::<Vec<_>>(),
        "a read with no limit is one page, oldest first"
    );
    assert_eq!(
        seqs(read_events(&id, None, Some(3), None, false, cx).await),
        [1, 2, 3]
    );
    assert_eq!(
        seqs(read_events(&id, Some(201), Some(3), Some(Order::Desc), false, cx).await),
        [200, 199, 198],
        "the page above a seq is read newest first"
    );
    assert_eq!(
        seqs(read_events(&id, None, None, None, true, cx).await),
        (1..=500).collect::<Vec<_>>(),
        "--all reads the whole log"
    );
    let error = read_events(&id, None, Some(5000), None, false, cx)
        .await
        .unwrap_err();
    let refusal = format!("at most {EVENTS_PAGE_MAX} events a read");
    assert!(
        matches!(error, OpError::Invalid(ref message) if message.contains(&refusal)),
        "{error}"
    );
    let error = read_events(&id, None, Some(5000), None, true, cx)
        .await
        .unwrap_err();
    assert!(
        matches!(error, OpError::Invalid(_)),
        "a read takes --all or --limit, not both: {error}"
    );
}
