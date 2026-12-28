//! What the connection keeps behind its events: the output a tool call repeats and the commands it announces.

use super::super::super::seen::Repeats;
use super::emit_commands;

fn command(name: &str) -> kg_domain::ThreadCommand {
    kg_domain::ThreadCommand {
        name: name.into(),
        description: "does a thing".into(),
        hint: None,
    }
}

#[test]
fn unchanged_commands_emit_nothing() {
    let first = vec![command("review"), command("ship")];
    assert!(emit_commands(None, &first), "the first list is written");
    assert!(!emit_commands(Some(&first), &first), "a repeat is skipped");
    assert!(
        emit_commands(Some(&first), &[command("review")]),
        "a changed list is written"
    );
}

fn update(output: Option<&str>, status: Option<kg_domain::ToolStatus>) -> kg_domain::ToolCall {
    kg_domain::ToolCall {
        id: "t1".into(),
        name: None,
        kind: None,
        title: None,
        status,
        input: None,
        output: output.map(str::to_owned),
        diff: Vec::new(),
        locations: Vec::new(),
        approval: None,
    }
}

#[test]
fn an_output_the_last_update_already_said_is_not_written_again() {
    let mut repeats = Repeats::default();
    assert!(!repeats.repeats(&update(Some("one"), None)));
    assert!(repeats.repeats(&update(Some("one"), None)));
    assert!(!repeats.repeats(&update(Some("two"), None)));
    assert!(
        !repeats.repeats(&update(Some("two"), Some(kg_domain::ToolStatus::Completed))),
        "an update that names a status is kept, whatever its output"
    );
}

#[test]
fn a_call_that_ended_keeps_no_output_in_the_connection() {
    let mut repeats = Repeats::default();
    assert!(!repeats.repeats(&update(Some("one"), None)));
    assert!(!repeats.repeats(&update(Some("one"), Some(kg_domain::ToolStatus::Completed))));
    assert!(repeats.is_empty(), "a finished call holds nothing");
    assert!(
        !repeats.repeats(&update(Some("one"), None)),
        "the output of a finished call is written again, not read as a repeat"
    );
}

#[test]
fn a_new_turn_clears_the_outputs_the_connection_kept() {
    let mut repeats = Repeats::default();
    assert!(!repeats.repeats(&update(Some("one"), None)));
    assert!(!repeats.is_empty());
    repeats.clear();
    assert!(repeats.is_empty());
    assert!(
        !repeats.repeats(&update(Some("one"), None)),
        "an output after the turn is written again"
    );
}
