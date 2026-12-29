use super::{PromptHistory, Snapshot, entries};
use kg_domain::{Event, EventKind, Role, ThreadId, Timestamp};
use kg_ui_shared::chat::part::Transcript;
use std::ops::Range;

fn snapshot<'a>(text: &'a str, selection: Range<usize>, entries: &'a [String]) -> Snapshot<'a> {
    Snapshot {
        text,
        selection,
        entries,
        modified: false,
        menu_open: false,
    }
}

fn at_end<'a>(text: &'a str, entries: &'a [String]) -> Snapshot<'a> {
    snapshot(text, text.len()..text.len(), entries)
}

fn history(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn said(seq: u64, role: Role, text: &str) -> Event {
    Event {
        thread_id: ThreadId("thr".into()),
        seq,
        at: Timestamp(i64::try_from(seq).unwrap()),
        kind: EventKind::Message {
            role,
            text: text.into(),
            message_id: None,
            origin: None,
            attachments: Vec::new(),
        },
    }
}

#[test]
fn empty_composer_up_recalls_the_newest_sent_prompt() {
    let entries = history(&["newest", "older"]);
    let mut history = PromptHistory::default();
    let recalled = history.up(&at_end("", &entries));
    assert_eq!(recalled.as_deref(), Some("newest"));
    assert_eq!(history.active(), Some(0));
    assert_eq!(history.caption(&entries).as_deref(), Some("History 1 / 2"));
}

#[test]
fn repeated_up_clamps_at_the_oldest_prompt() {
    let entries = history(&["newest", "middle", "oldest"]);
    let mut history = PromptHistory::default();
    assert_eq!(history.up(&at_end("", &entries)).as_deref(), Some("newest"));
    assert_eq!(
        history.up(&at_end("newest", &entries)).as_deref(),
        Some("middle")
    );
    assert_eq!(
        history.up(&at_end("middle", &entries)).as_deref(),
        Some("oldest")
    );
    assert_eq!(
        history.up(&at_end("oldest", &entries)).as_deref(),
        Some("oldest")
    );
    assert_eq!(history.active(), Some(2));
    assert_eq!(history.caption(&entries).as_deref(), Some("History 3 / 3"));
}

#[test]
fn down_steps_newer_and_restores_the_saved_draft() {
    let entries = history(&["newest", "older"]);
    let mut history = PromptHistory::default();
    assert_eq!(history.up(&at_end("", &entries)).as_deref(), Some("newest"));
    history.saved_draft = Some("draft".into());
    assert_eq!(
        history.up(&at_end("newest", &entries)).as_deref(),
        Some("older")
    );
    assert_eq!(
        history.down(&at_end("older", &entries)).as_deref(),
        Some("newest")
    );
    assert_eq!(history.active(), Some(0));
    assert_eq!(
        history.down(&at_end("newest", &entries)).as_deref(),
        Some("draft")
    );
    assert_eq!(history.active(), None);
    assert!(history.down(&at_end("draft", &entries)).is_none());
}

#[test]
fn down_does_nothing_when_not_browsing_history() {
    let entries = history(&["newest"]);
    let mut history = PromptHistory::default();
    assert!(history.down(&at_end("", &entries)).is_none());
    assert!(history.down(&at_end("newest", &entries)).is_none());
    assert_eq!(history.active(), None);
}

#[test]
fn editing_the_recalled_prompt_detaches_history() {
    let entries = history(&["newest", "older"]);
    let mut history = PromptHistory::default();
    assert_eq!(history.up(&at_end("", &entries)).as_deref(), Some("newest"));
    assert!(!history.changed("newest", &entries));
    assert_eq!(history.active(), Some(0));
    assert!(history.changed("newest!", &entries));
    assert_eq!(history.active(), None);
    assert!(history.up(&at_end("newest!", &entries)).is_none());
    assert!(history.down(&at_end("newest!", &entries)).is_none());
}

#[test]
fn cursor_not_at_the_end_passes_through() {
    let entries = history(&["newest", "older"]);
    let mut history = PromptHistory::default();
    assert_eq!(history.up(&at_end("", &entries)).as_deref(), Some("newest"));
    assert!(history.up(&snapshot("newest", 0..0, &entries)).is_none());
    assert!(history.down(&snapshot("newest", 2..2, &entries)).is_none());
    assert!(history.down(&snapshot("newest", 0..3, &entries)).is_none());
    assert_eq!(history.active(), Some(0));
}

#[test]
fn modified_arrows_pass_through() {
    let entries = history(&["newest"]);
    let mut history = PromptHistory::default();
    let mut modified = at_end("", &entries);
    modified.modified = true;
    assert!(history.up(&modified).is_none());
    assert!(history.down(&modified).is_none());
}

#[test]
fn an_open_menu_takes_arrows_when_not_browsing_history() {
    let entries = history(&["newest"]);
    let mut history = PromptHistory::default();
    let mut menu = at_end("", &entries);
    menu.menu_open = true;
    assert!(history.up(&menu).is_none());
    assert!(history.down(&menu).is_none());
    assert_eq!(history.active(), None);
}

#[test]
fn reset_clears_active_entry_and_saved_draft() {
    let entries = history(&["newest"]);
    let mut history = PromptHistory::default();
    assert_eq!(history.up(&at_end("", &entries)).as_deref(), Some("newest"));
    history.saved_draft = Some("draft".into());
    history.reset();
    assert_eq!(history.active(), None);
    assert!(history.up(&at_end("newest", &entries)).is_none());
    assert!(history.down(&at_end("newest", &entries)).is_none());
    assert_eq!(history.up(&at_end("", &entries)).as_deref(), Some("newest"));
    assert_eq!(
        history.down(&at_end("newest", &entries)).as_deref(),
        Some("")
    );
}

#[test]
fn entries_are_newest_first_and_skip_empty_user_messages() {
    let mut transcript = Transcript::default();
    for event in [
        said(1, Role::User, "first"),
        said(2, Role::Agent, "answer"),
        said(3, Role::User, "   "),
        said(4, Role::User, "second"),
        said(5, Role::User, ""),
        said(6, Role::Agent, "last answer"),
    ] {
        transcript.absorb(&event);
    }
    assert_eq!(entries(&transcript.rows), history(&["second", "first"]));
}
