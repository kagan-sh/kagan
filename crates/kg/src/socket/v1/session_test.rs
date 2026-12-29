use std::{
    io,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Waker},
    time::Duration,
};

use super::*;
use crate::socket::v1::transport::{BoxWrite, Outgoing};

#[derive(Default)]
struct BlockedState {
    released: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl BlockedState {
    fn release(&self) {
        self.released.store(true, Ordering::Release);
        if let Some(waker) = kg_process::lock(&self.waker).take() {
            waker.wake();
        }
    }
}

struct BlockedWrite {
    state: Arc<BlockedState>,
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl tokio::io::AsyncWrite for BlockedWrite {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        _buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.state.released.load(Ordering::Acquire) {
            return Poll::Ready(Err(io::Error::other("released")));
        }
        if let Some(entered) = kg_process::lock(&self.entered).take() {
            let _ = entered.send(());
        }
        *kg_process::lock(&self.state.waker) = Some(cx.waker().clone());
        Poll::Pending
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn blocked_outgoing() -> (Outgoing, Arc<BlockedState>, std::sync::mpsc::Receiver<()>) {
    let state = Arc::new(BlockedState::default());
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let writer: BoxWrite = Box::pin(BlockedWrite {
        state: Arc::clone(&state),
        entered: Mutex::new(Some(entered_tx)),
    });
    (Outgoing::Plain(writer), state, entered_rx)
}

#[test]
fn coalesced_events_replace_queued_entries_in_place() {
    let (outgoing, state, entered) = blocked_outgoing();
    let (session, _stopped) = Session::open_with(outgoing, false);
    let key = CoalesceKey::Pending;
    assert!(session.send_coalesced(
        key.clone(),
        &HostFrame::Event(HostEvent::PendingChanged {
            pending: Vec::new(),
        }),
    ));
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("writer entered its first write");
    let pending = vec![kg_domain::PendingInteraction {
        id: kg_domain::PendingInteractionId("i1".into()),
        thread_id: ThreadId("t1".into()),
        title: "Approve?".into(),
        options: Vec::new(),
        fields: None,
        detail: None,
        other: false,
        created_at: kg_domain::Timestamp(1),
    }];
    assert!(session.send_coalesced(
        key.clone(),
        &HostFrame::Event(HostEvent::PendingChanged {
            pending: pending.clone(),
        }),
    ));
    let session_state = session.lock_state();
    assert_eq!(session_state.outbound.queue.len(), 1);
    assert!(
        session_state.outbound.queue[0]
            .line
            .contains("\"Approve?\"")
    );
    drop(session_state);
    state.release();
    session.disconnect();
}

#[test]
fn a_full_outbound_queue_disconnects_the_session() {
    let (outgoing, state, entered) = blocked_outgoing();
    let (session, _stopped) = Session::open_with(outgoing, false);
    assert!(session.send(&HostFrame::Pong { seq: 0 }));
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("writer entered its first write");
    for seq in 1..=OUTBOUND {
        assert!(!session.is_closed());
        assert!(session.send(&HostFrame::Pong {
            seq: u64::try_from(seq).unwrap_or(u64::MAX),
        }));
    }
    assert!(!session.is_closed());
    assert!(!session.send(&HostFrame::Pong { seq: 100 }));
    assert!(session.is_closed());
    state.release();
}

#[test]
fn older_replay_generation_cannot_emit_or_clear_newer_replay() {
    let (outgoing, state, _entered) = blocked_outgoing();
    let (session, _stopped) = Session::open_with(outgoing, false);
    let thread = ThreadId("thr_gen".into());
    let first = session
        .subscribe_topics(
            vec![Topic::ThreadEvents {
                thread_id: thread.clone(),
            }],
            std::slice::from_ref(&thread),
            0,
            true,
        )
        .expect("first subscribe");
    let second = session
        .subscribe_topics(
            vec![Topic::ThreadEvents {
                thread_id: thread.clone(),
            }],
            std::slice::from_ref(&thread),
            0,
            true,
        )
        .expect("second subscribe");
    assert_ne!(first[0].generation, second[0].generation);
    let event = |seq| kg_domain::Event {
        thread_id: thread.clone(),
        seq,
        at: kg_domain::Timestamp(i64::try_from(seq).unwrap()),
        kind: kg_domain::EventKind::Idle,
    };
    assert!(matches!(
        session.emit_replay_event(&event(5), first[0].generation),
        ReplayEmit::Stale
    ));
    assert!(matches!(
        session.take_deferred_replay(&thread, first[0].generation),
        DeferredReplay::Stale
    ));
    session.abort_replay(&thread, first[0].generation);
    assert!(session.deliver_thread_event(&event(1)));
    let DeferredReplay::Events(deferred) =
        session.take_deferred_replay(&thread, second[0].generation)
    else {
        panic!("newer replay must stay active");
    };
    assert_eq!(deferred.len(), 1);
    assert_eq!(deferred[0].seq, 1);
    assert!(matches!(
        session.take_deferred_replay(&thread, second[0].generation),
        DeferredReplay::Done
    ));
    session.unsubscribe(vec![Topic::ThreadEvents {
        thread_id: thread.clone(),
    }]);
    let third = session
        .subscribe_topics(
            vec![Topic::ThreadEvents {
                thread_id: thread.clone(),
            }],
            std::slice::from_ref(&thread),
            0,
            true,
        )
        .expect("third subscribe");
    assert_eq!(third[0].after, 0);
    state.release();
    session.disconnect();
}

#[test]
fn spawn_job_runs_off_the_session_thread_on_tokio() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (outgoing, _state, _entered) = blocked_outgoing();
    let (session, _stopped) = Session::open_with(outgoing, false);
    let started = spawn_job(&session, move || {
        let name = std::thread::current().name().map(str::to_owned);
        let _ = entered_tx.send(name);
        HostFrame::Grid { id: 1, grid: None }
    });
    assert!(started);
    let name = entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("job ran");
    assert_ne!(name.as_deref(), Some("kg-socket-v1-job"));
    session.disconnect();
}
