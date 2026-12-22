use kg_domain::{UsageAccount, UsageProvider, UsageStatus};

pub(super) struct Answer {
    pub(super) account: UsageAccount,
    pub(super) busy: bool,
}

pub(super) fn plain(provider: UsageProvider, status: UsageStatus, now: i64) -> Answer {
    Answer {
        account: UsageAccount {
            provider,
            email: None,
            plan: None,
            windows: Vec::new(),
            status,
            fetched_at: Some(now),
        },
        busy: false,
    }
}

pub(super) fn error(message: &str) -> UsageStatus {
    UsageStatus::Error {
        message: message.to_owned(),
    }
}

pub(super) fn as_text(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub(super) fn as_time(value: &serde_json::Value) -> Option<i64> {
    value
        .as_str()?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_second)
}
