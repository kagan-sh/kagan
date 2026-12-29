// The theme's selection orders its runs by document order, not by the order a frame painted them,
// so every run of a row takes its place from the row's first event, its block in the row, and its
// part in that block. A command and its output are two blocks, so each keeps its own lines whole.
// A block can hold a heredoc, so its lines get more room than a row's two blocks need.
const PARTS: u32 = 1 << 20;

pub(in crate::kagan) fn order(row: u64, place: u32, part: u32) -> u64 {
    (row.saturating_mul(2).saturating_add(u64::from(place)))
        .saturating_mul(u64::from(PARTS))
        .saturating_add(u64::from(part.min(PARTS - 1)))
}

pub(super) fn named(part: &'static str, id: impl std::fmt::Display) -> gpui::ElementId {
    gpui::ElementId::Name(format!("chat-{part}-{id}").into())
}
