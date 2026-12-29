use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::super::shared::{Frame, Shared, lock, store_frame};
use super::within;
use crate::screen::{Edit, Screen};
use crate::{SelectMode, View};

fn running_view(cols: u16, rows: u16) -> View {
    let shared = Shared::running(Screen::new(cols, rows));
    let (replies, _held) = mpsc::channel();
    View {
        shared,
        replies: Some(replies),
    }
}

fn numbered_lines(count: u32) -> String {
    use std::fmt::Write as _;

    let mut text = String::new();
    for line in 1..=count {
        writeln!(text, "{line}\r").unwrap();
    }
    text
}

#[test]
fn a_hold_that_is_never_released_does_not_freeze_the_screen_or_its_queries() {
    let shared = Shared::running(Screen::new(80, 24));
    let reply = shared.feed(b"\x1b[?2026hheld\x1b[6n");
    assert!(reply.is_empty(), "the hold kept the query reply: {reply:?}");
    let deadline = Instant::now() + Duration::from_secs(3);
    let reply = loop {
        let expired = {
            let mut screen = lock(&shared.screen);
            screen.expire_hold()
        };
        if let Some(reply) = expired {
            break reply;
        }
        assert!(Instant::now() < deadline, "the hold never expired");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(reply, b"\x1b[1;5R");
    let screen = shared.drained(Screen::draw);
    assert!(screen.contains("held"), "{screen:?}");
}

#[test]
fn a_grid_is_read_while_the_reader_holds_the_screen() {
    let shared = Shared::running(Screen::new(80, 24));
    let probe = shared.clone();
    let held = lock(&shared.screen);
    let observed = within(Duration::from_secs(2), move || {
        probe.grid_arc(false).lines.len()
    });
    drop(held);
    assert_eq!(observed, Some(24), "the grid waited for the screen lock");
}

#[test]
fn a_resize_under_a_busy_reader_returns_at_once_and_lands_later() {
    let view = running_view(80, 24);
    let shared = view.shared.clone();
    let held = lock(&shared.screen);
    let (returned_tx, returned) = mpsc::channel();
    let (landed_tx, landed) = mpsc::channel();
    thread::spawn(move || {
        view.edit(Edit::Resize(100, 30));
        let _ = returned_tx.send(true);
        // A call that finds the reader still holding the screen applies nothing, so keep asking.
        let deadline = Instant::now() + Duration::from_secs(1);
        let size = loop {
            let _ = view.take_changed();
            let grid = view.grid();
            let size = (grid.lines.len(), grid.lines[0].len());
            if size == (30, 100) || Instant::now() > deadline {
                break size;
            }
            thread::sleep(Duration::from_millis(10));
        };
        let _ = landed_tx.send(size);
    });
    assert_eq!(
        returned.recv_timeout(Duration::from_secs(2)),
        Ok(true),
        "resize waited for the reader"
    );
    drop(held);
    assert_eq!(
        landed.recv_timeout(Duration::from_secs(2)),
        Ok((30, 100)),
        "the resize never landed"
    );
}
#[test]
fn a_built_grid_carries_the_screen_version_and_history_metrics() {
    let shared = Shared::running(Screen::new(8, 2));
    let first = shared.grid_arc(false);
    assert_eq!(
        (first.version, first.display_offset, first.history_size),
        (1, 0, 0)
    );
    shared.feed(b"one\r\ntwo\r\nthree");
    let next = shared.grid_arc(false);
    assert_eq!(next.version, 2);
    assert_eq!(next.display_offset, 0);
    assert_eq!(next.history_size, 1);
}

#[test]
fn an_older_frame_never_replaces_a_newer_one() {
    let frame = Mutex::new(Frame {
        version: 0,
        grid: Arc::new(Screen::new(80, 24).grid()),
    });
    store_frame(&frame, 2, Screen::new(100, 24).grid());
    store_frame(&frame, 1, Screen::new(80, 24).grid());
    assert_eq!(lock(&frame).grid.lines[0].len(), 100);
    assert_eq!(lock(&frame).version, 2);
    assert_eq!(lock(&frame).grid.version, 2);
}

#[test]
fn reads_build_no_grid_until_one_is_asked_for_and_then_it_shows_the_latest_screen() {
    let shared = Shared::running(Screen::new(80, 24));
    for index in 0..200 {
        let line = format!("line {index}\r\n");
        shared.feed(line.as_bytes());
    }
    let reads = shared.versions.load(Ordering::Relaxed);
    assert!(reads > 10, "only {reads} reads");
    assert_eq!(shared.builds.load(Ordering::Relaxed), 0);
    let grid = shared.grid_arc(false);
    let text: Vec<String> = grid
        .lines
        .iter()
        .map(|line| line.iter().map(|cell| cell.c).collect())
        .collect();
    assert!(
        text.iter().any(|line| line.starts_with("line 199")),
        "{text:?}"
    );
    assert_eq!(shared.builds.load(Ordering::Relaxed), 1);
    let again = shared.grid_arc(false);
    assert_eq!(again.version, grid.version);
    assert_eq!(shared.builds.load(Ordering::Relaxed), 1);
}

#[test]
fn a_grid_asked_for_while_the_reader_is_busy_is_built_by_the_reader() {
    let shared = Shared::running(Screen::new(80, 24));
    shared.feed(b"ready\r\n");
    let _ = shared.grid_arc(false);
    let held = lock(&shared.screen);
    let stale = shared.grid_arc(false);
    drop(held);
    // A report queues no edit, so only the reader's next chunk can build the grid asked for.
    shared.feed(b"got go\r\n");
    let built = |grid: &kg_domain::Grid| {
        grid.lines.iter().any(|line| {
            line.iter()
                .map(|cell| cell.c)
                .collect::<String>()
                .starts_with("got go")
        })
    };
    assert!(!built(&stale));
    let grid = lock(&shared.frame).grid.clone();
    assert!(built(&grid), "the reader never built the grid");
}

#[test]
fn a_resize_shows_in_the_grid_at_once() {
    let view = running_view(80, 24);
    view.edit(Edit::Resize(100, 30));
    let _ = view.take_changed();
    let grid = view.grid();
    assert_eq!((grid.lines.len(), grid.lines[0].len()), (30, 100));
}

#[test]
fn the_title_the_program_sets_is_kept() {
    let view = running_view(80, 24);
    view.shared.feed(b"\x1b]2;\xe2\xa0\x8b work\x07");
    assert_eq!(lock(&view.shared.title).as_deref(), Some("\u{280b} work"));
}

pub(super) fn row_text(view: &View, row: usize) -> String {
    let grid = view.grid();
    grid.lines[row]
        .iter()
        .map(|cell| cell.c)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn a_scroll_waits_for_a_held_screen_then_shows_and_typing_goes_back_to_the_bottom() {
    let view = running_view(20, 4);
    view.shared.feed(numbered_lines(40).as_bytes());
    assert_eq!(row_text(&view, 0), "38");
    let _ = view.take_changed();
    let held = lock(&view.shared.screen);
    let asked = Instant::now();
    view.scroll(10);
    assert!(
        asked.elapsed() < Duration::from_millis(500),
        "the scroll waited for the reader"
    );
    drop(held);
    assert!(view.take_changed());
    assert_eq!(row_text(&view, 0), "28");
    view.edit(Edit::Bottom);
    assert!(view.take_changed());
    assert_eq!(row_text(&view, 0), "38");
}

#[test]
fn a_selection_and_its_copy_go_through_the_queue_in_order() {
    let view = running_view(40, 6);
    view.shared.feed(b"hello world\r\n");
    view.select(SelectMode::Word, 1, 0, false);
    view.select(SelectMode::Extend, 4, 0, true);
    assert_eq!(view.selection().as_deref(), Some("hello"));
    assert!(view.take_changed());
    assert_eq!(view.grid().selection, [(0, 0..5)]);
}

#[test]
fn reading_the_screen_drains_a_queued_scroll() {
    let view = running_view(20, 4);
    view.shared.feed(numbered_lines(40).as_bytes());
    let held = lock(&view.shared.screen);
    view.scroll(10);
    drop(held);
    let _ = view.screen();
    assert_eq!(
        row_text(&view, 0),
        "28",
        "the queued scroll reached the screen before it was drawn"
    );
}

#[test]
fn a_transcript_keeps_what_scrolled_off_the_screen() {
    let view = running_view(20, 4);
    view.shared.feed(numbered_lines(40).as_bytes());
    let text = view.transcript();
    assert!(text.starts_with("1\n2\n3\n"), "{text:?}");
}

#[test]
fn output_that_changes_nothing_marks_nothing_and_wakes_no_one() {
    let shared = Shared::running(Screen::new(12, 4));
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);
    shared.on_wake(move || {
        counted.fetch_add(1, Ordering::AcqRel);
    });
    assert_eq!(shared.feed(b"\x1b[6n"), b"\x1b[1;1R");
    assert!(!shared.changed.load(Ordering::Acquire));
    assert_eq!(wakes.load(Ordering::Acquire), 0);
    shared.feed(b"hi");
    assert!(shared.changed.swap(false, Ordering::AcqRel));
    assert_eq!(wakes.load(Ordering::Acquire), 1);
    shared.feed(b"\x1b]2;plain\x07");
    assert!(shared.changed.swap(false, Ordering::AcqRel));
    let wakes_after_title = wakes.load(Ordering::Acquire);
    shared.feed(b"\x1b]2;plain\x07");
    assert!(!shared.changed.load(Ordering::Acquire));
    assert_eq!(wakes.load(Ordering::Acquire), wakes_after_title);
    shared.feed(b"\x1b[?25l");
    assert!(shared.changed.swap(false, Ordering::AcqRel));
}

#[test]
fn a_change_sends_one_wake_until_it_is_taken() {
    let shared = Shared::running(Screen::new(12, 4));
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);
    shared.on_wake(move || {
        counted.fetch_add(1, Ordering::AcqRel);
    });
    shared.feed(b"a");
    shared.feed(b"b");
    assert_eq!(wakes.load(Ordering::Acquire), 1);
    assert!(shared.changed.swap(false, Ordering::AcqRel));
    shared.feed(b"c");
    assert_eq!(wakes.load(Ordering::Acquire), 2);
}

#[test]
fn reading_the_title_does_not_wait_for_the_screen() {
    let view = running_view(80, 24);
    let shared = view.shared.clone();
    let probe = shared.clone();
    let held = lock(&shared.screen);
    let title = within(Duration::from_secs(2), move || lock(&probe.title).clone());
    drop(held);
    assert_eq!(title, Some(None));
}
