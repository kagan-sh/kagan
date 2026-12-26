use std::rc::Rc;

use gpui::SharedString;
use kg_domain::{Role, ThreadId};

use crate::kagan::chat::part::model::{Row, RowKind, Staged};

// A message as the meridian's ledger reads it: the row it sits at, who spoke, when, and the line
// its row carries.
#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct MessageMark {
    pub(in crate::kagan::chat) index: usize,
    // The row's event seq, so a fold that moves later indices leaves the mark alone.
    pub(in crate::kagan::chat) key: u64,
    pub(in crate::kagan::chat) role: Role,
    pub(in crate::kagan::chat) line: SharedString,
    pub(in crate::kagan::chat) clock: SharedString,
}

pub(in crate::kagan::chat) fn refs_of(text: &str) -> Vec<ThreadId> {
    kg_domain::bare_ids(text)
        .into_iter()
        .map(ThreadId)
        .filter(|tid| tid.0.len() > 4 && tid.plain())
        .collect()
}

// The messages at or after `from`: a row change reaches no earlier row, so the caller keeps the
// rest.
pub(super) fn after(rows: &[Rc<Row>], from: usize) -> impl Iterator<Item = MessageMark> + '_ {
    rows.iter()
        .enumerate()
        .skip(from)
        .filter_map(|(index, row)| match &row.kind {
            RowKind::Message {
                role,
                text,
                staged,
                clock,
                ..
            } => Some(MessageMark {
                index,
                key: row.id,
                role: *role,
                line: first_line(text, staged),
                clock: clock.clone(),
            }),
            _ => None,
        })
}

// The first line a message opens with, or what it carries when it has no words: a message of a
// file alone is named by that file, so the meridian never calls it empty.
pub(super) fn first_line(text: &str, staged: &[Staged]) -> SharedString {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .map_or_else(
            || match staged {
                [] => "Empty message".into(),
                [one] => one.attachment.name().into(),
                many => format!("{} files", many.len()).into(),
            },
            |line| line.trim().into(),
        )
}
