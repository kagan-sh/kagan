#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::AtomicU64;
#[cfg(unix)]
use std::thread;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use crate::Terminal;
use crate::screen::Edit;

use super::super::shared::lock;
use super::super::stream::paste_text;
#[cfg(unix)]
use super::frames::row_text;
use super::{Reap, quit_within, shell_launch};
#[cfg(unix)]
use super::{ended_terminal, sh, wait_for};

#[test]
fn a_paste_keeps_its_newlines_as_the_program_reads_them() {
    assert_eq!(paste_text("a\nb\r\nc", false), "a\rb\rc");
    assert_eq!(paste_text("a\nb", true), "\x1b[200~a\nb\x1b[201~");
    assert_eq!(paste_text("a\tb\r", true), "\x1b[200~a\tb\r\x1b[201~");
}

#[test]
fn a_paste_cannot_end_its_own_bracket_early() {
    // Removing a marker would join what is left into a new one. Escape is gone, so none can form.
    let pasted = paste_text("\x1b[201\x1b[201~~cmd\r", true);
    assert_eq!(pasted, "\x1b[200~[201[201~~cmd\r\x1b[201~");
    assert_eq!(pasted.matches("\x1b[201~").count(), 1);
    assert_eq!(paste_text("\x1b[31mred", false), "[31mred");
}

#[test]
fn every_control_byte_is_kept_out_of_a_paste() {
    let unsafe_chars = (0_u8..=0x1f)
        .filter(|byte| !matches!(byte, b'\t' | b'\n' | b'\r'))
        .map(char::from)
        .chain(std::iter::once('\x7f'))
        .chain((0x80_u32..=0x9f).filter_map(char::from_u32));
    for c in unsafe_chars {
        let text = format!("a{c}b");
        assert_eq!(paste_text(&text, false), "ab", "{c:?}");
        assert_eq!(paste_text(&text, true), "\x1b[200~ab\x1b[201~", "{c:?}");
    }
}

#[test]
fn submit_refuses_control_only_text() {
    let terminal = Terminal::spawn(shell_launch(), 80, 24).unwrap();
    let reap = Reap(terminal.process_id());
    for text in ["\r", "\n", "\t", "\r\n\t", "\u{1}"] {
        let error = terminal.submit(text).unwrap_err();
        assert!(
            error.to_string().contains("send needs text"),
            "{text:?}: {error}"
        );
    }
    quit_within(terminal, Duration::from_secs(3));
    drop(reap);
}

#[cfg(unix)]
#[test]
fn submit_refuses_an_exited_program_still_draining() {
    let (release, gate) = std::sync::mpsc::channel();
    let clock = Arc::new(AtomicU64::new(0));
    let terminal = Terminal::spawn(sh("printf done; exit 0"), 80, 24)
        .unwrap()
        .controlled(gate, Arc::clone(&clock));
    let reap = Reap(terminal.process_id());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ended_terminal(&terminal) {
        assert!(Instant::now() < deadline, "the program never ended");
        thread::sleep(Duration::from_millis(20));
    }
    let error = terminal.submit("NOPE").unwrap_err();
    assert!(
        error.to_string().contains("the program has ended"),
        "{error}"
    );
    drop(release);
    quit_within(terminal, Duration::from_secs(3));
    drop(reap);
}

#[test]
fn submit_reports_a_failed_write() {
    let terminal = Terminal::spawn(shell_launch(), 80, 24).unwrap();
    let reap = Reap(terminal.process_id());
    terminal.fail_next_write();
    let (_, written) = terminal.submit("hello").unwrap();
    let error = written.recv().unwrap().unwrap_err();
    assert!(error.to_string().contains("write failed"), "{error}");
    quit_within(terminal, Duration::from_secs(3));
    drop(reap);
}
#[cfg(unix)]
#[test]
fn a_paste_reaches_the_program() {
    let terminal = Terminal::spawn(
        sh("read line; printf 'got=%s\\n' \"$line\"; sleep 5"),
        80,
        24,
    )
    .unwrap();
    let reap = Reap(terminal.process_id());
    terminal.paste("kagan-paste\n").unwrap();
    let frame = wait_for(&terminal, "got=kagan-paste");
    assert!(frame.contains("got=kagan-paste"), "{frame}");
    quit_within(terminal, Duration::from_secs(3));
    drop(reap);
}

