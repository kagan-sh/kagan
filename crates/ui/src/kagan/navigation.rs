use crate::kagan::archived::state::List;
use crate::kagan::main_window;
use gpui::{App, Context, Focusable as _, Window, actions};
use kg_domain::WindowOp;

use super::Kagan;
use crate::kagan::screen::state::Center;
use crate::kagan::screen::state::Shown;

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
    crate::kagan::main_window::bind::<NextThread>(cx, WindowOp::NextThread);
    crate::kagan::main_window::bind::<PreviousThread>(cx, WindowOp::PreviousThread);
    crate::kagan::main_window::bind::<NextThreadNeedingYou>(cx, WindowOp::NextThreadNeedingYou);
    crate::kagan::main_window::bind::<PreviousThreadNeedingYou>(
        cx,
        WindowOp::PreviousThreadNeedingYou,
    );
    crate::kagan::main_window::bind::<Thread1>(cx, WindowOp::Thread { index: 1 });
    crate::kagan::main_window::bind::<Thread2>(cx, WindowOp::Thread { index: 2 });
    crate::kagan::main_window::bind::<Thread3>(cx, WindowOp::Thread { index: 3 });
    crate::kagan::main_window::bind::<Thread4>(cx, WindowOp::Thread { index: 4 });
    crate::kagan::main_window::bind::<Thread5>(cx, WindowOp::Thread { index: 5 });
    crate::kagan::main_window::bind::<Thread6>(cx, WindowOp::Thread { index: 6 });
    crate::kagan::main_window::bind::<Thread7>(cx, WindowOp::Thread { index: 7 });
    crate::kagan::main_window::bind::<Thread8>(cx, WindowOp::Thread { index: 8 });
    crate::kagan::main_window::bind::<Thread9>(cx, WindowOp::Thread { index: 9 });
}

pub(super) fn perform(op: WindowOp, cx: &mut App) {
    main_window::with_front(cx, |this, window, cx| this.navigate(op, window, cx));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Left,
    Center,
    Right,
}

impl Section {
    fn step(self, next: bool) -> Self {
        match (self, next) {
            (Section::Left, true) | (Section::Right, false) => Section::Center,
            (Section::Center, true) | (Section::Left, false) => Section::Right,
            (Section::Right, true) | (Section::Center, false) => Section::Left,
        }
    }
}

impl Kagan {
    fn section(&self, window: &Window, cx: &App) -> Option<Section> {
        if self.right.panel_focus.contains_focused(window, cx) {
            Some(Section::Right)
        } else if self.sidebar.read(cx).holds_focus(window, cx) {
            Some(Section::Left)
        } else if self.header_group.contains_focused(window, cx)
            || self.center_focus.contains_focused(window, cx)
        {
            Some(Section::Center)
        } else {
            None
        }
    }

    // F6 and Shift+F6 walk the sidebar, the center and the right panels, and nothing else takes the
    // keyboard on the way. A section with no control to land on is passed over, so the walk never
    // ends with nothing focused.
    pub(super) fn focus_section(
        &mut self,
        next: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_settings() {
            let focus = self.settings.list.clone();
            window.focus(&focus, cx);
            return;
        }
        // A terminal owns Tab, so F6 steps it to the page header first; the next F6 leaves the
        // center for the panels as every page does.
        if next
            && let Center::Work(Shown::Thread(view)) = self.screen.current()
            && view.read(cx).focus_handle(cx).is_focused(window)
            && self.focus_header_first(window, cx)
        {
            return;
        }
        let mut section = match (next, self.section(window, cx)) {
            (true, None) => Section::Left,
            (false, None) => Section::Right,
            (_, Some(section)) => section.step(next),
        };
        for _ in 0..3 {
            let landed = match section {
                Section::Left => {
                    self.focus_left(window, cx);
                    true
                }
                Section::Center => self.focus_center(window, cx),
                Section::Right => self.focus_right(window, cx),
            };
            if landed {
                return;
            }
            section = section.step(next);
        }
    }

    pub(super) fn focus_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panes.left {
            self.show_left(window, cx);
            self.focus_row_on_paint = self.sidebar_target(cx);
            return;
        }
        self.focus_shown_row(window, cx);
    }

    fn focus_center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.screen.current() {
            Center::Settings => {
                let focus = self.settings.list.clone();
                window.focus(&focus, cx);
                true
            }
            Center::Review(_) => {
                self.focus_review(window, cx);
                true
            }
            Center::Page(_) => {
                window.focus(&self.surface_close_focus, cx);
                true
            }
            // The empty window has no center control: its two buttons are not Tab stops.
            Center::Work(Shown::Nothing) => false,
            Center::Work(_) => {
                if !self.focus_header_first(window, cx) {
                    self.focus_work(window, cx);
                }
                true
            }
            Center::Archived(List::Listed(threads)) if threads.is_empty() => {
                let focus = self.archived.read(cx).close_focus();
                window.focus(&focus, cx);
                true
            }
            Center::Archived(_) => {
                let focus = self.archived.read(cx).query_focus(cx);
                window.focus(&focus, cx);
                true
            }
            Center::Skills(open) => {
                let focus = open.page.read(cx).search_focus(cx);
                window.focus(&focus, cx);
                true
            }
            Center::Project { page, .. } => {
                let focus = page.read(cx).close_focus();
                window.focus(&focus, cx);
                true
            }
            Center::Automations { page, .. } => {
                let focus = page.read(cx).focus(cx);
                window.focus(&focus, cx);
                true
            }
            Center::Design { page, .. } => {
                let focus = page.read(cx).focus();
                window.focus(&focus, cx);
                true
            }
        }
    }

    // A terminal owns Tab, so F6 is its keyboard door to the page header: the center step lands on
    // the thread menu or Restore. A chat keeps landing on its box, which already reaches the
    // header with Tab.
    fn focus_header_first(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.shown_thread(cx) else {
            return false;
        };
        let Some(thread) = self.record(&id, cx) else {
            return false;
        };
        if thread.link != kg_domain::Link::Terminal {
            return false;
        }
        let Some(focus) = self.header_first.clone() else {
            return false;
        };
        window.focus(&focus, cx);
        true
    }

    pub(super) fn focus_right(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.right_drawn() && !self.has_right_content(cx) {
            return false;
        }
        if !self.right_drawn() {
            self.show_right(window, cx);
            // The tab headers are made while the panel is built, so the keyboard lands on one in
            // the frame that draws it.
            self.focus_panel_on_paint = Some(());
            return true;
        }
        self.focus_right_header(window, cx);
        true
    }

    fn focus_right_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected =
            crate::kagan::right::tab::selected_tab(self, cx).map(|tab| tab.id().into_owned());
        let handle = selected
            .and_then(|id| self.right.headers.get(&id).cloned())
            .unwrap_or_else(|| self.door_focus(cx));
        window.focus(&handle, cx);
    }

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
        } else if op == WindowOp::NextThreadNeedingYou {
            self.say("No thread needs you.", cx);
        } else {
            self.say("There is no thread to open.", cx);
        }
    }

    // A pair that cycles through the threads needing you in attention order, the shown one included,
    // so the key never has nowhere to go on the only thread that needs you.
    pub(super) fn attention_thread(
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
