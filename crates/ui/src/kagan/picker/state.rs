use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Focusable as _, Window};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, ProgramList, ProgramOp};

use super::list::custom_command;
use super::{Cards, Mode, Picker, Programs, Start};

impl Picker {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search programs"));
        let program =
            cx.new(|cx| InputState::new(window, cx).placeholder("Program, such as claude"));
        let arguments = cx.new(|cx| InputState::new(window, cx).placeholder("Arguments, if any"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name, to save it"));
        let mut subscriptions =
            vec![
                cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                    InputEvent::Change => this.search_changed(cx),
                    InputEvent::PressEnter { .. } => this.pick_cursor(window, cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                }),
            ];
        subscriptions.extend([&program, &arguments].map(|field| {
            cx.subscribe_in(field, window, |_, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    cx.emit(Start);
                }
            })
        }));
        // A refusal says what to change, so it goes once the person starts changing a field.
        subscriptions.extend([&program, &arguments, &name].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, _, cx| {
                if let InputEvent::Change = event {
                    this.notice = None;
                    cx.notify();
                }
            })
        }));
        subscriptions.push(
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.save_program(window, cx);
                }
            }),
        );
        Self {
            state: Programs::default(),
            cards: Cards::new(),
            open: false,
            grid: cx.focus_handle().tab_stop(true),
            scroll: gpui_kit::ScrollHandle::new(),
            search,
            custom: cx.focus_handle().tab_stop(true),
            mode: Mode::Catalog,
            program,
            arguments,
            name,
            editing: None,
            notice: None,
            _subscriptions: subscriptions,
            load_task: None,
            project: None,
            saving: false,
        }
    }

    pub(crate) fn project(&self) -> Option<kg_domain::ProjectId> {
        self.project.clone()
    }

    // Opening the picker or switching projects: the search and the old program list are dropped,
    // and the grid shows a loading line until the programs arrive.
    pub(crate) fn load(
        &mut self,
        project: Option<kg_domain::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.set_mode(Mode::Catalog, cx);
        self.cards.search = crate::kagan::search::Search::default();
        self.cards.chosen = None;
        self.open = false;
        self.state = Programs::Loading;
        self.cards.loading = true;
        self.reload(project, window, cx);
    }

    // A change to the saved programs: the grid stays on screen, and the card the person had
    // selected stays selected if it is still there. The mode stays too, so rereading a screen
    // keeps a custom program the person typed.
    pub(crate) fn reload(
        &mut self,
        project: Option<kg_domain::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project.clone_from(&project);
        self.notice = None;
        let task = Workspace::dispatch(
            Op::Program(ProgramOp::Discover {
                project_id: project.clone(),
            }),
            cx,
        );
        let window = window.window_handle();
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = cx.update_window(window, |_, _, cx| {
                _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(OpResult::Programs(list)) => this.show(list, cx),
                        Ok(_) => this.state = Programs::Failed("the reply had no programs".into()),
                        Err(error) => this.state = Programs::Failed(error.to_string()),
                    }
                    cx.notify();
                });
            });
            let versions = cx.update(|cx| {
                Workspace::dispatch(
                    Op::Program(ProgramOp::List {
                        project_id: project,
                    }),
                    cx,
                )
            });
            if let Ok(OpResult::Programs(programs)) = versions.await {
                _ = this.update(cx, |this, cx| {
                    let cards = &mut this.cards;
                    for program in &mut cards.search.all {
                        if let Some(found) = programs.programs.iter().find(|found| {
                            found.command == program.command && found.path == program.path
                        }) {
                            program.version.clone_from(&found.version);
                        }
                    }
                    for program in &mut cards.search.matches {
                        if let Some(found) = cards.search.all.iter().find(|found| {
                            found.command == program.command && found.path == program.path
                        }) {
                            program.version.clone_from(&found.version);
                        }
                    }
                    cx.notify();
                });
            }
        }));
    }

    // Enter picks the program under the keyboard, in the row or in the search, and closes the list:
    // Start is the only door that starts a thread, so Enter never spends one by surprise.
    pub(super) fn pick_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.cards.search.cursor;
        self.select(index, window, cx);
        self.dismiss_card(window, cx);
    }

    // A click in the card picks the row and closes it: the row's seals keep the same choice, and
    // Start stays the one door that starts.
    pub(super) fn pick_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cards.search.cursor = index;
        self.pick_cursor(window, cx);
    }

    pub(super) fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.grid, cx);
        self.set_mode(Mode::Catalog, cx);
        self.cards.search.cursor = index;
        self.cards.remember();
        cx.notify();
    }

    fn search_changed(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        self.cards.search(&query);
        cx.notify();
    }

    pub(super) fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let last = self
            .cards
            .search
            .matches
            .len()
            .saturating_sub(1)
            .cast_signed();
        let next = (self.cards.search.cursor.cast_signed() + step).clamp(0, last);
        self.cards.search.cursor = next.cast_unsigned();
        self.scroll.scroll_to_item(self.cards.search.cursor);
        cx.notify();
    }

    fn show(&mut self, list: ProgramList, cx: &mut Context<Self>) {
        let reloading = matches!(self.state, Programs::Loaded);
        let kept = reloading
            .then(|| self.cards.selected().map(|p| (p.command.clone(), p.source)))
            .flatten();
        self.state = Programs::Loaded;
        self.cards.loading = false;
        self.cards.search.all = list.programs;
        self.cards.filter();
        let place = kept.and_then(|(command, source)| {
            self.cards
                .search
                .matches
                .iter()
                .position(|p| p.command == command && p.source == source)
        });
        if let Some(row) = place {
            self.cards.search.cursor = row;
            self.scroll.scroll_to_item(row);
        } else if let Some(default) = &list.default
            && let Some(row) = self
                .cards
                .search
                .matches
                .iter()
                .position(|p| &p.command == default)
        {
            self.cards.search.cursor = row;
        }
        self.cards.remember();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn use_custom(
        &mut self,
        program: &str,
        arguments: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_mode(Mode::Custom, cx);
        self.open = true;
        self.program
            .update(cx, |state, cx| state.set_value(program, window, cx));
        self.arguments
            .update(cx, |state, cx| state.set_value(arguments, window, cx));
        self.focus_custom(window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Custom => self.close_custom(window, cx),
            Mode::Catalog => {
                self.set_mode(Mode::Custom, cx);
                self.open_list(window, cx);
                self.focus_custom(window, cx);
                cx.notify();
            }
        }
    }

    // The opener seal shows the searchable list; the same list closes back to the row. The custom
    // fields take the card's place, so the opener leaves them and shows the programs.
    pub(crate) fn toggle_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Custom {
            self.close_custom(window, cx);
            self.open_list(window, cx);
        } else if self.open {
            self.close_list(window, cx);
        } else {
            self.open_list(window, cx);
        }
    }

    pub(crate) fn list_open(&self) -> bool {
        self.open
    }

    // The searchable card is the list drawn over the form in the row's place; the custom command's
    // fields take that place instead, so only the card is a layer of its own.
    pub(crate) fn card_open(&self) -> bool {
        self.open && self.mode == Mode::Catalog
    }

    pub(crate) fn open_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.focus(window, cx);
        // The card shows the chosen row even when it sits past its first few.
        self.scroll.scroll_to_item(self.cards.search.cursor);
        cx.notify();
    }

    pub(crate) fn close_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Catalog, cx);
        // The card's own controls are the search and the custom command row; when the keyboard is
        // anywhere else, the person left it there, so closing the card does not take it.
        let held = window.focused(cx).is_some_and(|focused| {
            focused == self.search.focus_handle(cx) || focused == self.custom
        });
        self.dismiss_card(window, cx);
        if held {
            window.focus(&self.grid, cx);
        }
    }

    // The fields take the card's place, so leaving them lands on the row, not on a card the person
    // did not open.
    pub(super) fn close_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Catalog {
            return;
        }
        self.set_mode(Mode::Catalog, cx);
        self.dismiss_card(window, cx);
        window.focus(&self.grid, cx);
    }

    // A closed card keeps no query: the row shows every program, and the next opening starts from
    // all of them with the opener naming them all. Where the keyboard goes is the caller's to say,
    // because the fields that took the card's place leave it on the row.
    fn dismiss_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.cards.clear_query();
        self.search
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    // Leaving the custom command ends a rename too.
    pub(super) fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        if mode == Mode::Catalog {
            self.editing = None;
        }
        cx.notify();
    }

    fn focus_custom(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.program.focus_handle(cx), cx);
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            window.focus(&self.search.focus_handle(cx), cx);
        } else {
            window.focus(&self.grid, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn focus_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.grid, cx);
    }

    pub(crate) fn command(&self, cx: &App) -> Result<String, String> {
        if self.mode == Mode::Custom {
            let program = self.program.read(cx).value().trim().to_owned();
            let arguments = self.arguments.read(cx).value().trim().to_owned();
            return custom_command(&program, &arguments).map_err(|(_, message)| message);
        }
        match &self.state {
            Programs::Loaded => {}
            Programs::Loading => return Err("Looking for programs…".into()),
            Programs::Failed(_) => return Err("Retry looking for programs to start.".into()),
        }
        match self.cards.selected() {
            Some(program) if program.installed() => Ok(program.command.clone()),
            Some(program) => Err(format!(
                "{} is not installed. Install it, or choose another program.",
                program.label
            )),
            None => Err("Choose a program to start.".into()),
        }
    }
}
