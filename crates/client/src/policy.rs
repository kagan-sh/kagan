use kg_protocol::{ClientFrame, Topic};
use tokio::sync::mpsc;

use crate::noise::ConnEvent;

pub(crate) fn has_stale_receipt(frame: &ClientFrame) -> bool {
    matches!(
        frame,
        ClientFrame::PersonAnswer {
            receipt: Some(_),
            ..
        } | ClientFrame::CancelQuestion {
            receipt: Some(_),
            ..
        } | ClientFrame::ApproveSetup {
            receipt: Some(_),
            ..
        }
    )
}

pub(crate) fn replayable_frame(frame: &ClientFrame) -> bool {
    match frame {
        ClientFrame::Grid { .. } => true,
        ClientFrame::Dispatch { op, .. } => op.is_read_only(),
        _ => false,
    }
}

pub(crate) fn backoff_delay(base: std::time::Duration, attempt: u32) -> std::time::Duration {
    const MAX_DELAY: std::time::Duration = std::time::Duration::from_secs(30);
    let exponent = attempt.min(6);
    let scaled = base.saturating_mul(1_u32 << exponent).min(MAX_DELAY);
    let nanos = base.as_nanos();
    let span = u64::try_from(nanos / 2).unwrap_or(u64::MAX).max(1);
    let jitter = if nanos == 0 {
        std::time::Duration::ZERO
    } else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.subsec_nanos());
        std::time::Duration::from_nanos(u64::from(now) % span)
    };
    scaled.saturating_add(jitter.min(base / 2))
}

pub(crate) fn base_topics() -> Vec<Topic> {
    vec![
        Topic::Workspace,
        Topic::Interactions,
        Topic::Notifications,
        Topic::Preferences,
    ]
}

pub(crate) async fn recv_optional(
    receiver: Option<&mut mpsc::UnboundedReceiver<ConnEvent>>,
) -> Option<ConnEvent> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

pub(crate) async fn sleep_optional(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
