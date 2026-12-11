use gpui_kit::component::FocusableExt as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable as _, IntoElement,
    ScrollHandle, SharedString, Styled as _, Subscription, Task, Window, px,
};
use kg_domain::{Program, split_program};

use super::{CloseCustomCommand, RetryPrograms};
use crate::kagan::controls::{CONTROL_HEIGHT, control, dispatch};
use crate::ui_registry::Facts;

pub(crate) const CONTEXT: &str = "ProgramPicker";
// The card grid alone takes Enter: a focused button under it keeps its own Enter.
pub(crate) const GRID_CONTEXT: &str = "ProgramGrid";
// The Custom command button: the start form binds Enter to nothing in its controls, so the button
// binds its own.
pub(crate) const CUSTOM_CONTEXT: &str = "ProgramCustom";

pub(crate) fn bindings() -> [gpui_kit::KeyBinding; 7] {
    use gpui_kit::KeyBinding;
    use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
    [
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(GRID_CONTEXT)),
        KeyBinding::new("space", crate::kagan::SelectCard, Some(GRID_CONTEXT)),
        KeyBinding::new(
            "enter",
            crate::kagan::ToggleCustomCommand,
            Some(CUSTOM_CONTEXT),
        ),
    ]
}

pub(crate) struct Start;
pub(crate) struct Close;

#[derive(Default)]
enum Programs {
    #[default]
    Loading,
    Loaded,
    Failed(String),
}

// The most seals a row holds when the form's width is not known yet.
const DEFAULT_PER_ROW: usize = 6;
// The fewest: one seal and the door to the rest.
const MIN_PER_ROW: usize = 2;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Catalog,
    Custom,
}

// The program a card remembers: its command and the folder that tells two alike commands apart.
#[derive(Clone)]
struct Choice {
    command: String,
    path: Option<std::path::PathBuf>,
}

pub(super) struct Cards {
    // The one search model every searchable list reads.
    pub(super) search: crate::kagan::search::Search<Program>,
    // The program the card opened on, so a query that matches nothing never moves the choice.
    chosen: Option<Choice>,
    loading: bool,
    // The seals in a row, as the form's width allows. Up and Down move by this many.
    per_row: usize,
}

fn keeps(program: &Program, needle: &str) -> bool {
    program.label.to_lowercase().contains(needle) || program.command.to_lowercase().contains(needle)
}

impl Picker {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a form width in points is small and non-negative, and the floor is a seal count"
    )]
    pub(crate) fn set_form_width(&mut self, width: f32, gap: f32) -> bool {
        let pitch = crate::theme::fixed::PROGRAM_CELL + gap;
        let fit = if width > 0. {
            ((width + gap) / pitch).floor() as usize
        } else {
            DEFAULT_PER_ROW
        };
        let fit = fit.max(MIN_PER_ROW);
        let changed = self.cards.per_row != fit;
        self.cards.per_row = fit;
        changed
    }
}

impl Cards {
    fn new() -> Self {
        Self {
            search: crate::kagan::search::Search::default(),
            chosen: None,
            loading: false,
            per_row: DEFAULT_PER_ROW,
        }
    }

    fn per_row(&self) -> usize {
        self.per_row.max(MIN_PER_ROW)
    }

    fn search(&mut self, query: &str) {
        self.search.search(query, keeps);
        self.remember_shown();
    }

    fn filter(&mut self) {
        self.search.filter(keeps);
        self.remember_shown();
    }

    // A query moves the choice to the one row it leaves, so that row is the choice from then on; a
    // query that leaves no row moves nothing.
    fn remember_shown(&mut self) {
        if self.selected().is_some() {
            self.remember();
        }
    }

    // The program the row wears now, remembered as the choice a query never changes.
    fn remember(&mut self) {
        self.chosen = self.selected().map(|program| Choice {
            command: program.command.clone(),
            path: program.path.clone(),
        });
    }

