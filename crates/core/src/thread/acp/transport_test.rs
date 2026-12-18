//! The agent's lines as they arrive, and the frames the pump reads once the agent stops writing.

use super::{LINE_MAX, Lines, Output, pump};

struct Bytes(std::io::Cursor<Vec<u8>>);

impl Output for Bytes {
    fn fill(&mut self, into: &mut [u8]) -> Option<usize> {
        use std::io::Read as _;
        match self.0.read(into) {
            Ok(0) | Err(_) => None,
            Ok(read) => Some(read),
        }
    }
}

#[test]
fn a_line_longer_than_kagan_keeps_is_cut_and_the_next_one_still_arrives() {
    let long = "a".repeat(LINE_MAX * 2);
    let mut lines = Lines::new(Bytes(std::io::Cursor::new(
        format!("{long}\nlast").into_bytes(),
    )));
    let first = lines.next().unwrap();
    assert_eq!(first.len(), LINE_MAX);
    assert!(lines.noted, "the person is told the line was cut");
    assert_eq!(
        lines.next().as_deref(),
        Some("last"),
        "the rest of the long line is not a line"
    );
}

#[gpui::test]
async fn a_stop_after_the_agent_spoke_still_reads_what_it_said(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    cx.executor().allow_parking();
    let (lines, read) = async_channel::bounded(2);
    let (frames, mut inbound) = futures::channel::mpsc::unbounded();
    lines.try_send(spoke("one")).unwrap();
    lines.try_send(spoke("two")).unwrap();
    drop(lines);
    let seen = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&seen);
    let connection = async move {
        use futures::StreamExt as _;
        while inbound.next().await.is_some() {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    };
    pump(read, frames, connection, &cx.background_executor)
        .await
        .unwrap();
    assert_eq!(
        seen.load(Ordering::Relaxed),
        2,
        "the frames the agent wrote before its output ended are read"
    );
}

// The fake agent is a test binary, so libtest prints its own summary on the same stdout the
// protocol uses, and under load those lines are read while the process is ending. An answer to
// one is a write to a closed pipe, and the failed write came back as the agent's failure.
#[gpui::test]
async fn a_line_the_agent_prints_for_itself_is_not_a_frame(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    cx.executor().allow_parking();
    let (lines, read) = async_channel::bounded(4);
    let (frames, mut inbound) = futures::channel::mpsc::unbounded();
    lines.try_send(spoke("hi")).unwrap();
    lines.try_send("running 1 test".to_owned()).unwrap();
    lines
        .try_send("test result: ok. 1 passed".to_owned())
        .unwrap();
    drop(lines);
    let seen = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&seen);
    let connection = async move {
        use futures::StreamExt as _;
        while inbound.next().await.is_some() {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    };
    pump(read, frames, connection, &cx.background_executor)
        .await
        .unwrap();
    assert_eq!(
        seen.load(Ordering::Relaxed),
        1,
        "only the agent's messages are frames"
    );
}

#[gpui::test]
fn an_idle_pump_wakes_nothing(cx: &mut gpui::TestAppContext) {
    use std::future::Future as _;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Wake, Waker};
    use std::time::Duration;

    #[derive(Default)]
    struct Wakes(AtomicUsize);

    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let executor = cx.executor();
    let (lines, read) = async_channel::bounded(1);
    let (frames, _inbound) = futures::channel::mpsc::unbounded();
    let mut pumping = Box::pin(pump(
        read,
        frames,
        std::future::pending::<Result<(), super::AcpError>>(),
        &executor,
    ));
    let counter = Arc::new(Wakes::default());
    let waker = Waker::from(Arc::clone(&counter));
    let mut context = Context::from_waker(&waker);
    assert!(matches!(pumping.as_mut().poll(&mut context), Poll::Pending));
    for _ in 0..40 {
        executor.advance_clock(Duration::from_millis(250));
        if counter.0.load(Ordering::SeqCst) > 0 {
            assert!(matches!(pumping.as_mut().poll(&mut context), Poll::Pending));
        }
    }
    assert_eq!(
        counter.0.load(Ordering::SeqCst),
        0,
        "an idle pump wakes nothing over ten seconds"
    );
    drop(lines);
}

fn spoke(text: &str) -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": "ses_one",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text},
            },
        },
    })
    .to_string()
}
