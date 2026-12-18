//! The transcript a burst of the agent's chunks makes, without a process behind it.

use std::time::{Duration, Instant};

use kg_domain::{ThreadOption, ThreadOptionValue, ToolCall, ToolKind, ToolLocation};

use super::client::AcpEvent;
use super::consume::{THOUGHT_FLUSH_AFTER, ThoughtBatcher, joined, unattended_read_allowed};
use super::option::kept;

fn option(id: &str, value: &str, values: &[&str]) -> ThreadOption {
    ThreadOption {
        id: id.into(),
        name: id.into(),
        category: None,
        description: None,
        value: value.into(),
        values: values
            .iter()
            .map(|value| ThreadOptionValue {
                value: (*value).into(),
                name: (*value).into(),
                description: None,
            })
            .collect(),
    }
}

#[test]
fn a_start_again_asks_only_for_a_value_that_differs_and_is_still_offered() {
    let remembered = [option("mode", "plan", &["default", "plan"])];
    let differs = [option("mode", "default", &["default", "plan"])];
    assert_eq!(
        kept(&remembered, &differs),
        vec![("mode".to_owned(), "plan".to_owned())]
    );

    let same = [option("mode", "plan", &["default", "plan"])];
    assert!(kept(&remembered, &same).is_empty(), "the value stands");

    let gone = [option("mode", "default", &["default"])];
    assert!(
        kept(&remembered, &gone).is_empty(),
        "an agent that dropped the value is not asked for it"
    );

    let no_mode = [option("model", "opus", &["opus"])];
    assert!(
        kept(&remembered, &no_mode).is_empty(),
        "an option the agent no longer offers is left alone"
    );
}

#[test]
fn a_burst_of_one_message_becomes_one_write() {
    let (events, received) = async_channel::unbounded();
    for text in ["two ", "three"] {
        events
            .try_send(AcpEvent::Chunk {
                thought: false,
                text: text.into(),
                message_id: Some("msg_1".into()),
            })
            .unwrap();
    }
    events
        .try_send(AcpEvent::Chunk {
            thought: false,
            text: "later".into(),
            message_id: Some("msg_2".into()),
        })
        .unwrap();
    let mut pending = None;
    let text = joined("one ".into(), Some("msg_1"), &received, &mut pending);
    assert_eq!(text, "one two three", "the burst is one row, in order");
    assert!(
        matches!(&pending, Some(AcpEvent::Chunk { text, .. }) if text == "later"),
        "another message waits for the next step"
    );
    assert!(received.try_recv().is_err(), "nothing is left behind");
}

#[test]
fn a_thought_streams_its_first_chunk_then_batches_until_a_boundary() {
    let id = |name: &str| Some(name.to_owned());
    let start = Instant::now();
    let mut thoughts = ThoughtBatcher::new();
    // The first chunk writes at once, so the transcript shows it while it streams.
    assert_eq!(
        thoughts.push(id("th_1"), "one ".into(), start),
        vec![(id("th_1"), "one ".into())]
    );
    assert!(thoughts.waits(start).is_none(), "nothing is held back");
    // The chunks behind it wait in memory.
    assert!(thoughts.push(id("th_1"), "two ".into(), start).is_empty());
    assert!(thoughts.push(id("th_1"), "three ".into(), start).is_empty());
    assert!(
        thoughts
            .waits(start)
            .is_some_and(|wait| wait <= THOUGHT_FLUSH_AFTER)
    );
    // Past 1.5 s the held-back chunks write as one row, and the stream stays open.
    assert_eq!(
        thoughts.push(id("th_1"), "!".into(), start + Duration::from_millis(1600)),
        vec![(id("th_1"), "two three !".into())]
    );
    assert!(
        thoughts.waits(start).is_none(),
        "the flush emptied the hold"
    );
    // Past 4 KB the held-back chunks write as one row too.
    assert!(thoughts.push(id("th_1"), "more ".into(), start).is_empty());
    let writes = thoughts.push(id("th_1"), "x".repeat(4096), start);
    assert_eq!(
        writes,
        vec![(id("th_1"), format!("more {}", "x".repeat(4096)))]
    );
    // A new id flushes what the old one held back, then writes at once as the new first chunk.
    assert!(thoughts.push(id("th_1"), "held ".into(), start).is_empty());
    assert_eq!(
        thoughts.push(id("th_2"), "new".into(), start),
        vec![(id("th_1"), "held ".into()), (id("th_2"), "new".into())]
    );
    // Another kind of event ends the stream: the held-back chunks write before it.
    assert!(thoughts.push(id("th_2"), "last ".into(), start).is_empty());
    assert_eq!(
        thoughts.waits(start + Duration::from_millis(1600)),
        Some(Duration::ZERO),
        "the timer already ran out"
    );
    assert_eq!(thoughts.take_buffered(), vec![(id("th_2"), "last ".into())]);
    assert!(thoughts.waits(start).is_none(), "the hold stays open");
    assert_eq!(thoughts.end(), Vec::new(), "take_buffered kept it open");
    assert!(thoughts.waits(start).is_none(), "no stream is open");
}

fn tool_call(kind: Option<ToolKind>, paths: &[&str]) -> ToolCall {
    ToolCall {
        id: "call_1".into(),
        name: Some("read".into()),
        kind,
        title: Some("read".into()),
        status: None,
        input: None,
        output: None,
        diff: Vec::new(),
        locations: paths
            .iter()
            .map(|path| ToolLocation {
                path: (*path).to_owned(),
                line: None,
            })
            .collect(),
        approval: None,
    }
}

#[test]
fn unattended_read_allows_existing_file_inside_folder() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("workspace");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("lib.rs"), "fn main() {}").unwrap();

    assert!(unattended_read_allowed(
        &tool_call(Some(ToolKind::Read), &["lib.rs"]),
        &folder
    ));
    assert!(unattended_read_allowed(
        &tool_call(
            Some(ToolKind::Search),
            &[folder.join("lib.rs").to_str().unwrap()],
        ),
        &folder
    ));
}

#[test]
fn unattended_read_rejects_traversal_empty_locations_missing_and_non_read() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("workspace");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(temp.path().join("secret.txt"), "secret").unwrap();
    std::fs::write(folder.join("lib.rs"), "fn main() {}").unwrap();

    assert!(!unattended_read_allowed(
        &tool_call(Some(ToolKind::Read), &["../secret.txt"]),
        &folder
    ));
    assert!(!unattended_read_allowed(
        &tool_call(Some(ToolKind::Read), &["../missing.txt"]),
        &folder
    ));
    assert!(!unattended_read_allowed(
        &tool_call(Some(ToolKind::Read), &["missing.rs"]),
        &folder
    ));
    assert!(!unattended_read_allowed(
        &tool_call(Some(ToolKind::Read), &[]),
        &folder
    ));
    assert!(!unattended_read_allowed(
        &tool_call(Some(ToolKind::Edit), &["lib.rs"]),
        &folder
    ));
    assert!(!unattended_read_allowed(
        &tool_call(None, &["lib.rs"]),
        &folder
    ));
}
