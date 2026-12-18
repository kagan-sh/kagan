use alacritty_terminal::index::{Line, Point};
use alacritty_terminal::term::{TermDamage, TermMode};

use super::Screen;

impl Screen {
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.feed_changed(bytes).0
    }

    pub(crate) fn feed_changed(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        let title = self.title.clone();
        let cursor = self.term.grid().cursor.point;
        let cell = self.term.grid()[Line(cursor.line.0)][cursor.column].clone();
        let modes = self.visible_modes();
        let offset = self.term.grid().display_offset();
        self.term.reset_damage();
        self.processor.advance(&mut self.term, bytes);
        let reply = self.replies();
        let cursor_after = self.term.grid().cursor.point;
        let damage = self.damaged_beyond_cursor(cursor_after);
        let changed = self.title != title
            || modes != self.visible_modes()
            || offset != self.term.grid().display_offset()
            || cursor != cursor_after
            || cell != self.term.grid()[Line(cursor_after.line.0)][cursor_after.column]
            || damage;
        (reply, changed)
    }

    fn visible_modes(&self) -> TermMode {
        let mode = self.term.mode();
        *mode
            & (TermMode::SHOW_CURSOR
                | TermMode::APP_CURSOR
                | TermMode::BRACKETED_PASTE
                | TermMode::SGR_MOUSE
                | TermMode::MOUSE_MODE)
    }

    fn damaged_beyond_cursor(&mut self, cursor: Point) -> bool {
        let line = usize::try_from(cursor.line.0).unwrap_or(usize::MAX);
        let column = cursor.column.0;
        match self.term.damage() {
            TermDamage::Full => true,
            TermDamage::Partial(lines) => lines.into_iter().any(|damage| {
                damage.line != line || damage.left != column || damage.right != column
            }),
        }
    }
}
