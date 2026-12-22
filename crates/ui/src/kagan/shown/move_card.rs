use gpui::{
    AnyElement, App, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{EnvironmentProvider, ProjectKind, Thread, ThreadId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::InputEvent;
use kg_kit::component::{Icon, IconName, Sizable as _, h_flex};

use super::super::Kagan;
use super::super::controls::{action_row, anchored_card, control};
use super::super::sidebar::{project_name, thread_row};
use super::{MOVE_CARD, MoveCardNext, MoveCardPrevious, empty_projects, heading_title};
use crate::kagan::actions::AddProject;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The one Move to project card: a search over every project, then each as a row. It opens
// from the thread menu, a sidebar row's menu and the MoveThread shortcut alike.
pub(in crate::kagan) struct MoveCard {
    thread: ThreadId,
    title: String,
    picker: crate::kagan::project_picker::ProjectPicker,
    from_personal: bool,
    // The control the keyboard goes back to on close; `None` hands it to the terminal.
    back: Option<FocusHandle>,
}

impl Kagan {
    pub(in crate::kagan) fn open_move_menu_for(
        &mut self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = self.open_card(thread, window, cx);
        self.title.parent_card = None;
        let projects = self.sidebar.read(cx).listing.projects.clone();
        let current = thread.project_id.clone();
        let thread_id = thread.id.clone();
        let thread_title = thread.title.clone();
        let from_personal = projects
            .iter()
            .find(|project| project.id == current)
            .is_some_and(|project| project.kind == ProjectKind::Personal)
            && thread.environment_id.as_ref().is_some_and(|id| {
                let workspace = Workspace::global(cx).read(cx);
                match workspace.environment(id) {
                    Some(environment) => {
                        environment.read(cx).record().provider == EnvironmentProvider::Personal
                    }
                    None => true,
                }
            });
        let picker = crate::kagan::project_picker::ProjectPicker::new(
            projects,
            current,
            window,
            cx,
            |this, event, window, cx| match event {
                InputEvent::Change => this.move_card_search(cx),
                InputEvent::PressEnter { .. } => this.move_card_pick(window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        picker.card.focus(window, cx);
        self.title.move_card = Some(MoveCard {
            thread: thread_id,
            title: thread_title,
            picker,
            from_personal,
            back,
        });
        cx.notify();
    }

    // The control that had the keyboard when the card opened, read before any menu that opened it
    // is dismissed: the row whose menu or shortcut opened it, else the focus as it stood. A menu
    // from the title bar gives no control back, so Escape hands the keyboard to the terminal.
    pub(in crate::kagan) fn card_return(
        &self,
        thread: &Thread,
        window: &Window,
        cx: &App,
    ) -> Option<FocusHandle> {
        if self.title.menu.is_some() {
            return None;
        }
        let sidebar = self.sidebar.read(cx);
        if sidebar.holds_row(&thread.id, window, cx) {
            return sidebar.row_focus(&thread_row(&thread.id)).cloned();
        }
        window.focused(cx)
    }

    pub(in crate::kagan) fn open_card(
        &mut self,
        thread: &Thread,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<FocusHandle> {
        let back = self.card_return(thread, window, cx);
        self.dismiss_thread_menus(cx);
        back
    }

    pub(in crate::kagan) fn restore_card(
        &mut self,
        back: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match back {
            Some(back) => window.focus(&back, cx),
            None => self.focus_work(window, cx),
        }
        cx.notify();
    }

    // The card's field changed: a query narrows the destinations, and the cursor starts at the
    // first row it leaves.
    fn move_card_search(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.as_mut() else {
            return;
        };
        card.picker.apply_query(cx);
        cx.notify();
    }

    pub(in crate::kagan) fn move_card_cursor(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.as_mut() else {
            return;
        };
        card.picker.step_wrap(step);
        cx.notify();
    }

    // Enter and a click both take the row under the cursor, or the row the person clicked.
    // Picking the project the thread is already in closes the card as a no-op.
    fn move_card_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.title.move_card.as_ref() else {
            return;
        };
        if card.picker.card.search.cursor == card.picker.card.search.matches.len() {
            self.close_move_card(window, cx);
            cx.dispatch_action(&AddProject);
            return;
        }
        let Some(project) = card.picker.selected() else {
            return;
        };
        if project == card.picker.current {
            self.close_move_card(window, cx);
            return;
        }
        let id = card.thread.clone();
        self.close_move_card(window, cx);
        self.move_thread(&id, project, cx);
    }

    fn move_card_click(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.title.move_card.as_mut() {
            // The footer row sits after the project rows; a click on it adds a project.
            if index == card.picker.card.search.matches.len() {
                self.close_move_card(window, cx);
                cx.dispatch_action(&AddProject);
                return;
            }
            card.picker.card.search.cursor = index;
        }
        self.move_card_pick(window, cx);
    }

    // Escape and a press outside the card close it and hand the keyboard back to the control the
    // person opened it from; with none to return to, the keyboard goes to the terminal.
    pub(in crate::kagan) fn close_move_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.title.move_card.take() else {
            return;
        };
        self.restore_card(card.back, window, cx);
    }

    // The project rows of the card: the matches the query leaves, the cursor's row marked, and
    // the `+ Add project` footer that closes the card on a new project. The current project keeps
    // a check; picking it is a no-op.
    fn move_card_rows(card: &MoveCard, cx: &mut Context<Self>) -> AnyElement {
        let cursor = card.picker.card.search.cursor;
        let mut list: Vec<AnyElement> = card
            .picker
            .card
            .search
            .matches
            .iter()
            .enumerate()
            .map(|(index, _)| {
                crate::kagan::project_picker::project_row(
                    "thread-move",
                    index,
                    &card.picker,
                    index == cursor,
                    cx,
                    cx.listener(move |this, _, window, cx| {
                        this.move_card_click(index, window, cx);
                    }),
                )
            })
            .collect();
        if list.is_empty() {
            list = vec![crate::design::popover::empty_row(
                "thread-move-empty",
                "Projects",
                empty_projects(&card.picker.card.search.query),
                cx,
            )];
        }
        let footer = card.picker.footer_index();
        let selected = card.picker.is_footer();
        list.push(crate::kagan::project_picker::add_footer(
            "thread-move",
            selected,
            cx,
            cx.listener(move |this, _, window, cx| {
                this.move_card_click(footer, window, cx);
            }),
        ));
        crate::kagan::project_picker::scrolled_list("thread-move-rows", &card.picker, list, cx)
    }

    fn move_card_current(here: &str, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let pad = px(crate::theme::space(crate::theme::SpaceStep::Sm, cx));
        control(
            ElementId::Name("thread-move-current".into()),
            Facts::label("This thread is here", here.to_owned()),
            h_flex()
                .w_full()
                .h(px(crate::design::ROW_ONE_LINE))
                .flex_shrink_0()
                .items_center()
                .gap(pad)
                .px(pad)
                .ui_container()
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .text_color(muted)
                        .child(here.to_owned()),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(muted)
                        .child("This thread is here"),
                )
                .child(
                    Icon::new(IconName::Check)
                        .with_size(px(crate::theme::type_body(cx)))
                        .text_color(muted),
                ),
        )
        .into_any_element()
    }

    // The card, drawn where the thread menu is drawn: its right edge on the trigger's, under it.
    pub(super) fn move_card_element(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(card) = self.title.move_card.as_ref() else {
            return div().into_any_element();
        };
        let rows = Self::move_card_rows(card, cx);
        let body = Self::move_card_body(card, rows, window, cx);
        anchored_card(body, cx)
    }

    fn move_card_body(
        card: &MoveCard,
        rows: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let here = project_name(
            &card.picker.projects,
            &card.picker.suffixes,
            &card.picker.current,
        );
        let foot = if card.from_personal {
            "The thread takes the project's folder.".to_owned()
        } else {
            format!("Folder and branch stay in {here}.")
        };
        let current = Self::move_card_current(&here, cx);
        let heading = format!("Move “{}” to…", card.title);
        let tip = card.title.clone();
        crate::design::popover::card(
            "thread-move-card",
            crate::design::popover::Width::At(crate::design::popover::NARROW),
            cx,
        )
        .ui_container()
        .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .key_context(MOVE_CARD)
        .on_action(cx.listener(|this, _: &MoveCardNext, _, cx| {
            this.move_card_cursor(1, cx);
            cx.stop_propagation();
        }))
        .on_action(cx.listener(|this, _: &MoveCardPrevious, _, cx| {
            this.move_card_cursor(-1, cx);
            cx.stop_propagation();
        }))
        .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
            use crate::kagan::search::CardAction;
            match CardAction::from_key(event.keystroke.key.as_str()) {
                Some(CardAction::Step(delta)) => this.move_card_cursor(delta, cx),
                Some(CardAction::Close) => this.close_move_card(window, cx),
                _ => return,
            }
            cx.stop_propagation();
        }))
        .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, window, cx| {
            this.close_move_card(window, cx);
        }))
        .child(control(
            ElementId::Name("thread-move-heading".into()),
            Facts::label(heading.clone(), heading),
            h_flex()
                .w_full()
                .min_w_0()
                .ui_container()
                .type_title(cx)
                .child(div().flex_shrink_0().child("Move “"))
                .child(
                    div()
                        .id("thread-move-title")
                        .min_w_0()
                        .text_ellipsis()
                        .tooltip(move |window, cx| {
                            kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                        })
                        .child(heading_title(&card.title)),
                )
                .child(div().flex_shrink_0().child("” to…")),
        ))
        .child(crate::design::search_field(
            "thread-move-search",
            "Search projects",
            &card.picker.card.input,
            window,
            cx,
        ))
        .child(current)
        .child(rows)
        .child(action_row(
            div().type_caption(cx).text_color(muted).child(foot),
            [crate::design::Keycap::new("thread-move-esc", "esc").into_any_element()],
            cx,
        ))
        .into_any_element()
    }
}

#[cfg(test)]
impl Kagan {
    pub(crate) fn move_card_selected(&self) -> Option<kg_domain::ProjectId> {
        self.title
            .move_card
            .as_ref()
            .and_then(|card| card.picker.selected())
    }
}
