use crate::terminal::mouse::{Button, Spot};
use gpui::{Pixels, Point};
use kg_ui_shared::terminal::touch::ScrollSteps;

#[derive(Clone, Copy)]
pub(in crate::terminal) struct Geometry {
    pub(in crate::terminal) origin: Point<Pixels>,
    pub(in crate::terminal) cell: gpui::Size<Pixels>,
}

pub(in crate::terminal) struct Pointer {
    pub(in crate::terminal) geometry: Option<Geometry>,
    pub(in crate::terminal) held: Option<Button>,
    pub(in crate::terminal) selecting: bool,
    pub(in crate::terminal) dragged: bool,
    pub(in crate::terminal) last: Option<(Spot, bool)>,
    pub(in crate::terminal) wheel: ScrollSteps,
}
