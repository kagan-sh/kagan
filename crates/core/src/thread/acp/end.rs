use kg_domain::{ThreadId, ThreadStatus, TurnOutcome};

use super::control::withdraw_questions;
use crate::host::database::Result;
use crate::thread::queue;
use crate::thread::terminal::waiting;
use crate::thread::turn_state::Signal;
use crate::workspace::WorkspaceHandle;

#[cfg(test)]
#[path = "end_test.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FailureKind {
    Quota,
    Auth,
    Transport,
    Provider,
}

impl FailureKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Quota => "quota",
            Self::Auth => "auth",
            Self::Transport => "transport",
            Self::Provider => "provider",
        }
    }

    pub(super) fn classify(error: &str) -> Self {
        let lower = error.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        if has(&[
            "quota",
            "budget-limit",
            "budget_limit",
            "rate limit",
            "rate-limit",
            "ratelimit",
            "too many requests",
            "retryafter",
            "retry_after",
            "retry-after",
        ]) || has_code(&lower, "429")
        {
            Self::Quota
        } else if has(&[
            "unauthenticated",
            "unauthorized",
            "auth_error",
            "auth-error",
            "auth error",
            "auth failed",
            "authentication",
            "oauth",
            "forbidden",
            "invalid api key",
            "invalid_api_key",
        ]) || has_code(&lower, "401")
            || has_code(&lower, "403")
        {
            Self::Auth
        } else if has(&[
            "connection",
            "timeout",
            "timed out",
            "network",
            "econn",
            "socket",
            "transport",
            "broken pipe",
            "reset by peer",
        ]) {
            Self::Transport
        } else {
            Self::Provider
        }
    }

    fn retry_after_ms(error: &str) -> Option<u64> {
        const KEYS: &[(&str, bool)] = &[
            ("retry_after_ms", true),
            ("retry-after-ms", true),
            ("retryafterms", true),
            ("retry_after_seconds", false),
            ("retry-after-seconds", false),
            ("retryafterseconds", false),
            ("retry-after", false),
            ("retry_after", false),
            ("retryafter", false),
        ];
        let lower = error.to_lowercase();
        let bytes = lower.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if !lower.is_char_boundary(at) {
                at += 1;
                continue;
            }
            let mut found = None;
            for (key, millis) in KEYS {
                if lower[at..].starts_with(key) {
                    found = Some((key.len(), *millis));
                    break;
                }
            }
            if let Some((len, millis)) = found {
                let mut digits = at + len;
                while digits < bytes.len()
                    && matches!(
                        bytes[digits],
                        b':' | b'=' | b'"' | b'\'' | b' ' | b'\t' | b'\n' | b'\r'
                    )
                {
                    digits += 1;
                }
                let start = digits;
                while digits < bytes.len() && bytes[digits].is_ascii_digit() {
                    digits += 1;
                }
                if start != digits {
                    let wait: u64 = lower[start..digits].parse().ok()?;
                    return Some(if millis {
                        wait
                    } else {
                        wait.checked_mul(1_000)?
                    });
                }
                at += len;
            } else {
                at += 1;
            }
        }
        None
    }

    fn wait(ms: u64) -> String {
        if ms < 1_000 {
            format!("{ms}ms")
        } else if ms < 60_000 {
            format!("{}s", ms / 1_000)
        } else {
            format!("{}m", ms / 60_000)
        }
    }
}

fn has_code(haystack: &str, code: &str) -> bool {
    haystack.match_indices(code).any(|(at, _)| {
        let before = haystack[..at]
            .bytes()
            .last()
            .is_none_or(|cell| !cell.is_ascii_digit());
        let after = haystack[at + code.len()..]
            .bytes()
            .next()
            .is_none_or(|cell| !cell.is_ascii_digit());
        before && after
    })
}

pub(super) fn tagged(outcome: TurnOutcome, error: Option<String>) -> Option<String> {
    if outcome != TurnOutcome::Failed {
        return error;
    }
    let text = error?;
    let kind = FailureKind::classify(&text);
    let wait = FailureKind::retry_after_ms(&text).map_or_else(String::new, |ms| {
        format!(", retry in {}", FailureKind::wait(ms))
    });
    Some(format!("{text} [{}{wait}]", kind.tag()))
}

pub(super) async fn turn_done(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    outcome: TurnOutcome,
    error: Option<String>,
) -> Result<()> {
    // A response that arrives after Stop or the end must not write a turn or a wait on a stopped
    // thread, and a run the agent started by itself has no open turn to end.
    let (status, open) =
        handle.read_thread(id, |thread| (thread.record.status, thread.turn.open()))?;
    if status != ThreadStatus::Active || !open {
        return Ok(());
    }
    let now = handle.runtime()?.now();
    handle.update_thread(id, |thread| {
        thread.turn.apply(Signal::PromptDone, now);
        thread.busy = thread.turn.open();
    })?;
    handle.wake_watch()?;
    // The turn is closed, and the front row stays put until it goes, so a send that lands now waits
    // behind it instead of opening the next turn first.
    let ending = queue::begin_end(handle, id);
    handle.hold(crate::workspace::Hold::TurnEnd).await;
    // A question the agent asked and left behind is about a turn that is over: the card goes.
    let ended = withdraw_questions(handle, id).await;
    let ended = match ended {
        Ok(()) => waiting(handle, id.clone(), Some((outcome, tagged(outcome, error)))).await,
        Err(error) => Err(error),
    };
    // The turn is over, so the oldest message written during it goes now, once.
    drop(ending);
    queue::drain(handle, id).await;
    ended
}
