use super::*;
use kg_domain::{Event, EventKind, ThreadId, Timestamp, TurnOutcome};

fn strip(cx: &mut gpui_kit::TestAppContext) -> Strip {
    cx.update(Strip::new)
}

fn event(seq: u64, at: i64, kind: EventKind) -> Event {
    Event {
        thread_id: ThreadId("thr_one".into()),
        seq,
        at: Timestamp(at),
        kind,
    }
}

fn titles(strip: &Strip) -> Vec<String> {
    strip
        .entries()
        .into_iter()
        .map(|entry| log::event_text(&entry.what))
        .collect()
}

#[gpui_kit::test]
fn the_log_keeps_the_last_hundred_entries(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    for seq in 0..120 {
        let at = i64::try_from(seq).unwrap_or(i64::MAX);
        strip.thread(
            &event(
                seq,
                at,
                EventKind::TurnEnded {
                    outcome: TurnOutcome::Completed,
                    error: None,
                },
            ),
            "One",
        );
    }
    assert_eq!(strip.kept(), KEEP);
    assert_eq!(strip.entries.back().map(|entry| entry.seq), Some(119));
}

#[gpui_kit::test]
fn the_log_reads_newest_first(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    strip.thread(
        &event(
            1,
            1,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                error: None,
            },
        ),
        "One",
    );
    strip.thread(
        &event(
            2,
            2,
            EventKind::Exited {
                code: Some(1),
                signal: None,
            },
        ),
        "One",
    );
    assert_eq!(titles(&strip), ["Failed: exit 1", "Finished"]);
}

// A turn starting is not something the person did or needs; the typed log cannot say it happened.
#[gpui_kit::test]
fn a_turn_started_never_writes_a_row(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    strip.thread(&event(1, 1, EventKind::TurnStarted), "One");
    assert_eq!(strip.kept(), 0);
}

#[gpui_kit::test]
fn a_stopped_turn_says_stopped_and_a_failed_one_keeps_its_reason(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut strip = strip(cx);
    strip.thread(
        &event(
            1,
            1,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Interrupted,
                error: None,
            },
        ),
        "One",
    );
    strip.thread(
        &event(
            2,
            2,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Failed,
                error: Some("the model refused the call".into()),
            },
        ),
        "One",
    );
    assert_eq!(
        titles(&strip),
        ["Failed: the model refused the call", "Stopped"]
    );
}

#[gpui_kit::test]
fn a_repeated_install_line_is_written_once_and_its_end_names_the_plugin(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut strip = strip(cx);
    strip.installing(Some("/tmp/work/demo"), Timestamp(1));
    strip.installing(Some("/tmp/work/demo"), Timestamp(2));
    assert_eq!(
        strip.install.as_deref(),
        Some("Waiting to install demo"),
        "the strip names the plugin, never the raw path"
    );
    strip.installing(None, Timestamp(3));
    assert_eq!(titles(&strip), ["Installed"]);
    assert_eq!(strip.entries[0].title(), "demo");
}

#[gpui_kit::test]
fn an_automation_pause_is_written_to_the_log(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    strip.automation_paused("Morning", "3 runs failed in a row", Timestamp(1));
    assert_eq!(titles(&strip), ["Paused: 3 runs failed in a row"]);
    assert_eq!(strip.entries[0].title(), "Morning");
}

#[gpui_kit::test]
fn the_time_reads_as_it_ages() {
    let at = Timestamp(1_000_000);
    let later = |seconds: i64| Timestamp(at.0 + seconds * 1000);
    assert_eq!(log::when(at, later(0)), "now");
    assert_eq!(log::when(at, later(4)), "now");
    assert_eq!(log::when(at, later(5)), "5s");
    assert_eq!(log::when(at, later(59)), "59s");
    assert_eq!(log::when(at, later(60)), "1m");
    assert_eq!(log::when(at, later(3599)), "59m");
    assert_eq!(log::when(at, later(3600)), "1h");
    assert_eq!(log::when(at, later(86_400)), "1d");
    assert_eq!(
        log::when(later(30), at),
        "now",
        "a clock that moved back is not a negative age"
    );
}

#[test]
fn a_folder_source_names_its_own_folder() {
    assert_eq!(install_name("/tmp/work/demo"), "demo");
    assert_eq!(install_name("demo"), "demo");
    assert_eq!(
        install_name("git:https://example.com/acme/demo@main"),
        "git:https://example.com/acme/demo@main"
    );
}
