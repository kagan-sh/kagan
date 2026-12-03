use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable as _, IntoElement,
    ParentElement as _, ScrollHandle, SharedString, Styled as _, Subscription, Task, Window,
};
use kg_domain::{Program, split_program};

use super::{CloseCustomCommand, RetryPrograms};

pub(crate) const CONTEXT: &str = "ProgramPicker";
// The card grid alone takes Enter: a focused button under it keeps its own Enter.
pub(crate) const GRID_CONTEXT: &str = "ProgramGrid";
// The Custom command button: the start form binds Enter to nothing in its controls, so the button
// binds its own.
pub(crate) const CUSTOM_CONTEXT: &str = "ProgramCustom";

pub(crate) fn bindings() -> [gpui_kit::KeyBinding; 6] {
    use gpui_kit::KeyBinding;
    use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
    [
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(GRID_CONTEXT)),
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

// The cards in a row, when the grid is at its widest. A narrower form draws two.
const COLUMNS: u16 = 3;
// Under this much form width, three cards a row are too narrow.
const TWO_COLUMN_WIDTH: f32 = 600.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Catalog,
    Custom,
}

// The program cards: the programs that match the search, then the custom command card.
pub(super) struct Cards {
    // The one search model every searchable list reads.
    pub(super) search: crate::kagan::search::Search<Program>,
    loading: bool,
    // The cards in a row, as the last paint laid them out. Up and Down move by this many.
    columns: usize,
}

// A program matches on its name or on its command line.
fn keeps(program: &Program, needle: &str) -> bool {
    program.label.to_lowercase().contains(needle) || program.command.to_lowercase().contains(needle)
}

impl Picker {
    // The form's field width decides the grid's columns: two under 600 points, otherwise three.
    pub(crate) fn set_form_width(&mut self, width: f32) -> bool {
        let columns = if width > 0. && width < TWO_COLUMN_WIDTH {
            2
        } else {
            usize::from(COLUMNS)
        };
        let changed = self.cards.columns != columns;
        self.cards.columns = columns;
        changed
    }
}

impl Cards {
    fn new() -> Self {
        Self {
            search: crate::kagan::search::Search::default(),
            loading: false,
            columns: usize::from(COLUMNS),
        }
    }

    fn search(&mut self, query: &str) {
        self.search.search(query, keeps);
    }

    fn filter(&mut self) {
        self.search.filter(keeps);
    }

    fn selected(&self) -> Option<&Program> {
        self.search.selected()
    }
}

pub(crate) struct Picker {
    state: Programs,
    cards: Cards,
    // Keys go to the grid when a card has the focus; the search field keeps its own arrows.
    grid: FocusHandle,
    scroll: ScrollHandle,
    search: Entity<InputState>,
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

use list::{Field, custom_command, custom_field};
mod render;
pub(crate) mod saved;
mod state;
impl Picker {
    fn render_custom(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let focused = |input: &Entity<InputState>| input.focus_handle(cx).is_focused(window);
        if self.editing.is_some() {
            return v_flex()
                .gap_2()
                .child(custom_field(
                    "custom-name",
                    "Name",
                    &self.name,
                    None,
                    muted,
                    focused(&self.name),
                    cx,
                ))
                .child(saved::save_control(true))
                .into_any_element();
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
                (None, Some(("custom-preview", preview)))
            }
            Err((Field::Program, message)) => (Some(("program-feedback", message)), None),
            Err((Field::Arguments, message)) => (None, Some(("arguments-feedback", message))),
        };
        v_flex()
            .gap_2()
            .child(custom_field(
                "custom-program",
                "Program",
                &self.program,
                program_note,
                muted,
                focused(&self.program),
                cx,
            ))
            .child(custom_field(
                "custom-arguments",
                "Arguments",
                &self.arguments,
                arguments_note,
                muted,
                focused(&self.arguments),
                cx,
            ))
            .child(custom_field(
                "custom-name",
                "Name",
                &self.name,
                None,
                muted,
                focused(&self.name),
                cx,
            ))
            .child(saved::save_control(false))
            .into_any_element()
    }
}
