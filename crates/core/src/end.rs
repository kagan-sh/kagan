use kg_domain::EventKind;

pub(crate) const QUIT: &str = "kagan quit while the program was running";
pub(crate) const STARTING: &str = "kagan stopped while the thread was starting";

pub(crate) enum End {
    Stopped,
    Exited(u32),
    Signal(i32),
    Quit,
    Starting,
    Failed(String),
}

impl End {
    // `kinds` is newest first.
    pub(crate) fn from_newest(kinds: &[EventKind]) -> Option<Self> {
        Self::from_pair(kinds.first()?, kinds.get(1))
    }

    pub(crate) fn from_newest_events(events: &[kg_domain::Event]) -> Option<Self> {
        let mut end_kinds = events.iter().rev().map(|event| &event.kind).filter(|kind| {
            matches!(
                kind,
                EventKind::Stopped | EventKind::Exited { .. } | EventKind::Failed { .. }
            )
        });
        Self::from_pair(end_kinds.next()?, end_kinds.next())
    }

    fn from_pair(kind: &EventKind, earlier: Option<&EventKind>) -> Option<Self> {
        Some(match kind {
            EventKind::Stopped => Self::Stopped,
            EventKind::Exited {
                signal: Some(signal),
                ..
            } => Self::Signal(*signal),
            EventKind::Exited {
                code: Some(code),
                signal: None,
            } => Self::Exited(*code),
            EventKind::Failed { error } => {
                if let Some(earlier) = earlier
                    && let Some(end) = Self::from_pair(earlier, None)
                    && matches!(end, Self::Exited(_) | Self::Signal(_))
                {
                    return Some(end);
                }
                Self::from_failed(error.as_deref())
            }
            _ => return None,
        })
    }

    fn from_failed(error: Option<&str>) -> Self {
        match error {
            Some(QUIT) => Self::Quit,
            Some(STARTING) => Self::Starting,
            Some(text) => Self::Failed(text.to_owned()),
            None => Self::Failed("The program failed.".into()),
        }
    }

    pub(crate) fn line(&self) -> String {
        match self {
            Self::Stopped => "Stopped.".into(),
            Self::Exited(code) => format!("Exited with code {code}."),
            Self::Signal(signal) => format!("Ended by signal {signal}."),
            Self::Quit => "Ended when kagan quit. No output was saved for that run.".into(),
            Self::Starting => "Stopped while starting.".into(),
            Self::Failed(text) => text.clone(),
        }
    }

    // A chat names the agent that stopped, so its line says only what happened.
    pub(crate) fn stopped_line(&self) -> Option<String> {
        match self {
            Self::Stopped => Some("stopped.".into()),
            Self::Exited(code) => Some(format!("stopped (exit {code}).")),
            Self::Signal(signal) => Some(format!("stopped (signal {signal}).")),
            Self::Quit => Some("ended when kagan quit.".into()),
            Self::Starting | Self::Failed(_) => None,
        }
    }

    pub(crate) fn shows_mark(&self) -> bool {
        matches!(self, Self::Stopped | Self::Exited(_))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Loss {
    History,
    Screen,
}

impl Loss {
    pub(crate) fn note(self) -> &'static str {
        match self {
            Self::History => "Older scrollback was not kept.",
            Self::Screen => "The screen was outside the geometry or the 4 MiB bound.",
        }
    }

    pub(crate) fn from_kept(screen_kept: bool, history_dropped: u32) -> Option<Self> {
        if !screen_kept {
            Some(Self::Screen)
        } else if history_dropped > 0 {
            Some(Self::History)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use kg_domain::{Event, EventKind, ThreadId, Timestamp};

    use super::End;

    fn events(kinds: Vec<EventKind>) -> Vec<Event> {
        kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| Event {
                thread_id: ThreadId("thr_test".into()),
                seq: u64::try_from(index).unwrap_or(u64::MAX).saturating_add(1),
                at: Timestamp(i64::try_from(index).unwrap_or(i64::MAX)),
                kind,
            })
            .collect()
    }

    #[test]
    fn newest_failure_keeps_an_earlier_exit() {
        let events = events(vec![
            EventKind::Exited {
                code: Some(7),
                signal: None,
            },
            EventKind::Failed {
                error: Some("err".into()),
            },
        ]);
        assert!(matches!(
            End::from_newest_events(&events),
            Some(End::Exited(7))
        ));
    }

    #[test]
    fn a_newer_stopped_wins_over_an_earlier_failure() {
        let events = events(vec![
            EventKind::Failed {
                error: Some("err".into()),
            },
            EventKind::Stopped,
        ]);
        assert!(matches!(
            End::from_newest_events(&events),
            Some(End::Stopped)
        ));
    }
}