#[test]
fn a_report_queues_no_scroll_reset_and_typing_queues_one() {
    let terminal = Terminal::spawn(shell_launch(), 80, 24).unwrap();
    let reap = Reap(terminal.process_id());
    // With the screen held, nothing applies: what is queued is what the calls asked for.
    let shared = terminal.view.shared.clone();
    let held = lock(&shared.screen);
    terminal.view().scroll(10);
    terminal
        .report(vec![0x1b, b'[', b'M', 0x20, 0x21, 0x21])
        .unwrap();
    assert!(matches!(queued(&terminal).as_slice(), [Edit::Scroll(10)]));
    terminal.write(b"x".to_vec()).unwrap();
    assert!(matches!(
        queued(&terminal).as_slice(),
        [Edit::Scroll(10), Edit::Bottom]
    ));
    drop(held);
    drop(reap);
}

fn queued(terminal: &Terminal) -> Vec<Edit> {
    lock(&terminal.view.shared.edits).clone()
}

#[cfg(unix)]
#[test]
fn a_report_reaches_the_program_as_the_bytes_it_is_given() {
    let terminal = Terminal::spawn(
        sh("stty raw -echo; echo ready; head -c 6 | od -An -tx1; sleep 2"),
        40,
        6,
    )
    .unwrap();
    let reap = Reap(terminal.process_id());
    wait_for(&terminal, "ready");
    // Legacy column 96 is the byte 0x80, which must not turn into two bytes.
    terminal
        .report(vec![0x1b, b'[', b'M', 0x20, 0x80, 0x21])
        .unwrap();
    // od pads the bytes with two spaces on macOS and one on Linux.
    let screen = wait_for(&terminal, "21");
    assert!(
        screen
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(6)
            .any(|bytes| bytes == ["1b", "5b", "4d", "20", "80", "21"]),
        "{screen:?}"
    );
    drop(reap);
}

#[cfg(unix)]
#[test]
fn a_report_leaves_a_scrolled_view_where_it_is() {
    let terminal = Terminal::spawn(sh("seq 1 40; sleep 5"), 20, 4).unwrap();
    let reap = Reap(terminal.process_id());
    wait_for(&terminal, "40");
    terminal.view().scroll(10);
    assert!(terminal.view().take_changed());
    assert_eq!(row_text(terminal.view(), 0), "28");
    terminal.report(b"\x1b[<35;1;1M".to_vec()).unwrap();
    wait_for(&terminal, "35;1;1M");
    let _ = terminal.view().take_changed();
    assert_eq!(row_text(terminal.view(), 0), "28");
    drop(reap);
}

#[cfg(unix)]
fn ends_with_cursor_report(bytes: &[u8]) -> bool {
    let Some(start) = bytes.windows(2).rposition(|pair| pair == b"\x1b[") else {
        return false;
    };
    let report = &bytes[start + 2..];
    report.len() > 1
        && report.last() == Some(&b'R')
        && report[..report.len() - 1]
            .iter()
            .all(|byte| byte.is_ascii_digit() || *byte == b';')
}

// The program sits in raw mode and reads nothing until `go` exists, so the queue fills and stays full.
#[cfg(unix)]
#[test]
fn a_full_input_queue_refuses_input_until_the_writer_drains_it() {
    const BUDGET: usize = 4 << 20;
    let dir = tempfile::tempdir().unwrap();
    let go = dir.path().join("go");
    let out = dir.path().join("out");
    let script = format!(
        "stty raw -echo; printf READY; while [ ! -e '{}' ]; do sleep 0.05; done; printf '\\033[6n'; sleep 0.5; cat > '{}'",
        go.display(),
        out.display()
    );
    let terminal = Terminal::spawn(sh(&script), 80, 24).unwrap();
    let reap = Reap(terminal.process_id());
    wait_for(&terminal, "READY");
    let chunk = vec![b'a'; 1 << 20];
    for _ in 0..BUDGET / chunk.len() {
        terminal
            .write(chunk.clone())
            .expect("input inside the budget is queued");
    }
    let refused = terminal
        .write(b"x".to_vec())
        .expect_err("input past the budget is refused");
    assert_eq!(refused.kind(), std::io::ErrorKind::QuotaExceeded);
    let Err(submit_refused) = terminal.submit("x") else {
        panic!("a submit past the budget is refused");
    };
    assert_eq!(submit_refused.kind(), std::io::ErrorKind::QuotaExceeded);
    std::fs::write(&go, b"").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let output = std::fs::read(&out).unwrap_or_default();
        if ends_with_cursor_report(&output) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the program never read its input"
        );
        thread::sleep(Duration::from_millis(20));
    }
    terminal
        .write(chunk)
        .expect("input is accepted again once the program has read the queue");
    quit_within(terminal, Duration::from_secs(3));
    drop(reap);
}
