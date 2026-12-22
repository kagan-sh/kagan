use crate::{
    design::fixed,
    kagan::chat::{part::MessageMark, view::ChatView},
};
use kg_domain::Role;

// One merged group of the person's messages on the line.
pub(in crate::kagan::chat) struct Plot<'a> {
    pub(super) first: &'a MessageMark,
    pub(super) count: usize,
    pub(super) top: f32,
}

pub(super) fn visible<'a>(chat: &'a ChatView, query: &str) -> Vec<(usize, &'a MessageMark)> {
    chat.transcript
        .messages
        .iter()
        .enumerate()
        .filter(|(_, mark)| query.is_empty() || mark.line.to_lowercase().contains(query))
        .collect()
}

// The person's messages at their row's share of the transcript, merged where the marks would
// touch: the line holds at most one mark per 8 points, however long the thread.
pub(super) fn plot<'a>(marks: &'a [MessageMark], rows: usize, span: f32) -> Vec<Plot<'a>> {
    let mut plots: Vec<Plot<'a>> = Vec::new();
    for mark in marks.iter().filter(|mark| mark.role == Role::User) {
        let top = (span * share(mark.index, rows)).min((span - fixed::MERIDIAN_TICK).max(0.));
        match plots.last_mut() {
            Some(plot) if top - plot.top < fixed::MERIDIAN_GAP => plot.count += 1,
            _ => plots.push(Plot {
                first: mark,
                count: 1,
                top,
            }),
        }
    }
    plots
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a list longer than f32 counts exactly draws fewer marks than the line holds"
)]
pub(in crate::kagan::chat) fn share(index: usize, rows: usize) -> f32 {
    index as f32 / rows.max(1) as f32
}
