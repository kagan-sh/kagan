use super::{ChatView, Kagan, commands, controls, settings, web_panel};
use super::{archived, browser, layout, right, surface};
use crate::kagan::actions::{
    AddProject, CONTEXT, CloseActivityLog, DismissLeftOverlay, DismissRightOverlay, NewTheme,
    OpenThemes,
};
use crate::kagan::screen::state::Shown;
use crate::kagan::screen::state::Side;
use crate::kagan::settings::state::{NextItem, PreviousItem};
use crate::kagan::usage::state::Usage;
use crate::theme::{SpaceStep, TypeScale as _, space};

use crate::design::IconButton;
use crate::design::fixed::PAGE_INSET;
use crate::kagan::toast::Anchor;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseUpEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, px,
};
use kg_domain::{AutomationOp, Op, ThemeOp};
use kg_kit::base::{ResizeHandleContext, ResizeHandleState};
use kg_kit::base::{TextSelection, TextSelectionLayer};
use kg_kit::component::h_flex;
use kg_kit::component::resizable::{
    ResizablePanel, h_resizable, resizable_panel, resize_handle_appearance,
};
use kg_kit::component::v_flex;
use kg_kit::component::{ActiveTheme as _, WindowExt as _};
use kg_kit::icons::IconName;

impl Kagan {
    // The sidebar lists its rows while building the columns, so the row's handle is there now.
    // A frame that runs before the sidebar has listed them leaves the work for the next one.
    fn focus_first_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.focus_row_on_paint.as_ref() else {
            return;
        };
        let focus = self.sidebar.read(cx).row_focus(row).cloned();
        let Some(focus) = focus else {
            // A hidden sidebar never draws the row, so the keyboard falls back to the rail's
            // Threads icon, the named control that is always drawn.
            if self.panes.left || self.screen.drawn(Side::Left) {
                return;
            }
            self.focus_threads_icon(window, cx);
            return;
        };
        self.focus_row_on_paint = None;
        window.focus(&focus, cx);
    }

    // A new approval's card is drawn by the frame that set the key; the next frame focuses it.
    fn focus_card_on_paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.focus_card_on_paint.take() else {
            return;
        };
        let focus = crate::design::tab_stop(window, cx, gpui::ElementId::Name(key.into()));
        window.focus(&focus, cx);
    }

    fn sync_views(&mut self, cx: &mut Context<Self>) {
        super::chat::prototype::sync(cx);
        web_panel::sync(self, cx);
    }

    // A copy ends at the window's release, not at the edge of the panel that owns the words: a
    // drag that runs past the transcript or the box still copies, and a page's own words do too.
    fn copy_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A chat's transcript and box end their own selection, on either side of their edges;
        // the window's release is what copies a page that has no box of its own.
        if matches!(
            self.screen.current(),
            crate::kagan::screen::state::Center::Work(Shown::Chat(_))
        ) {
            return;
        }
        if TextSelection::has_selection(window, cx) {
            let text = TextSelection::selected_text(window, cx);
            Self::copied(text, None, cx);
        }
    }

    // A keyboard copy of the window's words says the same word a release does.
    fn copy_window_selection(
        &mut self,
        _: &kg_kit::component::input::Copy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !TextSelection::has_selection(window, cx) {
            return;
        }
        let text = TextSelection::selected_text(window, cx);
        let note = match self.screen.current() {
            crate::kagan::screen::state::Center::Work(Shown::Chat(view)) => Some(view.downgrade()),
            _ => None,
        };
        self.copy(text, note, cx);
        cx.stop_propagation();
    }

    // Copy on select writes the clipboard once, under the terminal's switch.
    pub(super) fn copied(text: String, note: Option<WeakEntity<ChatView>>, cx: &mut Context<Self>) {
        let setting = layout::read::<bool>(kg_domain::prefs::TERMINAL_COPY_ON_SELECT, cx);
        let kagan = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            if !setting.await.ok().flatten().unwrap_or(true) {
                return;
            }
            cx.update(|cx| {
                _ = kagan.update(cx, |kagan, cx| kagan.copy(text, note, cx));
            });
        })
        .detach();
    }

    // An explicit Copy needs no permission and says so in the window's toast, unless an Undo is
    // waiting; a chat's box lets its own highlight go where the copy ended.
    pub(crate) fn copy(
        &mut self,
        text: String,
        note: Option<WeakEntity<ChatView>>,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = copied_words(text) else {
            return;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        // The copy takes the highlight with the words. The gated path has no window, only its id.
        TextSelection::clear_for_window(self.window.window_id(), cx);
        // A chat's box lets its own highlight go where the copy ended; the word is the window's.
        if let Some(note) = note {
            _ = note.update(cx, ChatView::say_copied);
        }
        self.said_copied(cx);
    }
}

