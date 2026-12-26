use std::collections::{HashMap, HashSet};

use kg_domain::{ToolCall, ToolStatus};

#[derive(Default)]
pub(super) struct Unread(HashSet<String>);

impl Unread {
    pub(super) fn once(&mut self, key: &str, line: impl FnOnce() -> String) {
        if self.0.insert(key.to_owned()) {
            crate::log::error(format_args!("{}", line()));
        }
    }
}

#[derive(Default)]
pub(super) struct Repeats(HashMap<String, (u64, usize)>);

fn fingerprint(output: &str) -> (u64, usize) {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    output.hash(&mut hasher);
    (hasher.finish(), output.len())
}

impl Repeats {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.0.remove(id);
    }

    pub(super) fn repeats(&mut self, tool: &ToolCall) -> bool {
        let last = self.0.remove(&tool.id);
        let Some(output) = &tool.output else {
            return false;
        };
        if matches!(
            tool.status,
            Some(ToolStatus::Completed | ToolStatus::Failed)
        ) {
            return false;
        }
        let only_output = tool.name.is_none()
            && tool.kind.is_none()
            && tool.title.is_none()
            && tool.status.is_none()
            && tool.input.is_none()
            && tool.diff.is_empty()
            && tool.locations.is_empty();
        let current = fingerprint(output);
        self.0.insert(tool.id.clone(), current);
        only_output && last.is_some_and(|last| last == current)
    }
}
