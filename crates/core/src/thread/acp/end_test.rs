use kg_domain::TurnOutcome;

use super::{FailureKind, tagged};

#[test]
fn quota_auth_and_transport_errors_read_their_kind() {
    assert_eq!(
        FailureKind::classify("provider.budget-limit on turn 1"),
        FailureKind::Quota
    );
    assert_eq!(
        FailureKind::classify("HTTP 429 provider.quota, retryAfterMs: 12367000"),
        FailureKind::Quota
    );
    assert_eq!(
        FailureKind::classify("invalid api key for the provider"),
        FailureKind::Auth
    );
    assert_eq!(
        FailureKind::classify("connection reset by peer"),
        FailureKind::Transport
    );
    assert_eq!(
        FailureKind::classify("the agent refused to continue"),
        FailureKind::Provider
    );
}

#[test]
fn a_failed_turn_keeps_its_error_and_names_its_kind() {
    let error = tagged(
        TurnOutcome::Failed,
        Some("provider.quota with retryAfterMs: 12367000".into()),
    )
    .expect("a failed tag");
    assert!(
        error.starts_with("provider.quota with retryAfterMs: 12367000"),
        "{error}"
    );
    assert!(error.contains("[quota, retry in 206m]"), "{error}");
    assert_eq!(
        tagged(
            TurnOutcome::Failed,
            Some("the agent refused to continue".into())
        )
        .expect("a failed tag"),
        "the agent refused to continue [provider]",
    );
    assert_eq!(
        tagged(
            TurnOutcome::Completed,
            Some("the agent refused to continue".into())
        ),
        Some("the agent refused to continue".into()),
        "only a failure is tagged"
    );
    assert!(tagged(TurnOutcome::Failed, None).is_none());
}
