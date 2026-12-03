// The tick column's marks: one per message the person sent, built with the rows they name.

use std::rc::Rc;

use gpui_kit::{ElementId, SharedString};
use kg_domain::Role;

use super::{Row, RowKind};

// The words a tick's label carries, so one tick never holds a paragraph.
const WORDS: usize = 8;

// A message the person sent, as the tick column draws it. It is keyed by the row's event seq,
// because a finished turn folds work rows and moves later indices.
#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct Tick {
    pub(in crate::kagan::chat) index: usize,
    // The row's event seq: the tick and its hit band are both keyed by it, so a fold that moves
    // later indices renames neither.
    pub(in crate::kagan::chat) key: u64,
    pub(in crate::kagan::chat) element: ElementId,
    pub(in crate::kagan::chat) label: SharedString,
}

// The ticks at or after `from`: a row change reaches no earlier row, so the caller keeps the rest.
pub(super) fn after(rows: &[Rc<Row>], from: usize) -> impl Iterator<Item = Tick> + '_ {
    rows.iter()
        .enumerate()
        .skip(from)
        .filter_map(|(index, row)| match &row.kind {
            RowKind::Message {
                role: Role::User,
                text,
                ..
            } => Some(Tick {
                index,
                key: row.id,
                element: ElementId::Name(format!("chat-tick-{}", row.id).into()),
                label: first_words(text),
            }),
            _ => None,
        })
}

// The tick's label: the first eight words of the message, or the placeholder an empty one takes.
pub(super) fn first_words(text: &str) -> SharedString {
    let mut words = text.split_whitespace();
    let line = words.by_ref().take(WORDS).collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        "Your message".into()
    } else if words.next().is_some() {
        format!("Your message: {line}…").into()
    } else {
        format!("Your message: {line}").into()
    }
}
