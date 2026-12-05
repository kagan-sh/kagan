use gpui_kit::{App, Context, Window, actions};
use kg_domain::WindowOp;

use super::{Kagan, window};

actions!(
    kagan,
    [
        NextThread,
        PreviousThread,
        NextThreadNeedingYou,
        PreviousThreadNeedingYou,
        Thread1,
        Thread2,
        Thread3,
        Thread4,
        Thread5,
        Thread6,
        Thread7,
        Thread8,
        Thread9,
    ]
);

pub(super) fn bind(cx: &mut App) {
    window::bind::<NextThread>(cx, WindowOp::NextThread);
    window::bind::<PreviousThread>(cx, WindowOp::PreviousThread);
    window::bind::<NextThreadNeedingYou>(cx, WindowOp::NextThreadNeedingYou);
    window::bind::<PreviousThreadNeedingYou>(cx, WindowOp::PreviousThreadNeedingYou);
    window::bind::<Thread1>(cx, WindowOp::Thread { index: 1 });
    window::bind::<Thread2>(cx, WindowOp::Thread { index: 2 });
    window::bind::<Thread3>(cx, WindowOp::Thread { index: 3 });
    window::bind::<Thread4>(cx, WindowOp::Thread { index: 4 });
    window::bind::<Thread5>(cx, WindowOp::Thread { index: 5 });
    window::bind::<Thread6>(cx, WindowOp::Thread { index: 6 });
    window::bind::<Thread7>(cx, WindowOp::Thread { index: 7 });
    window::bind::<Thread8>(cx, WindowOp::Thread { index: 8 });
    window::bind::<Thread9>(cx, WindowOp::Thread { index: 9 });
}

pub(super) fn perform(op: WindowOp, cx: &mut App) {
    window::with_front(cx, |this, window, cx| this.navigate(op, window, cx));
}

impl Kagan {
    fn navigate(&mut self, op: WindowOp, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.sidebar.read(cx).thread_ids(&self.shows(cx), cx);
        let covered = self.screen.covered_thread(cx);
        let shown = self.shown_thread(cx);
        let position = rows.iter().position(|id| Some(id) == covered.as_ref());
        let id = match op {
            WindowOp::NextThread => rows
                .get(position.map_or(0, |index| (index + 1) % rows.len()))
                .cloned(),
            WindowOp::PreviousThread => rows
                .get(position.map_or(rows.len().saturating_sub(1), |index| {
                    if index == 0 {
                        rows.len() - 1
                    } else {
                        index - 1
                    }
                }))
                .cloned(),
            WindowOp::Thread { index } => rows.get(usize::from(index).saturating_sub(1)).cloned(),
            WindowOp::NextThreadNeedingYou => self.attention_thread(true, shown.as_ref(), cx),
            WindowOp::PreviousThreadNeedingYou => self.attention_thread(false, shown.as_ref(), cx),
            _ => return,
        };
        if let Some(id) = id {
            self.select(id, window, cx);
            cx.notify();
        } else {
            window.play_system_bell();
        }
    }

    // A pair that cycles through the threads needing you in attention order, the shown one included,
    // so the key never has nowhere to go on the only thread that needs you.
    fn attention_thread(
        &self,
        forward: bool,
        shown: Option<&kg_domain::ThreadId>,
        cx: &App,
    ) -> Option<kg_domain::ThreadId> {
        let questions = self.questions.read(cx);
        let mut threads: Vec<_> = self
            .listed(cx)
            .filter(|thread| questions.needs_you(thread))
            .collect();
        threads.sort_by(|left, right| {
            (left.latest_attention_at, &left.id).cmp(&(right.latest_attention_at, &right.id))
        });
        let at = shown.and_then(|id| threads.iter().position(|thread| &thread.id == id));
        let len = threads.len();
        let index = match (forward, at) {
            (true, Some(index)) => (index + 1) % len,
            (true, None) => 0,
            (false, Some(index)) => (index + len - 1) % len,
            (false, None) => len.saturating_sub(1),
        };
        threads.get(index).map(|thread| thread.id.clone())
    }
}
