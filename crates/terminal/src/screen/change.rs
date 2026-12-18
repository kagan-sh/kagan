use alacritty_terminal::index::Point;
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::TermMode;

use super::Screen;

#[derive(PartialEq, Eq)]
struct Visible {
    title: Option<String>,
    grid: crate::Grid,
    cursor: Point,
    modes: TermMode,
    offset: usize,
    selection: Option<SelectionRange>,
}

impl Screen {
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.feed_changed(bytes).0
    }

    pub(crate) fn feed_changed(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        let before = self.visible();
        self.processor.advance(&mut self.term, bytes);
        let reply = self.replies();
        let changed = before != self.visible();
        (reply, changed)
    }

    fn visible(&self) -> Visible {
        let content = self.term.renderable_content();
        Visible {
            title: self.title.clone(),
            grid: self.grid(),
            cursor: self.term.grid().cursor.point,
            modes: content.mode,
            offset: content.display_offset,
            selection: content.selection,
        }
    }
}
