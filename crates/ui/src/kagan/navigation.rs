use gpui_kit::{App, Context, Focusable as _, Window, actions};
use kg_domain::WindowOp;

use super::screen::{Activation, Center, Side};
use super::{Kagan, Shown, right, window};

actions!(
    kagan,
    [
        NextThread,
        PreviousThread,
        NextThreadNeedingYou,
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
        } else if self.center_focus.contains_focused(window, cx) {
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

    fn focus_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panes.left && !self.screen.drawn(Side::Left) {
            self.open_overlay(Side::Left, Activation::SidebarRow, window, cx);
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
                self.focus_work(window, cx);
                true
            }
            Center::Archived(_) => {
                window.focus(&self.archive_query.focus_handle(cx), cx);
                true
            }
            Center::Skills(open) => {
                let focus = open.page.read(cx).search_focus(cx);
                window.focus(&focus, cx);
                true
            }
            Center::Project(page) => {
                let focus = page.read(cx).close_focus();
                window.focus(&focus, cx);
                true
            }
            Center::Automations(page) => {
                let focus = page.read(cx).focus();
                window.focus(&focus, cx);
                true
            }
        }
    }

    fn focus_right(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.right_drawn() && !self.has_right_content(cx) {
            return false;
        }
        if !self.right_drawn() {
            self.show_right(window, cx);
            let kagan = cx.entity();
            window.defer(cx, move |window, cx| {
                kagan.update(cx, |this, cx| this.focus_right_header(window, cx));
            });
            return true;
        }
        self.focus_right_header(window, cx);
        true
    }

    fn focus_right_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = right::selected_tab(self, cx).map(|tab| tab.id().into_owned());
        let handle = selected
            .and_then(|id| self.right.headers.get(&id).cloned())
            .unwrap_or_else(|| self.right.add_focus.clone());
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
            WindowOp::NextThreadNeedingYou => self
                .listed(cx)
                .filter(|thread| Some(&thread.id) != shown.as_ref())
                .filter(|thread| self.questions.read(cx).needs_you(thread))
                .min_by_key(|thread| (thread.latest_attention_at, &thread.id))
                .map(|thread| thread.id.clone()),
            _ => return,
        };
        if let Some(id) = id {
            self.select(id, window, cx);
            cx.notify();
        } else if op == WindowOp::NextThreadNeedingYou {
            if self
                .listed(cx)
                .any(|thread| self.questions.read(cx).needs_you(thread))
            {
                self.say("This thread is the one that needs you.", cx);
            } else {
                self.say("No thread needs you.", cx);
            }
        } else {
            self.say("There is no thread to open.", cx);
        }
    }
}
