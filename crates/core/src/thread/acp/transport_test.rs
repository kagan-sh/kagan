//! The agent's lines as they arrive, and the frames the pump reads once the agent stops writing.

use super::{LINE_MAX, Lines, Output, pump};

use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::gpui;
use crate::tests::test_support::kg_test;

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

#[kg_test]
async fn a_stop_after_the_agent_spoke_still_reads_what_it_said(cx: &mut TestAppContext) {
    let seen = pumped_frames(&[spoke("one"), spoke("two")], 2, cx).await;
    assert_eq!(
        seen, 2,
        "the frames the agent wrote before its output ended are read"
    );
}

// The fake agent is a test binary, so libtest prints its own summary on the same stdout the
// protocol uses, and under load those lines are read while the process is ending. An answer to
// one is a write to a closed pipe, and the failed write came back as the agent's failure.
#[kg_test]
async fn a_line_the_agent_prints_for_itself_is_not_a_frame(cx: &mut TestAppContext) {
    let seen = pumped_frames(
        &[
            spoke("hi"),
            "running 1 test".to_owned(),
            "test result: ok. 1 passed".to_owned(),
        ],
        4,
        cx,
    )
    .await;
    assert_eq!(seen, 1, "only the agent's messages are frames");
}

async fn pumped_frames(lines: &[String], capacity: usize, cx: &mut TestAppContext) -> usize {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    cx.executor().allow_parking();
    let (sender, read) = async_channel::bounded(capacity);
    for line in lines {
        sender.try_send(line.clone()).unwrap();
    }
    drop(sender);
    let (frames, mut inbound) = futures::channel::mpsc::channel(4);
    let seen = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&seen);
    let connection = async move {
        use futures::StreamExt as _;
        while inbound.next().await.is_some() {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    };
    let runtime = crate::test_runtime!(
        gpui,
        cx.background_executor.clone(),
        cx.foreground_executor.to_send()
    );
    pump(read, frames, connection, &runtime).await.unwrap();
    seen.load(Ordering::Relaxed)
}

#[kg_test]
fn an_idle_pump_wakes_nothing(cx: &mut TestAppContext) {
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
    let runtime = crate::test_runtime!(gpui, executor.clone(), cx.foreground_executor.to_send());
    let (lines, read) = async_channel::bounded(1);
    let (frames, _inbound) = futures::channel::mpsc::channel(4);
    let mut pumping = Box::pin(pump(
        read,
        frames,
        std::future::pending::<Result<(), super::AcpError>>(),
        &runtime,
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

#[kg_test]
fn a_full_frame_queue_stops_reading_the_agent_lines(cx: &mut TestAppContext) {
    let runtime = crate::test_runtime!(
        gpui,
        cx.background_executor.clone(),
        cx.foreground_executor.to_send()
    );
    let (lines_tx, lines_rx) = async_channel::bounded(3);
    for n in 0..3 {
        lines_tx.try_send(spoke(&format!("{n}"))).unwrap();
    }
    let probe = lines_rx.clone();
    let (frames_tx, _frames_rx) = futures::channel::mpsc::channel(1);
    let mut pumping = Box::pin(pump(
        lines_rx,
        frames_tx,
        std::future::pending::<Result<(), super::AcpError>>(),
        &runtime,
    ));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(matches!(
        std::future::Future::poll(pumping.as_mut(), &mut context),
        std::task::Poll::Pending
    ));
    assert!(
        probe.try_recv().is_ok(),
        "the pump drained past the full frame queue"
    );
    assert!(
        probe.try_recv().is_err(),
        "the line queue still holds backpressure"
    );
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

#[test]
fn lines_handles_multi_buffer_crlf_and_invalid_utf8() {
    struct ChunkedOutput {
        chunks: Vec<Vec<u8>>,
        index: usize,
    }
    impl Output for ChunkedOutput {
        fn fill(&mut self, into: &mut [u8]) -> Option<usize> {
            let chunk = self.chunks.get(self.index)?;
            let n = chunk.len().min(into.len());
            into[..n].copy_from_slice(&chunk[..n]);
            self.index += 1;
            Some(n)
        }
    }
    let long = "a".repeat(12_000);
    let mut second = b"first\r\n".to_vec();
    second.extend_from_slice(long.as_bytes());
    second.extend_from_slice(b"\nbad\xffutf8\r\ntail_without_nl");
    let chunks: Vec<Vec<u8>> = second.chunks(1024).map(<[u8]>::to_vec).collect();
    let mut lines = Lines::new(ChunkedOutput { chunks, index: 0 });
    assert_eq!(lines.next().as_deref(), Some("first"));
    assert_eq!(lines.next().as_deref(), Some(long.as_str()));
    assert_eq!(lines.next().as_deref(), Some("bad\u{fffd}utf8"));
    assert_eq!(lines.next().as_deref(), Some("tail_without_nl"));
    assert_eq!(lines.next(), None);
}
