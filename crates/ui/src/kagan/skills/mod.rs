#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
    )
)]
use crate::kagan::skills::state::{
    Back, Land, LeaveSkills, New, Open, OpenRow, Page, ROW_CONTEXT, Save, Shown, Sort,
};

use gpui::{
    AppContext as _, Context, EventEmitter, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, Styled as _, Window, div,
};
use kg_domain::{Op, OpResult, ProjectId, Skill, SkillOp, SkillSource, SkillTemplate};
use kg_kit::component::input::{InputEvent, InputState, TextareaState};

use super::Kagan;
use super::screen::FocusReturn;
use crate::kagan::screen::state::Center;

mod detail;
mod list;
mod new;
pub(super) mod state;

pub(in crate::kagan) const CONTEXT: &str = "SkillsPage";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("enter", OpenRow, Some(ROW_CONTEXT)),
    ]
}

pub(crate) struct ForkSkill {
    project: ProjectId,
    prompt: String,
}

// The description the person gave the Skills page; Kagan starts the thread that builds it.
pub(crate) struct BuildSkill {
    prompt: String,
}

impl EventEmitter<ForkSkill> for Page {}
impl EventEmitter<BuildSkill> for Page {}
impl EventEmitter<LeaveSkills> for Page {}

impl Page {
    pub(in crate::kagan) fn new(
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search skills"));
        let watch = cx.subscribe(&query, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut page = Self {
            frame: crate::ui_observe::FrameBounds::default(),
            project,
            listing: None,
            errors: Vec::new(),
            notice: None,
            query,
            filter: None,
            sort: Sort::Name,
            descending: false,
            template: SkillTemplate::Blank,
            save: Save::Yours,
            selected: None,
            editor: None,
            new: None,
            new_watch: None,
            confirming: false,
            list_task: None,
            detail_task: None,
            land: None,
            expected: String::new(),
            _watch: watch,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let op = Op::Skill(SkillOp::List {
            project_id: self.project.clone(),
        });
        let listed = crate::kagan::dispatch::send(op, cx);
        self.list_task = Some(cx.spawn(async move |this, cx| {
            let result = listed.await;
            _ = this.update(cx, |page, cx| {
                match result {
                    Ok(OpResult::Skills { skills, errors }) => {
                        page.listing = Some(skills);
                        page.errors = errors;
                    }
                    Ok(_) => {
                        page.listing = Some(Vec::new());
                        page.notice = Some("The skills did not load.".into());
                    }
                    Err(error) => {
                        page.listing = Some(Vec::new());
                        page.notice = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open(&mut self, name: String, cx: &mut Context<Self>) {
        let op = Op::Skill(SkillOp::Show {
            name,
            project_id: self.project.clone(),
        });
        let shown = crate::kagan::dispatch::send(op, cx);
        self.detail_task = Some(cx.spawn(async move |this, cx| {
            let result = shown.await;
            _ = this.update(cx, |page, cx| {
                page.detail_task = None;
                match result {
                    Ok(OpResult::Skill {
                        skill,
                        body,
                        files,
                        text,
                    }) => {
                        page.selected = Some(Shown {
                            skill,
                            body,
                            files,
                            text,
                        });
                        page.notice = None;
                        page.land = Some(Land::Back);
                    }
                    Ok(_) => page.notice = Some("The skill did not load.".into()),
                    Err(error) => page.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fork(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(shown)) = (self.project.clone(), self.selected.as_ref()) else {
            return;
        };
        cx.emit(ForkSkill {
            project,
            prompt: fork_prompt(&shown.skill),
        });
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The question is the top layer: Escape cancels it and keeps the page it asks about.
        if self.confirming {
            self.confirming = false;
            self.land = Some(Land::Delete);
            cx.notify();
            return;
        }
        // Escape closes the top one: a detail the person opened over the box.
        if self.selected.take().is_some() {
            self.editor = None;
            self.confirming = false;
            self.notice = None;
            // The box stays, so the keyboard goes back into it rather than the search.
            if self.new.is_some() {
                self.focus_new(window, cx);
                return;
            }
            window.focus(&self.search_focus(cx), cx);
            cx.notify();
            return;
        }
        if self.new.take().is_some() {
            self.notice = None;
            // The box was the layer closed, and the search is the page's named control.
            window.focus(&self.search_focus(cx), cx);
            cx.notify();
            return;
        }
        // Nothing is open, so Escape closes the page, the way Automations and Settings do.
        cx.emit(LeaveSkills);
    }

    fn set_filter(&mut self, filter: Option<SkillSource>, cx: &mut Context<Self>) {
        self.filter = filter;
        cx.notify();
    }

    fn set_sort(&mut self, sort: Sort, descending: bool, cx: &mut Context<Self>) {
        self.sort = sort;
        self.descending = descending;
        cx.notify();
    }

    fn set_template(&mut self, template: SkillTemplate, cx: &mut Context<Self>) {
        self.template = template;
        cx.notify();
    }

    fn set_save(&mut self, save: Save, cx: &mut Context<Self>) {
        self.save = save;
        cx.notify();
    }

    fn count(&self, filter: Option<SkillSource>) -> usize {
        self.listing
            .iter()
            .flatten()
            .filter(|skill| filter.is_none_or(|source| skill.source == source))
            .count()
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail_busy() {
            return;
        }
        let Some(shown) = self.selected.as_ref() else {
            return;
        };
        let op = Op::Skill(SkillOp::Remove {
            name: shown.skill.name.clone(),
            project_id: self.project.clone(),
        });
        let removed = crate::kagan::dispatch::send(op, cx);
        self.detail_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = removed.await;
            _ = this.update_in(cx, |page, window, cx| {
                page.detail_task = None;
                match result {
                    Ok(_) => {
                        page.selected = None;
                        page.confirming = false;
                        page.notice = None;
                        // The Delete button that had the keyboard goes with the detail; the
                        // search is the list's named control.
                        let search = page.search_focus(cx);
                        window.focus(&search, cx);
                        page.reload(cx);
                    }
                    Err(error) => {
                        page.confirming = false;
                        page.notice = Some(error.to_string());
                        // The question's answers go with it; Delete is the control it came from.
                        page.land = Some(Land::Delete);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail_busy() {
            return;
        }
        let Some(shown) = self
            .selected
            .as_ref()
            .filter(|shown| shown.skill.path.is_some())
        else {
            return;
        };
        let text = shown.text.clone();
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(8, 24)
                .default_value(text.clone())
        });
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.expected = text;
        self.editor = Some(editor);
        self.detail_task = None;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.detail_busy() {
            return;
        }
        let (Some(editor), Some(shown)) = (self.editor.clone(), self.selected.as_ref()) else {
            return;
        };
        let text = editor.read(cx).value().to_string();
        let op = Op::Skill(SkillOp::Update {
            name: shown.skill.name.clone(),
            text,
            expected: Some(self.expected.clone()),
            project_id: self.project.clone(),
        });
        let updated = crate::kagan::dispatch::send(op, cx);
        let name = shown.skill.name.clone();
        self.detail_task = Some(cx.spawn(async move |this, cx| {
            let result = updated.await;
            _ = this.update(cx, |page, cx| {
                page.detail_task = None;
                match result {
                    Ok(_) => {
                        page.editor = None;
                        page.land = Some(Land::Back);
                        page.notice = None;
                        page.open(name, cx);
                        page.reload(cx);
                    }
                    Err(error) => page.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn query_is_empty(&self, cx: &gpui::App) -> bool {
        self.query.read(cx).value().trim().is_empty()
    }

    fn detail_busy(&self) -> bool {
        self.detail_task
            .as_ref()
            .is_some_and(|task| !task.is_ready())
    }

    pub(in crate::kagan) fn search_focus(&self, cx: &gpui::App) -> FocusHandle {
        self.query.focus_handle(cx)
    }

    fn yours_is_empty(&self) -> bool {
        self.filter == Some(SkillSource::User)
            && self
                .listing
                .iter()
                .flatten()
                .all(|skill| skill.source != SkillSource::User)
    }

    fn visible(&self, cx: &gpui::App) -> Vec<Skill> {
        let query = self.query.read(cx).value().trim().to_lowercase();
        let mut skills: Vec<Skill> = self
            .listing
            .iter()
            .flatten()
            .filter(|skill| self.filter.is_none_or(|source| skill.source == source))
            .filter(|skill| {
                query.is_empty()
                    || skill.name.to_lowercase().contains(&query)
                    || skill.description.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        match self.sort {
            Sort::Name => skills.sort_by(|a, b| a.name.cmp(&b.name)),
            Sort::Source => skills.sort_by(|a, b| {
                let by_source = source_rank(a.source).cmp(&source_rank(b.source));
                let by_source = if self.descending {
                    by_source.reverse()
                } else {
                    by_source
                };
                by_source.then_with(|| a.name.cmp(&b.name))
            }),
        }
        if self.descending && self.sort == Sort::Name {
            skills.reverse();
        }
        skills
    }
}

fn fork_prompt(skill: &Skill) -> String {
    let source = match &skill.path {
        Some(path) => format!("Read its instructions first: {}.", path.display()),
        None => format!(
            "Read its instructions first with `kg skill show {}`.",
            skill.name
        ),
    };
    format!(
        "Make a new skill with its own name, based on the skill `{}`. {source} Do not edit or copy the source skill. Give the new skill its own folder and SKILL.md in the user skills folder, with `kg skill new <name>` and then `kg skill update <name> <text>`.",
        skill.name
    )
}

pub(in crate::kagan) fn source_rank(source: SkillSource) -> u8 {
    match source {
        SkillSource::Bundled => 0,
        SkillSource::Plugin => 1,
        SkillSource::User => 2,
        SkillSource::Project => 3,
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _frame = crate::ui_observe::frame_guard(window, &self.frame);
        let content = if self.selected.is_some() {
            detail::render(self, window, cx)
        } else {
            list::render(self, window, cx)
        };
        div()
            .key_context(CONTEXT)
            .size_full()
            .min_h_0()
            .on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx)))
            .child(content)
    }
}

impl Kagan {
    pub(super) fn shows_skills(&self) -> bool {
        matches!(self.screen.current(), Center::Skills(..))
    }

    fn fork_skill(&mut self, request: &ForkSkill, window: &mut Window, cx: &mut Context<Self>) {
        self.open_start(&request.project, window, cx);
        self.start.prompt = Some(request.prompt.clone());
        cx.notify();
    }

    fn build_skill(&mut self, request: &BuildSkill, window: &mut Window, cx: &mut Context<Self>) {
        self.start_build("New skill", &request.prompt, window, cx);
    }

    // `kg skill start`: the page's new-skill box, ready for what the skill should do.
    pub(in crate::kagan) fn ask_for_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_skills(window, cx);
        if let Center::Skills(open) = self.screen.current() {
            let page = open.page.clone();
            page.update(cx, |page, cx| page.start_ask(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn show_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_skills() {
            cx.notify();
            return;
        }
        self.screen.remember_center(window, cx);
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        let project = self.shown_project(cx);
        let page = cx.new(|cx| Page::new(project, window, cx));
        let frame = self.frame.clone();
        page.update(cx, |page, _| page.frame = frame);
        let fork = cx.subscribe_in(&page, window, |this, _, request: &ForkSkill, window, cx| {
            this.fork_skill(request, window, cx);
        });
        let build = cx.subscribe_in(
            &page,
            window,
            |this, _, request: &BuildSkill, window, cx| {
                this.build_skill(request, window, cx);
            },
        );
        let leave = cx.subscribe_in(&page, window, |this, _, _: &LeaveSkills, window, cx| {
            this.leave_skills(window, cx);
        });
        let focus = page.read(cx).search_focus(cx);
        self.open_center(
            Center::Skills(Open {
                page,
                _fork: fork,
                _build: build,
                _leave: leave,
            }),
            window,
            cx,
        );
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::kagan) fn leave_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shows_skills() {
            return;
        }
        self.close_center(cx);
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{App, AppContext as _, Entity, TestAppContext};

    use super::Page;
    use crate::kagan::Kagan;
    use crate::kagan::screen::state::Center;
    use crate::tests::kagan::{open, wait_until};

    fn page(cx: &App, kagan: &Entity<Kagan>) -> Entity<Page> {
        let Center::Skills(open) = kagan.read(cx).screen.current() else {
            panic!("the skills page is not on screen");
        };
        open.page.clone()
    }

    fn busy(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> bool {
        cx.update(|cx| page(cx, kagan).read(cx).detail_busy())
    }

    #[gpui::test]
    fn detail_busy_is_set_while_a_save_is_in_flight_and_clears_when_it_lands(
        cx: &mut TestAppContext,
    ) {
        let (kagan, window, data) = open(cx);
        let folder = data.path().join("skills").join("busy-test");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("SKILL.md"),
            "---\nname: busy-test\ndescription: Busy-state test.\n---\n\nBody.\n",
        )
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.show_skills(window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        let skills = cx.update(|cx| page(cx, &kagan));
        skills.update(cx, |page, cx| page.open("busy-test".into(), cx));
        wait_until(cx, |cx| {
            cx.update(|cx| page(cx, &kagan).read(cx).selected.is_some())
        });
        cx.update_window(window, |_, window, cx| {
            skills.update(cx, |page, cx| page.start_edit(window, cx));
        })
        .unwrap();

        cx.update(|cx| skills.update(cx, Page::save));
        assert!(
            busy(cx, &kagan),
            "detail_busy stayed false while the save was in flight"
        );
        wait_until(cx, |cx| !busy(cx, &kagan));
        assert!(
            !busy(cx, &kagan),
            "detail_busy stayed true after the save landed"
        );
    }
}
