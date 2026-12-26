use alacritty_terminal::index::Point;
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::{TermDamage, TermMode};

use super::Screen;

const SMALL_INPUT: usize = 64;

#[derive(PartialEq, Eq)]
struct Fields {
    title_rev: u64,
    cursor: Point,
    shown_cursor: Point,
    modes: TermMode,
    offset: usize,
    selection: Option<SelectionRange>,
}

impl Fields {
    fn now(screen: &Screen) -> Self {
        let content = screen.term.renderable_content();
        Self {
            title_rev: screen.change.title_rev,
            cursor: screen.term.grid().cursor.point,
            shown_cursor: content.cursor.point,
            modes: content.mode,
            offset: content.display_offset,
            selection: content.selection,
        }
    }
}

impl Screen {
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.feed_changed(bytes).0
    }

    pub(crate) fn feed_changed(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        if !self.change.valid && bytes.len() <= SMALL_INPUT {
            self.sync_shadow();
        }
        let before = Fields::now(self);
        self.term.reset_damage();
        self.processor.advance(&mut self.term, bytes);
        let reply = self.replies();
        let after = Fields::now(self);
        if before != after {
            self.refresh_cheap(before.offset, &after);
            return (reply, true);
        }
        if !self.change.valid || self.change.shadow.offset != after.offset {
            self.sync_shadow();
            return (reply, true);
        }
        let full = self.take_damage();
        let all = full || after.offset != 0;
        let change = &mut self.change;
        let shadow = &mut change.shadow;
        let colors = shadow.same_colors(&self.term);
        let changed = if all {
            shadow.changed_all(&self.term, colors)
        } else {
            shadow.changed_bounds(&self.term, &change.damage, colors)
        };
        if changed {
            shadow.refresh(&self.term, all, &change.damage);
            return (reply, true);
        }
        if all {
            shadow.adopt_colors(&self.term);
            return (reply, false);
        }
        if colors {
            return (reply, shadow.reconcile_cursor(&self.term));
        }
        let changed = shadow.reconcile(&self.term);
        (reply, changed)
    }

    fn refresh_cheap(&mut self, offset: usize, after: &Fields) {
        if !self.change.valid || offset != after.offset || after.offset != 0 {
            self.change.valid = false;
            return;
        }
        if self.change.shadow.offset != after.offset {
            self.change.valid = false;
            return;
        }
        if self.take_damage() {
            self.change.valid = false;
            return;
        }
        let change = &mut self.change;
        change.shadow.refresh(&self.term, false, &change.damage);
    }

    fn sync_shadow(&mut self) {
        self.change.shadow.capture_into(&self.term);
        self.change.valid = true;
    }

    fn take_damage(&mut self) -> bool {
        match self.term.damage() {
            TermDamage::Full => true,
            TermDamage::Partial(lines) => {
                self.change.damage.clear();
                self.change.damage.extend(lines);
                false
            }
        }
    }
}
