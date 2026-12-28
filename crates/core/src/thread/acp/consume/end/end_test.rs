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

#[test]
fn retry_after_counts_seconds_and_refuses_dates_and_bare_numbers() {
    assert_eq!(
        FailureKind::retry_after_ms("Retry-After: 120"),
        Some(120_000)
    );
    assert_eq!(
        FailureKind::retry_after_ms("retry_after_seconds: 60"),
        Some(60_000)
    );
    assert_eq!(
        FailureKind::retry_after_ms("Retry-After: Wed, 21 Oct 2026 07:28:00 GMT"),
        None
    );
    assert_eq!(
        FailureKind::retry_after_ms("retryAfterMs: null, status: 429"),
        None
    );
    assert_eq!(
        FailureKind::retry_after_ms("provider.quota with retryAfterMs: 12367000"),
        Some(12_367_000)
    );
    assert_eq!(
        FailureKind::retry_after_ms("délai retry-after: 5"),
        Some(5_000),
        "non-ASCII words before the key do not panic"
    );
}

#[test]
fn status_codes_need_boundaries_and_auth_needs_its_own_words() {
    assert_eq!(
        FailureKind::classify("git commit failed: missing author"),
        FailureKind::Provider
    );
    assert_eq!(
        FailureKind::classify("connection refused on 127.0.0.1:4290"),
        FailureKind::Transport
    );
    assert_eq!(
        FailureKind::classify("request timed out after 4010ms"),
        FailureKind::Transport
    );
    assert_eq!(
        FailureKind::classify("HTTP 429 too many requests"),
        FailureKind::Quota
    );
    assert_eq!(
        FailureKind::classify("request failed with 401"),
        FailureKind::Auth
    );
}
