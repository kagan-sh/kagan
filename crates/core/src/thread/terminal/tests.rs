use super::busy;

// Claude 2.1.308 shows U+25D0 and U+25D1. U+25D2 and U+25D3 are in the same half-circle range and are absent from that capture.
#[test]
fn claude_titles_with_a_half_circle_first_are_busy() {
    assert!(busy("\u{25d0} Claude Code"));
    assert!(busy("\u{25d1} Counting from 1 to 25"));
    assert!(busy("\u{25d2} Counting from 1 to 25"));
    assert!(busy("\u{25d3} Counting from 1 to 25"));
}

// Claude 2.1.308 writes U+2733 when idle.
#[test]
fn claude_idle_title_is_not_busy() {
    assert!(!busy("\u{2733} Claude Code"));
    assert!(!busy("\u{2733} Counting from 1 to 25"));
}

// These titles are from a codex 0.163.0 capture.
#[test]
fn codex_titles_with_a_braille_frame_first_are_busy() {
    assert!(busy("\u{2819} codex-dir"));
    assert!(busy("\u{280f} codex-dir"));
}

// These titles are from a codex 0.163.0 capture.
#[test]
fn codex_idle_titles_are_not_busy() {
    assert!(!busy("codex-dir"));
    assert!(!busy("Count to 40 | codex-dir"));
}

#[test]
fn a_spinner_that_is_not_first_is_not_busy() {
    assert!(!busy("project \u{2819}"));
    assert!(!busy(""));
    assert!(!busy("project \u{23f3} Working"));
}

#[test]
fn a_plain_title_waits_only_after_one_second() {
    let mut thread = crate::Thread::new(running());
    let now = std::time::Instant::now();
    assert!(matches!(
        super::follow(&mut thread, Some("\u{2819} work"), false, || 0, now),
        Some(super::Spin::Opened)
    ));
    assert!(thread.turn.open());
    assert_eq!(
        super::follow(&mut thread, Some("work"), false, || 0, now),
        None
    );
    assert!(thread.busy(), "the title just went plain");
    assert!(thread.turn.open());
    assert_eq!(
        super::follow(
            &mut thread,
            Some("work"),
            false,
            || 0,
            now + std::time::Duration::from_millis(999),
        ),
        None
    );
    assert!(thread.busy(), "one second has not passed");
    assert_eq!(
        super::follow(
            &mut thread,
            Some("work"),
            false,
            || 0,
            now + std::time::Duration::from_secs(1),
        ),
        Some(super::Spin::Closed)
    );
    assert!(!thread.busy());
    assert!(!thread.turn.open());
}

#[test]
fn a_spinner_after_stop_clears_busy_does_not_open_another_turn() {
    let mut thread = crate::Thread::new(running());
    let now = std::time::Instant::now();
    assert!(matches!(
        super::follow(&mut thread, Some("\u{2819} work"), false, || 0, now),
        Some(super::Spin::Opened)
    ));
    thread.busy = false;
    assert!(matches!(
        super::follow(&mut thread, Some("\u{2819} work"), false, || 0, now),
        Some(super::Spin::Resumed)
    ));
    assert!(thread.busy());
    assert!(thread.turn.open());
}

#[test]
fn a_start_failure_names_the_program_and_folder() {
    let message = super::start_failure(
        std::path::Path::new("tools/claude"),
        std::path::Path::new("work/folder"),
        &std::io::Error::from(std::io::ErrorKind::NotFound),
    );
    assert!(message.contains("tools/claude"), "{message}");
    assert!(message.contains("work/folder"), "{message}");
}

fn running() -> kg_domain::Thread {
    use kg_domain::{ProjectId, Thread, ThreadId, ThreadStatus, Timestamp, Visibility};
    let at = Timestamp(0);
    Thread {
        link: kg_domain::Link::Terminal,
        id: ThreadId("thr_quiet".into()),
        project_id: ProjectId("prj".into()),
        environment_id: None,
        title: "claude".into(),
        title_locked: false,
        provider: "claude".into(),
        status: ThreadStatus::Active,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: kg_domain::ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: Some(at),
        latest_attention_at: at,
        mark: kg_domain::ThreadMark::None,
        archived_at: None,
        created_at: at,
        updated_at: at,
    }
}

#[test]
fn a_hook_turn_is_not_closed_by_a_plain_title_from_an_earlier_turn() {
    use crate::thread::turn_state::{Signal, Source, TurnState};
    let mut thread = crate::Thread::new(running());
    let first = std::time::Instant::now();
    let later = first + std::time::Duration::from_secs(60);
    thread.turn = TurnState::new(Source::Hook);
    thread.turn.apply(Signal::HookStart, first);
    assert_ne!(
        super::follow(&mut thread, Some("work"), false, || 0, first),
        Some(super::Spin::Closed)
    );
    thread.turn.apply(Signal::HookEnd, first);
    thread.turn.apply(Signal::HookStart, later);
    assert_ne!(
        super::follow(&mut thread, Some("work"), false, || 0, later),
        Some(super::Spin::Closed),
        "a second hook turn closed on its first tick"
    );
    assert!(thread.turn.open());
}

#[test]
fn releasing_a_run_with_no_extra_terminal_ends_none() {
    let mut run = super::Run::default();
    assert!(!run.release());
}

#[test]
fn the_screen_hash_ignores_trailing_whitespace_and_styles() {
    use kg_domain::{Ansi, Cell, Grid, GridColor, Weight, ZeroWidth};
    let cell = |c: char| Cell {
        c,
        zerowidth: ZeroWidth::default(),
        fg: GridColor::Foreground,
        bg: GridColor::Background,
        weight: Weight::Normal,
        italic: false,
        underline: false,
        strikeout: false,
    };
    let grid = |lines: &[&str]| Grid {
        lines: lines
            .iter()
            .map(|line| line.chars().map(cell).collect())
            .collect(),
        ..Grid::default()
    };
    let plain = grid(&["hello", "world"]);
    let spaced = grid(&["hello   ", "world  "]);
    assert_eq!(
        super::turn::screen_hash(&plain),
        super::turn::screen_hash(&spaced)
    );

    let mut styled = plain.clone();
    styled.lines[0][0].weight = Weight::Bold;
    styled.lines[0][0].fg = GridColor::Ansi(Ansi::Red);
    assert_eq!(
        super::turn::screen_hash(&plain),
        super::turn::screen_hash(&styled)
    );

    assert_ne!(
        super::turn::screen_hash(&grid(&["ab", "c"])),
        super::turn::screen_hash(&grid(&["a", "bc"]))
    );
}
