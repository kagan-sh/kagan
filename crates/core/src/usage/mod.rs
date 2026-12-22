mod agy;
mod ask;
mod claude;
mod codex;
mod http;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_domain::{UsageAccount, UsageOp, UsageProvider, UsageStatus};

use crate::runtime::Runtime;

pub(crate) use ask::run;
#[cfg(any(test, feature = "test"))]
pub use ask::{
    advance_usage_clock, use_agy_path, use_agy_timeout, use_claude_path, use_claude_timeout,
    use_codex_source, use_codex_timeout,
};

const FRESH_FOR: Duration = Duration::from_secs(120);
const FLOOR: Duration = Duration::from_secs(30);
const BACKOFF: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(300)];

struct Entry {
    account: UsageAccount,
    read_at: Instant,
    next_ask: Instant,
    busy_runs: usize,
}

pub(super) struct Answer {
    pub(super) account: UsageAccount,
    pub(super) busy: bool,
}

#[derive(Clone)]
enum Search {
    Off,
    Login,
    #[cfg(any(test, feature = "test"))]
    Path {
        path: Option<OsString>,
        home: Option<PathBuf>,
    },
}

impl Search {
    fn folders(&self) -> Option<(Option<OsString>, Option<PathBuf>)> {
        match self {
            Self::Off => None,
            Self::Login => Some((kg_process::user_path(), crate::host::program::user_home())),
            #[cfg(any(test, feature = "test"))]
            Self::Path { path, home } => Some((path.clone(), home.clone())),
        }
    }
}

#[derive(Clone)]
struct Cli {
    search: Search,
    timeout: Duration,
}

#[derive(Clone)]
pub(super) struct Sources {
    claude: Cli,
    codex: codex::Source,
    agy: Cli,
}

pub(crate) struct Cache {
    entries: BTreeMap<UsageProvider, Entry>,
    waiting: BTreeMap<UsageProvider, Instant>,
    sources: Sources,
    skew: Duration,
    runtime: Runtime,
}

impl Cache {
    pub(crate) fn new(runtime: Runtime) -> Self {
        Self {
            entries: BTreeMap::new(),
            waiting: BTreeMap::new(),
            sources: if cfg!(any(test, feature = "test")) {
                Sources {
                    claude: Cli {
                        search: Search::Off,
                        timeout: claude::TIMEOUT,
                    },
                    codex: codex::Source::dead(),
                    agy: Cli {
                        search: Search::Off,
                        timeout: agy::TIMEOUT,
                    },
                }
            } else {
                Sources {
                    claude: Cli {
                        search: Search::Login,
                        timeout: claude::TIMEOUT,
                    },
                    codex: codex::Source::live(),
                    agy: Cli {
                        search: Search::Login,
                        timeout: agy::TIMEOUT,
                    },
                }
            },
            skew: Duration::ZERO,
            runtime,
        }
    }

    fn now(&self) -> Instant {
        self.runtime.now() + self.skew
    }

    // The providers to ask now. A provider that is asked gets its floor before its answer comes
    // back, so an ask that lands while the first one runs waits for it.
    fn plan(&mut self, op: UsageOp, now: Instant) -> Vec<UsageProvider> {
        let mut asks = Vec::new();
        for provider in UsageProvider::ALL {
            if let Some(entry) = self.entries.get_mut(&provider) {
                if now < entry.next_ask
                    || (op == UsageOp::Show && now.duration_since(entry.read_at) < FRESH_FOR)
                {
                    continue;
                }
                entry.next_ask = now + FLOOR;
            } else {
                if self
                    .waiting
                    .get(&provider)
                    .is_some_and(|until| now < *until)
                {
                    continue;
                }
                self.waiting.insert(provider, now + FLOOR);
            }
            asks.push(provider);
        }
        asks
    }

    fn apply(&mut self, provider: UsageProvider, answer: Option<Answer>, started: Instant) {
        self.waiting.remove(&provider);
        let Some(Answer { account, busy }) = answer else {
            self.entries.remove(&provider);
            self.waiting.insert(provider, started + FLOOR);
            return;
        };
        let previous = self.entries.remove(&provider);
        let account = match (&account.status, previous.as_ref()) {
            (UsageStatus::Error { .. }, Some(last))
                if matches!(last.account.status, UsageStatus::Ok | UsageStatus::Stale) =>
            {
                UsageAccount {
                    status: UsageStatus::Stale,
                    ..last.account.clone()
                }
            }
            _ => account,
        };
        let busy_runs = if busy {
            previous.as_ref().map_or(0, |last| last.busy_runs) + 1
        } else {
            0
        };
        let wait = if busy {
            BACKOFF[(busy_runs - 1).min(BACKOFF.len() - 1)]
        } else {
            FLOOR
        };
        self.entries.insert(
            provider,
            Entry {
                account,
                read_at: started,
                next_ask: started + wait,
                busy_runs,
            },
        );
    }

    pub(crate) fn accounts(&self) -> Vec<UsageAccount> {
        self.entries
            .values()
            .map(|entry| entry.account.clone())
            .collect()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.waiting.clear();
    }

    #[cfg(any(test, feature = "test"))]
    fn use_source(&mut self, home: Option<std::path::PathBuf>, url: String) {
        self.sources.codex.home = home;
        self.sources.codex.url = url;
    }

    #[cfg(any(test, feature = "test"))]
    fn use_timeout(&mut self, timeout: Duration) {
        self.sources.codex.timeout = timeout;
    }

    #[cfg(any(test, feature = "test"))]
    fn use_claude_path(&mut self, path: Option<std::ffi::OsString>) {
        self.sources.claude.search = Search::Path { path, home: None };
    }

    #[cfg(any(test, feature = "test"))]
    fn use_claude_timeout(&mut self, timeout: Duration) {
        self.sources.claude.timeout = timeout;
    }

    #[cfg(any(test, feature = "test"))]
    fn use_agy_path(&mut self, path: Option<std::ffi::OsString>, home: Option<std::path::PathBuf>) {
        self.sources.agy.search = Search::Path { path, home };
    }

    #[cfg(any(test, feature = "test"))]
    fn use_agy_timeout(&mut self, timeout: Duration) {
        self.sources.agy.timeout = timeout;
    }

    #[cfg(any(test, feature = "test"))]
    fn advance(&mut self, by: Duration) {
        self.skew += by;
    }
}

fn read(provider: UsageProvider, sources: &Sources, now: i64) -> Option<Answer> {
    match provider {
        UsageProvider::Claude => claude::read(&sources.claude, now),
        UsageProvider::Codex => codex::read(&sources.codex, now),
        UsageProvider::Agy => agy::read(&sources.agy, now),
    }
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
