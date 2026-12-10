//! The ledger's card: one box, for its own paint and for the pointer's hit test.

use gpui_kit::{App, Bounds, Pixels, Point, px};

use super::{ChatView, visible};
use crate::design::{self, SpaceStep, fixed, space};

// The ledger's card once: its right edge is a gap left of the aim band, its height is the room it
// opened with, and its top centres it on the point the person hovered or pressed, inside the
// transcript.
#[derive(Clone, Copy)]
pub(super) struct Card {
    pub(super) width: f32,
    pub(super) right: f32,
    pub(super) top: f32,
    pub(super) height: f32,
    pub(super) list: f32,
}

impl Card {
    // Whether the pointer is on the card, as that card was drawn in `bounds`.
    pub(super) fn holds(&self, position: Point<Pixels>, bounds: Bounds<Pixels>) -> bool {
        let right = bounds.right();
        let left = right - px(self.right + self.width);
        let top = bounds.origin.y + px(self.top);
        position.x >= left
            && position.x <= right - px(self.right)
            && position.y >= top
            && position.y <= top + px(self.height)
    }
}

// The card's own chrome: its two insets, the filter field, and the gap under it.
fn chrome(cx: &App) -> f32 {
    let inset = space(SpaceStep::Sm, cx);
    2. * inset + fixed::FORM_CONTROL_HEIGHT + inset
}

// The list's room when the ledger opens: the rows it holds, inside the room the transcript has.
pub(super) fn opened_list(chat: &ChatView, height: f32, cx: &App) -> f32 {
    let pad = space(SpaceStep::Sm, cx);
    let room = (height - 2. * pad).clamp(0., fixed::LEDGER_MAX);
    let query = chat.meridian.search.read(cx).value().to_lowercase();
    let rows = u16::try_from(visible(chat, &query).len().max(1)).map_or(f32::INFINITY, f32::from);
    (room - chrome(cx))
        .max(design::ROW_ONE_LINE)
        .min(rows * design::ROW_ONE_LINE)
}

pub(super) fn card_box(chat: &ChatView, height: f32, cx: &App) -> Card {
    let pad = space(SpaceStep::Sm, cx);
    let room = (height - 2. * pad).clamp(0., fixed::LEDGER_MAX);
    let card = (chrome(cx) + chat.meridian.list).min(room);
    let lowest = (height - pad - card).max(pad);
    Card {
        width: fixed::LEDGER_WIDTH,
        right: fixed::MERIDIAN_AIM + fixed::MERIDIAN_BAND + space(SpaceStep::Sm, cx),
        top: (chat.meridian.anchor - card / 2.).clamp(pad, lowest),
        height: card,
        list: (card - chrome(cx)).max(0.),
    }
}
