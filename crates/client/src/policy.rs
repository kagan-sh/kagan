use kg_domain::{Op, ThreadOp};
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
        ClientFrame::Dispatch { op, .. } => read_only_op(op),
        _ => false,
    }
}

fn read_only_op(op: &Op) -> bool {
    match op {
        Op::Thread(op) => matches!(
            op,
            ThreadOp::Get { .. }
                | ThreadOp::List { .. }
                | ThreadOp::Screen { .. }
                | ThreadOp::Details { .. }
                | ThreadOp::Links { .. }
                | ThreadOp::Queue { .. }
                | ThreadOp::Events { .. }
                | ThreadOp::Tools { .. }
                | ThreadOp::Files { .. }
                | ThreadOp::Interactions { .. }
                | ThreadOp::Search { .. }
                | ThreadOp::Terminal(kg_domain::TerminalOp::List { .. })
        ),
        Op::Status { .. }
        | Op::Guide { .. }
        | Op::Sidebar
        | Op::Project(kg_domain::ProjectOp::List | kg_domain::ProjectOp::Get { .. })
        | Op::Program(
            kg_domain::ProgramOp::Discover { .. }
            | kg_domain::ProgramOp::AcpCatalog
            | kg_domain::ProgramOp::List { .. },
        )
        | Op::Environment(
            kg_domain::EnvironmentOp::Get { .. } | kg_domain::EnvironmentOp::Branches { .. },
        )
        | Op::Env(kg_domain::EnvOp::List { .. })
        | Op::Automation(kg_domain::AutomationOp::List { .. })
        | Op::Plugin(
            kg_domain::PluginOp::Logs { .. }
            | kg_domain::PluginOp::Types { .. }
            | kg_domain::PluginOp::List
            | kg_domain::PluginOp::Outdated,
        )
        | Op::Theme(kg_domain::ThemeOp::Get | kg_domain::ThemeOp::Folder)
        | Op::Preference(kg_domain::PreferenceOp::Get { .. })
        | Op::Instructions(kg_domain::InstructionsOp::Get { .. })
        | Op::Keymap(
            kg_domain::KeymapOp::Get
            | kg_domain::KeymapOp::Export { .. }
            | kg_domain::KeymapOp::Check { .. },
        )
        | Op::Surface(
            kg_domain::SurfaceOp::List
            | kg_domain::SurfaceOp::Threads
            | kg_domain::SurfaceOp::Snapshot { .. },
        )
        | Op::Skill(
            kg_domain::SkillOp::List { .. }
            | kg_domain::SkillOp::Show { .. }
            | kg_domain::SkillOp::Files { .. },
        )
        | Op::Browser(
            kg_domain::BrowserOp::Status { .. }
            | kg_domain::BrowserOp::Snapshot { .. }
            | kg_domain::BrowserOp::Console { .. }
            | kg_domain::BrowserOp::Tabs { .. },
        )
        | Op::Diff(
            kg_domain::DiffOp::List { .. }
            | kg_domain::DiffOp::Show { .. }
            | kg_domain::DiffOp::Commits { .. }
            | kg_domain::DiffOp::Annotations { .. },
        )
        | Op::Preview(kg_domain::PreviewOp::Show { .. } | kg_domain::PreviewOp::Image { .. }) => {
            true
        }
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
