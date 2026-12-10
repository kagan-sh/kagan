// Saved programs in the new thread picker: pin, rename and delete; the rows come from `Discover`.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    WeakEntity, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, Program, ProgramOp, ProgramSource};

use super::list::custom_command;
use super::{Mode, Picker};
use crate::kagan::SaveSavedProgram;
use crate::kagan::controls::{control, dispatch, program_key};
use crate::theme::TypeScale as _;
use crate::theme::fixed::PROGRAM_ACTION;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Picker {
    pub(crate) fn save_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Custom || self.saving {
            return;
        }
        let name = self.name.read(cx).value().trim().to_owned();
        let op = if let Some(from) = self.editing.clone() {
            ProgramOp::Rename {
                name: from,
                to: name,
            }
        } else {
            let program = self.program.read(cx).value().trim().to_owned();
            let arguments = self.arguments.read(cx).value().trim().to_owned();
            match custom_command(&program, &arguments) {
                Ok(line) => ProgramOp::Save { name, line },
                Err((_, message)) => {
                    self.fail(message, cx);
                    return;
                }
            }
        };
        let task = Workspace::dispatch(Op::Program(op), cx);
        self.saving = true;
        self.after_change(task, window, cx);
    }

    // The name field becomes the only field, and Save becomes Rename, until the form closes.
    pub(super) fn begin_rename(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Custom, cx);
        self.editing = Some(name.to_owned());
        self.notice = None;
        self.name
            .update(cx, |state, cx| state.set_value(name, window, cx));
        window.focus(&self.name.focus_handle(cx), cx);
        cx.notify();
    }

    // The keyboard path to the buttons: each acts on the selected row, and only a saved program has
    // one.
    pub(crate) fn pin_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(program) = self.selected_saved() {
            self.set_pinned(program.label, !program.pinned, window, cx);
        }
    }

    pub(crate) fn rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(program) = self.selected_saved() {
            self.begin_rename(&program.label, window, cx);
        }
    }

    pub(crate) fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(program) = self.selected_saved() {
            self.remove_saved(program.label, window, cx);
        }
    }

    fn selected_saved(&self) -> Option<Program> {
        self.cards
            .selected()
            .filter(|program| program.source == ProgramSource::Saved)
            .cloned()
    }

    pub(super) fn set_pinned(
        &mut self,
        name: String,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = Workspace::dispatch(Op::Program(ProgramOp::Pin { name, pinned }), cx);
        self.after_change(task, window, cx);
    }

    pub(super) fn remove_saved(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = Workspace::dispatch(Op::Program(ProgramOp::Remove { name }), cx);
        self.after_change(task, window, cx);
    }

    // A change that worked reads the list again, which also closes the form. One that failed
    // keeps the form and says why.
    fn after_change(
        &mut self,
        task: Task<Result<OpResult, OpError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        this.name
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.set_mode(Mode::Catalog, cx);
                        let project = this.project.clone();
                        this.reload(project, window, cx);
                    }
                    Err(error) => this.fail(error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    fn fail(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(message.into());
        cx.notify();
    }
}

// Save, or Rename while a saved program is being renamed. Its key is the same action.
pub(super) fn save_control(editing: bool) -> impl IntoElement {
    let label = if editing { "Rename" } else { "Save program" };
    control(
        "saved-program-save",
        Facts::button(label),
        Button::new("saved-program-save-button")
            .small()
            .outline()
            .label(label)
            .on_click(dispatch(SaveSavedProgram)),
    )
}

pub(super) fn notice(text: SharedString, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .id("saved-program-notice")
        .ui_container()
        .type_caption(cx)
        .text_color(cx.theme().danger)
        .aria_label(text.clone())
        .child(text)
}

// A saved program's seal menu: pin or unpin, rename, and delete. Other seals have none. The menu
// sits in the cell's free top-right corner, clear of the seal's circle, so it never lands on the
// ring and it never changes the seal's size.
pub(super) fn card_actions(
    program: &Program,
    picker: &WeakEntity<Picker>,
    card_group: &str,
    selected: bool,
) -> Option<AnyElement> {
    if program.source != ProgramSource::Saved {
        return None;
    }
    let key = program_key(program);
    let name = program.label.clone();
    let pinned = program.pinned;
    // The button shows on the selected card or the one under the pointer, so a grid of names is
    // not a grid of menus.
    // The 24-point target grows past the cell's corner by the half the 12-point mark it centres
    // leaves, so the mark stays where it was, clear of the ring.
    let overhang = (PROGRAM_ACTION - crate::theme::fixed::PROGRAM_ROW_MARK) / 2.;
    let shown = h_flex()
        .absolute()
        .top(px(-overhang))
        .right(px(-overhang))
        .size(px(PROGRAM_ACTION))
        .invisible()
        .group_hover(card_group.to_owned(), gpui_kit::Styled::visible);
    let picker = picker.clone();
    let menu_key = key.clone();
    let button = Button::new(format!("program-actions-{key}-button"))
        .ghost()
        .p_0()
        .size(px(PROGRAM_ACTION))
        .min_w(px(PROGRAM_ACTION))
        .min_h(px(PROGRAM_ACTION))
        .child(Icon::new(IconName::Ellipsis).with_size(px(crate::theme::fixed::PROGRAM_ROW_MARK)))
        .accessibility_label(format!("Actions for {name}"))
        .tooltip("Program actions")
        // Only the selected card shows the button, and only then is it a Tab stop: Enter opens the
        // menu, so Pin, Rename and Delete are reachable without a pointer.
        .tab_stop(selected)
        .dropdown_menu(move |menu, _, _| {
            let pin = if pinned {
                ("Unpin", false)
            } else {
                ("Pin", true)
            };
            let pin_name = name.clone();
            let rename_name = name.clone();
            let delete_name = name.clone();
            menu.item(action_item(
                format!("program-pin-{menu_key}"),
                pin.0.to_owned(),
                picker.clone(),
                move |this, window, cx| this.set_pinned(pin_name.clone(), pin.1, window, cx),
            ))
            .item(action_item(
                format!("program-rename-{menu_key}"),
                "Rename".to_owned(),
                picker.clone(),
                move |this, window, cx| this.begin_rename(&rename_name, window, cx),
            ))
            .item(action_item(
                format!("program-delete-{menu_key}"),
                "Delete".to_owned(),
                picker.clone(),
                move |this, window, cx| this.remove_saved(delete_name.clone(), window, cx),
            ))
        });
    Some(
        if selected { shown.visible() } else { shown }
            .child(control(
                format!("program-actions-{key}"),
                Facts::button("Program actions"),
                button,
            ))
            .into_any_element(),
    )
}

fn action_item(
    id: String,
    label: String,
    picker: WeakEntity<Picker>,
    run: impl Fn(&mut Picker, &mut Window, &mut Context<Picker>) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        div()
            .id(ElementId::Name(id.clone().into()))
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                ..Facts::button(label.clone())
            })
            .child(label.clone())
    })
    .on_click(move |_, window, cx| {
        cx.stop_propagation();
        _ = picker.update(cx, |this, cx| run(this, window, cx));
    })
}