// A selection that reaches the last word's line end carries its newline; copied text is words.
pub(super) fn copied_words(text: String) -> Option<String> {
    let mut text = text;
    text.truncate(text.trim_end_matches('\n').len());
    (!text.trim().is_empty()).then_some(text)
}

impl Render for Kagan {
    #[expect(
        clippy::too_many_lines,
        reason = "the window's one element tree with its whole key list"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        super::update::offer_whats_new(window, cx);
        let covered = self.commands.is_some() || window.has_active_dialog(cx);
        crate::web_page::set_covered(window.window_handle().window_id(), covered, cx);
        self.sync_ask_drafts(window, cx);
        self.sync_window_title(window, cx);
        let main = self.center_body(window, cx);
        self.focus_card_on_paint(window, cx);
        self.fit_to_window(window, cx);
        // The grid must know a resize before its cards lay out; the setter notifies only on a change.
        self.fit_picker_columns(cx);
        self.sync_browser(cx);
        self.sync_views(cx);
        let columns = if self.full_screen() {
            div()
                .id("right-full-column")
                .size_full()
                .child(right::render(self, window, cx))
                .into_any_element()
        } else {
            self.columns(main, window, cx)
        };
        web_panel::make_room(window.window_handle().window_id(), cx);
        // The list built its rows above, so its row handles are this frame's.
        self.focus_first_row(window, cx);
        v_flex()
            .id("kagan")
            .type_body(cx)
            .key_context(window_context(self, cx).as_str())
            .track_focus(&self.focus)
            .size_full()
            .bg(crate::design::sky(cx))
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::toggle_details_action))
            .on_action(cx.listener(Self::toggle_form_action))
            .on_action(cx.listener(Self::check_updates_action))
            .on_action(cx.listener(Self::update_all_action))
            .on_action(cx.listener(Self::new_thread))
            .on_action(cx.listener(Self::stop))
            .on_action(cx.listener(Self::new_terminal))
            .on_action(cx.listener(Self::preview_file))
            .on_action(cx.listener(Self::focus_latest_toast))
            .on_action(cx.listener(Self::close_terminal))
            .on_action(cx.listener(Self::start_again))
            .on_action(cx.listener(Self::save_diagnostics))
            .on_action(cx.listener(Self::run_command))
            .on_action(cx.listener(Self::toggle_pinned))
            .on_action(cx.listener(Self::archive))
            .on_action(cx.listener(|_, _: &AddProject, window, cx| Self::pick_project(window, cx)))
            .on_action(cx.listener(Self::focus_sidebar))
            .on_action(cx.listener(Self::restore_thread))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_right))
            .on_action(
                cx.listener(|this, _: &CloseActivityLog, window, cx| this.close_log(window, cx)),
            )
            .on_action(|_: &super::WhatsNew, window, cx| {
                super::update::whats_new_action(window, cx);
            })
            .on_action(cx.listener(Self::bigger))
            .on_action(cx.listener(Self::smaller))
            .on_action(cx.listener(Self::actual_size))
            .on_action(cx.listener(Self::use_built_in_sidebar))
            .on_action(cx.listener(Self::use_built_in_review))
            .on_action(cx.listener(Self::use_built_in_chat))
            .on_action(cx.listener(|_, _: &NewTheme, window, cx| {
                let id = crate::theme::copy_id(cx);
                Self::open_answer(Op::Theme(ThemeOp::New { id, from: None }), window, cx);
            }))
            .on_action(cx.listener(|_, _: &OpenThemes, window, cx| {
                Self::open_answer(Op::Theme(ThemeOp::Folder), window, cx);
            }))
            .on_action(cx.listener(|this, _: &DismissRightOverlay, window, cx| {
                this.dismiss_overlay(Side::Right, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DismissLeftOverlay, window, cx| {
                this.dismiss_overlay(Side::Left, window, cx);
            }))
            .on_action(cx.listener(Self::toggle_settings))
            .on_action(
                cx.listener(|_, _: &crate::kagan::actions::OpenSkills, _, cx| {
                    super::dispatch::logged(kg_domain::Op::Skill(kg_domain::SkillOp::Open), cx);
                }),
            )
            .on_action(
                cx.listener(|_, _: &crate::kagan::actions::OpenAutomations, _, cx| {
                    super::dispatch::logged(
                        Op::Automation(AutomationOp::Open { project_id: None }),
                        cx,
                    );
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::kagan::actions::OpenUsage, _, cx| {
                    let usage = this.sidebar.read(cx).usage.clone();
                    usage.update(cx, Usage::toggle);
                }),
            )
            .on_action(cx.listener(Self::use_project_folder))
            .on_action(cx.listener(Self::use_terminal_link))
            .on_action(cx.listener(Self::use_chat_link))
            .on_action(cx.listener(Self::use_worktree_folder))
            .on_action(cx.listener(Self::retry_branches_action))
            .on_action(cx.listener(Self::retry_programs))
            .on_action(cx.listener(Self::toggle_start_fold))
            .on_action(cx.listener(Self::toggle_custom_command))
            .on_action(cx.listener(Self::pin_saved_program))
            .on_action(cx.listener(Self::rename_saved_program))
            .on_action(cx.listener(Self::delete_saved_program))
            .on_action(cx.listener(Self::save_saved_program))
            .on_action(cx.listener(Self::open_thread_actions))
            .on_action(cx.listener(Self::open_move_menu))
            .on_action(cx.listener(Self::begin_rename))
            .on_action(cx.listener(Self::copy_shown_thread_id))
            .on_action(cx.listener(Self::close_settings))
            .on_action(cx.listener(Self::escape_settings))
            .on_action(cx.listener(settings::next_control))
            .on_action(cx.listener(settings::previous_control))
            .on_action(cx.listener(Self::close_page))
            .on_action(commands::open_list)
            .on_action(commands::open_sheet)
            .on_action(commands::search_threads)
            .on_action(commands::open_saved_prompts)
            // A key reaches the root after every control that did not take it. Escape closes the
            // list or the sheet from wherever the keyboard is, including a section F6 moved it
            // to, while the card's own binding still runs the keys it has.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.commands.is_none() || event.keystroke.key != "escape" {
                    return;
                }
                this.close_commands(window, cx);
                cx.stop_propagation();
            }))
            .on_action(|_: &NextItem, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousItem, window, cx| window.focus_prev(cx))
            .on_action(cx.listener(Self::copy_window_selection))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| this.copy_selection(window, cx)),
            )
            // The kit's window selection: one layer for the window, painted before the content it
            // lets the person select.
            .child(TextSelectionLayer)
            .child(Self::drag_strip(cx))
            .child(window_body(self, columns, window, cx))
            .children(browser::links::layer(self, cx))
            // The list layer is the window's, not the body's, so its scrim covers the title bar
            // and the activity strip too; a toast is a window transient and draws after it.
            .children(commands::layer(self, window, cx))
            // With a layer open, or the panels drawn over the page, the toast moves to the window
            // root above its scrim; without one it stays in the center so the page's own layout
            // owns it.
            .children(
                (self.commands.is_some() || self.drawer_over_page())
                    .then(|| self.render_toasts(window, cx, Anchor::Window))
                    .flatten(),
            )
    }
}

