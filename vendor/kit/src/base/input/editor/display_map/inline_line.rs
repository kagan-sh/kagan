use gpui::{App, Pixels, Point, ShapedLine, SharedString, TextAlign, Window, px};
use std::ops::Range;

pub(crate) struct InputLine {
    pub(crate) len: usize,
    pub(crate) width: Pixels,
    pub(crate) text: SharedString,
    shaped: Option<Box<ShapedLine>>,
}

impl From<ShapedLine> for InputLine {
    fn from(line: ShapedLine) -> Self {
        Self {
            len: line.len,
            width: line.width,
            text: line.text.clone(),
            shaped: Some(Box::new(line)),
        }
    }
}

impl InputLine {
    pub(crate) fn unshaped(len: usize) -> Self {
        Self {
            len,
            width: px(0.),
            text: SharedString::default(),
            shaped: None,
        }
    }

    pub(crate) fn x_for_index(&self, ix: usize) -> Pixels {
        self.shaped
            .as_ref()
            .map_or(self.width, |line| line.x_for_index(ix))
    }

    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        self.shaped
            .as_ref()
            .map_or(self.len, |line| line.closest_index_for_x(x))
    }

    pub(crate) fn x_range_for_chars(&self, range: Range<usize>) -> (Pixels, Pixels) {
        self.shaped
            .as_ref()
            .map_or((self.width, self.width), |line| {
                (line.x_for_index(range.start), line.x_for_index(range.end))
            })
    }

    pub(crate) fn index_for_x(&self, x: Pixels) -> Option<usize> {
        self.shaped.as_ref().and_then(|line| line.index_for_x(x))
    }

    pub(crate) fn paint(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = &self.shaped {
            let _ = line.paint(pos, height, align, width, window, cx);
        }
    }

    pub(crate) fn paint_background(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = &self.shaped {
            let _ = line.paint_background(pos, height, align, width, window, cx);
        }
    }
}
