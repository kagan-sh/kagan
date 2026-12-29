use crate::kagan::chat::part::model::{Row, RowKind};
use kg_domain::Role;
use std::{ops::Range, rc::Rc};

#[derive(Default)]
pub(in crate::kagan::chat) struct PromptHistory {
    active: Option<usize>,
    saved_draft: Option<String>,
}

pub(in crate::kagan::chat) struct Snapshot<'a> {
    pub(in crate::kagan::chat) text: &'a str,
    pub(in crate::kagan::chat) selection: Range<usize>,
    pub(in crate::kagan::chat) entries: &'a [String],
    pub(in crate::kagan::chat) modified: bool,
    pub(in crate::kagan::chat) menu_open: bool,
}

pub(in crate::kagan::chat) fn entries(rows: &[Rc<Row>]) -> Vec<String> {
    rows.iter()
        .rev()
        .filter_map(|row| match &row.kind {
            RowKind::Message {
                role: Role::User,
                text,
                ..
            } if !text.trim().is_empty() => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

impl PromptHistory {
    pub(in crate::kagan::chat) fn active(&self) -> Option<usize> {
        self.active
    }

    pub(in crate::kagan::chat) fn position(&self, entries: &[String]) -> Option<(usize, usize)> {
        let index = self.active?;
        (index < entries.len()).then_some((index, entries.len()))
    }

    pub(in crate::kagan::chat) fn caption(&self, entries: &[String]) -> Option<String> {
        let (index, total) = self.position(entries)?;
        Some(format!("History {} / {}", index + 1, total))
    }

    pub(in crate::kagan::chat) fn reset(&mut self) {
        self.active = None;
        self.saved_draft = None;
    }

    pub(in crate::kagan::chat) fn changed(&mut self, text: &str, entries: &[String]) -> bool {
        let Some(index) = self.active else {
            return false;
        };
        if entries.get(index).is_some_and(|entry| entry == text) {
            return false;
        }
        self.reset();
        true
    }

    fn can_navigate(&self, snapshot: &Snapshot<'_>) -> bool {
        if snapshot.modified || (snapshot.menu_open && self.active.is_none()) {
            return false;
        }
        let at_end = snapshot.selection.start == snapshot.selection.end
            && snapshot.selection.end == snapshot.text.len();
        if !at_end {
            return false;
        }
        snapshot.text.is_empty()
            || self
                .active
                .and_then(|index| snapshot.entries.get(index))
                .is_some_and(|entry| entry == snapshot.text)
    }

    pub(in crate::kagan::chat) fn up(&mut self, snapshot: &Snapshot<'_>) -> Option<String> {
        if snapshot.entries.is_empty() || !self.can_navigate(snapshot) {
            return None;
        }
        let next = if let Some(index) = self.active {
            (index + 1).min(snapshot.entries.len() - 1)
        } else {
            self.saved_draft = Some(snapshot.text.to_owned());
            0
        };
        self.active = Some(next);
        Some(snapshot.entries[next].clone())
    }

    pub(in crate::kagan::chat) fn down(&mut self, snapshot: &Snapshot<'_>) -> Option<String> {
        let index = self.active?;
        if !self.can_navigate(snapshot) {
            return None;
        }
        if index == 0 {
            let draft = self.saved_draft.take().unwrap_or_default();
            self.active = None;
            return Some(draft);
        }
        let next = index - 1;
        let entry = snapshot.entries.get(next)?.clone();
        self.active = Some(next);
        Some(entry)
    }
}

#[cfg(test)]
#[path = "history_test.rs"]
mod tests;