fn window_body(
    kagan: &mut Kagan,
    columns: impl IntoElement,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> impl IntoElement {
    let right = kagan.right_layer(window, cx);
    let toggles = kagan.window_toggles(cx);
    let body = h_flex()
        .flex_1()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .child(div().flex_1().min_w_0().h_full().child(columns))
        .children(right)
        .child(toggles);
    kagan.focus_panel_on_paint(window, cx);
    body
}

impl Kagan {
    // The right panel's tab headers are made while the panel is built, so an open that lands the
    // keyboard on one waits for the frame that draws it; a frame that draws no panel keeps waiting.
    fn focus_panel_on_paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_panel_on_paint.take().is_none() {
            return;
        }
        if !self.right_drawn() {
            self.focus_panel_on_paint = Some(());
            return;
        }
        self.focus_right_panel(window, cx);
    }

    pub(super) fn columns(
        &mut self,
        main: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.left_fit();
        // The drawer's column is the group's last panel, so its left edge is a seam the person
        // drags, 8 points of sky from the page and the window.
        let drawer = self.panes.right.then(|| {
            let width = px(self.drawer_width(cx) + PAGE_INSET);
            (width, self.drawer(window, cx))
        });
        let appearance = resize_handle_appearance();
        let quiet = std::rc::Rc::new(
            move |handle: &ResizeHandleContext, window: &mut Window, cx: &mut App| {
                if handle.state() == ResizeHandleState::Idle {
                    // The kit falls back to its own line when a renderer declines, so an empty
                    // element is how the seam stays unpainted at rest.
                    Some(gpui::div().into_any_element())
                } else {
                    appearance(handle, window, cx)
                }
            },
        );
        h_resizable("columns")
            .with_handle_appearance(quiet)
            .with_state(&self.columns)
            .when(self.panes.left, |columns| {
                columns.child(
                    resizable_panel()
                        .flex_none()
                        .fixed()
                        .size(width)
                        .size_range(px(layout::LEFT_RANGE.0)..px(layout::LEFT_RANGE.1))
                        .child(self.left_side(window, cx)),
                )
            })
            .child(self.center_column(main, window, cx))
            .when_some(drawer, |columns, (width, column)| {
                columns.child(
                    resizable_panel()
                        .flex_none()
                        .size(width)
                        .size_range(
                            px(right::WIDTH_RANGE.0 + PAGE_INSET)
                                ..px(right::WIDTH_RANGE.1 + PAGE_INSET),
                        )
                        .child(column),
                )
            })
            .into_any_element()
    }

    fn fit_picker_columns(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.screen.shown(), Shown::Start(_)) {
            return;
        }
        let centre = f32::from(self.viewport)
            - if self.panes.left {
                f32::from(self.layout.left_width)
            } else {
                0.
            };
        let width = super::start::form_width(centre - self.drawer_inset(cx), cx);
        self.picker.update(cx, |picker, cx| {
            if picker.set_form_width(width, crate::theme::space(crate::theme::SpaceStep::Lg, cx)) {
                cx.notify();
            }
        });
    }

    pub(super) fn center_column(
        &mut self,
        main: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ResizablePanel {
        self.set_toasts_visible(true, window, cx);
        self.place_toasts(window, cx);
        let toasts = (self.commands.is_none() && !self.drawer_over_page())
            .then(|| self.render_toasts(window, cx, Anchor::Center))
            .flatten();
        let header = self.page_header(window, cx);
        let content = v_flex()
            .id("center")
            .track_focus(&self.center_focus)
            .ui_container()
            .relative()
            .size_full()
            .min_w_0()
            .when_some(self.note.clone(), |main, note| {
                main.child(
                    h_flex()
                        .id("note")
                        .ui_container()
                        .aria_label(note.clone())
                        .items_center()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .px(px(space(SpaceStep::Lg, cx)))
                        .py(px(space(SpaceStep::Sm, cx)))
                        .type_body(cx)
                        .text_color(cx.theme().danger)
                        .child(div().flex_initial().min_w_0().child(note))
                        .child(controls::reported(
                            "note-dismiss",
                            Facts::button("Dismiss"),
                            IconButton::new("note-dismiss-button", IconName::Close, "Dismiss")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.note = None;
                                    cx.notify();
                                })),
                        )),
                )
            })
            .children(
                self.shows_prompt_notice(cx)
                    .then(|| self.prompt_notice.clone())
                    .flatten()
                    .map(|(_, text)| Self::prompt_notice_element(&text, cx)),
            )
            .child(main)
            .children(toasts)
            .into_any_element();
        resizable_panel()
            .size_range(px(layout::CENTER_PANEL_MIN)..px(f32::MAX))
            .child(
                h_flex()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .child(super::shell::page_frame(header, content, cx)),
            )
    }

    pub(super) fn center_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.screen.current() {
            crate::kagan::screen::state::Center::Settings => {
                settings::main(self, window, cx).into_any_element()
            }
            crate::kagan::screen::state::Center::Page(_) => surface::page(self, window, cx),
            crate::kagan::screen::state::Center::Review(_) => {
                let replaced = self.replaced_body(kg_domain::Slot::Review, window, cx);
                self.render_review(replaced, window, cx)
            }
            crate::kagan::screen::state::Center::Archived(_) => {
                archived::list(self, window, cx).into_any_element()
            }
            crate::kagan::screen::state::Center::Skills(open) => {
                open.page.clone().into_any_element()
            }
            crate::kagan::screen::state::Center::Project { page, .. } => {
                page.clone().into_any_element()
            }
            crate::kagan::screen::state::Center::Automations { page, .. } => {
                page.clone().into_any_element()
            }
            crate::kagan::screen::state::Center::Design { page, .. } => {
                page.clone().into_any_element()
            }
            crate::kagan::screen::state::Center::Work(Shown::Thread(view)) => {
                self.render_thread(view, cx).into_any_element()
            }
            crate::kagan::screen::state::Center::Work(Shown::Chat(view)) => {
                self.render_chat(view, window, cx).into_any_element()
            }
            crate::kagan::screen::state::Center::Work(Shown::Start(project)) => {
                self.render_start(project, window, cx).into_any_element()
            }
            crate::kagan::screen::state::Center::Work(Shown::Nothing) => {
                self.render_welcome(cx).into_any_element()
            }
        }
    }
}
fn window_context(kagan: &Kagan, cx: &App) -> String {
    let mut context = if kagan.in_settings() {
        format!("{CONTEXT} {}", settings::CONTEXT)
    } else {
        CONTEXT.to_owned()
    };
    if kagan.shown_thread(cx).is_some() {
        context = format!("{context} {}=true", crate::plugins::THREAD);
    }
    if kagan.shown_project(cx).is_some() {
        context = format!("{context} {}=true", crate::plugins::PROJECT);
    }
    if kagan.screen.drawn(Side::Right) {
        context.push(' ');
        context.push_str(layout::RIGHT_OVERLAY);
    }
    context
}
