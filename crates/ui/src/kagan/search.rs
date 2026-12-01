//! The one search model behind every searchable list: the query, the items it leaves, and the
//! cursor into them.

/// A list, a query, and the matches the query leaves, with a cursor into the matches.
///
/// The program picker and the chat's option overlay both read this, so a query narrows the same
/// way in each and a change to the same text keeps the selection the person has made.
pub(crate) struct Search<T> {
    pub(crate) all: Vec<T>,
    pub(crate) matches: Vec<T>,
    pub(crate) query: String,
    pub(crate) cursor: usize,
}

impl<T> Default for Search<T> {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            matches: Vec::new(),
            query: String::new(),
            cursor: 0,
        }
    }
}

impl<T: Clone> Search<T> {
    /// Replace the list, keeping the query, and filter again.
    pub(crate) fn set_all(&mut self, all: Vec<T>, keeps: impl Fn(&T, &str) -> bool) {
        self.all = all;
        self.filter(keeps);
    }

    /// Set the query and filter. A change to the same text keeps the cursor where it was.
    pub(crate) fn search(&mut self, query: &str, keeps: impl Fn(&T, &str) -> bool) {
        if query == self.query {
            return;
        }
        query.clone_into(&mut self.query);
        self.filter(keeps);
    }

    pub(crate) fn filter(&mut self, keeps: impl Fn(&T, &str) -> bool) {
        let needle = self.query.to_lowercase();
        self.matches = self
            .all
            .iter()
            .filter(|item| keeps(item, &needle))
            .cloned()
            .collect();
        self.cursor = 0;
    }

    pub(crate) fn selected(&self) -> Option<&T> {
        self.matches.get(self.cursor)
    }

    /// Move the cursor by `step`, held inside the matches.
    pub(crate) fn move_by(&mut self, step: isize) {
        let last = self.matches.len().saturating_sub(1).cast_signed();
        let next = (self.cursor.cast_signed() + step).clamp(0, last);
        self.cursor = next.cast_unsigned();
    }
}