    // Every program is shown again, and the program in force stays the chosen one: a query is the
    // card's, not the screen's, so closing the card takes it and the choice with it. A query that
    // matched nothing left the cursor on no row, so the remembered choice puts it back.
    fn clear_query(&mut self) {
        // The empty query must not re-remember the first row: the choice is the one from before.
        self.search.search("", keeps);
        let Some(choice) = self.chosen.clone() else {
            return;
        };
        if let Some(index) =
            self.search.matches.iter().position(|program| {
                program.command == choice.command && program.path == choice.path
            })
        {
            self.search.cursor = index;
        }
    }

    fn selected(&self) -> Option<&Program> {
        self.search.selected()
    }
}

pub(crate) struct Picker {
    state: Programs,
    cards: Cards,
    // The seals are one row in the form; the opener shows the searchable list in their place.
    open: bool,
    // Keys go to the seals when they have the focus; the search field keeps its own arrows.
    grid: FocusHandle,
    scroll: ScrollHandle,
    search: Entity<InputState>,
    // The card's custom command row: the card's other control, beside the search.
    custom: FocusHandle,
    mode: Mode,
    program: Entity<InputState>,
    arguments: Entity<InputState>,
    // The name a custom command is saved under. While `editing`, it is the only field: a rename.
    name: Entity<InputState>,
    editing: Option<String>,
    notice: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
    load_task: Option<Task<()>>,
    // The project the program list was read for: its default, and the default of a retry.
    project: Option<kg_domain::ProjectId>,
    // A save or rename is in flight. A second submit meanwhile is ignored, so Enter twice cannot
    // rename the same program twice.
    saving: bool,
}

impl EventEmitter<Start> for Picker {}
impl EventEmitter<Close> for Picker {}

mod list;
pub(crate) mod mark;

use list::{Field, custom_command};
mod render;
mod row;
pub(crate) mod saved;
mod state;
impl Picker {
    fn render_custom(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let field = |id: &'static str,
                     label: &'static str,
                     input: &Entity<InputState>,
                     note: Option<crate::design::FieldNote>| {
            let mut field = crate::design::Field::new(id)
                .facts(Facts::input(label, input, cx))
                .focused(input.focus_handle(cx).is_focused(window));
            if let Some(note) = note {
                field = field.note(note);
            }
            (
                label,
                field.render(
                    Input::new(input)
                        .bordered(false)
                        .focus_ring(false)
                        .text_size(px(crate::theme::type_body(cx)))
                        .min_h(px(CONTROL_HEIGHT)),
                    cx,
                ),
            )
        };
        let cancel = control(
            "custom-cancel",
            Facts::button("Cancel"),
            Button::new("custom-cancel-button")
                .small()
                .ghost()
                .label("Cancel")
                .on_click(dispatch(crate::kagan::CloseCustomCommand)),
        )
        .into_any_element();
        if self.editing.is_some() {
            return crate::design::inline_form(
                "custom-form",
                vec![field("custom-name", "Name", &self.name, None)],
                vec![cancel, saved::save_control(true).into_any_element()],
                cx,
            );
        }
        let (program_note, arguments_note) = match custom_command(
            self.program.read(cx).value().trim(),
            self.arguments.read(cx).value().trim(),
        ) {
            Ok(command) => {
                let (name, args) = split_program(&command).unwrap_or_default();
                let preview = match args.len() {
                    0 => format!("Runs {name}"),
                    count => format!(
                        "Runs {name} with {count} {}",
                        if count == 1 { "argument" } else { "arguments" }
                    ),
                };
                (None, Some(crate::design::FieldNote::Help(preview.into())))
            }
            Err((Field::Program, message)) => {
                (Some(crate::design::FieldNote::Error(message.into())), None)
            }
            Err((Field::Arguments, message)) => {
                (None, Some(crate::design::FieldNote::Error(message.into())))
            }
        };
        crate::design::inline_form(
            "custom-form",
            vec![
                field("custom-program", "Program", &self.program, program_note),
                field(
                    "custom-arguments",
                    "Arguments",
                    &self.arguments,
                    arguments_note,
                ),
                field("custom-name", "Name", &self.name, None),
            ],
            vec![cancel, saved::save_control(false).into_any_element()],
            cx,
        )
    }
}
