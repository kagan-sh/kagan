use std::collections::HashMap;
use std::path::Path;

use super::follow_prompt;
use crate::kagan::start::state::{
    BranchPick, Branches, FolderUse, Panel, ProjectIntent, StartFolder, base_of,
};
use gpui::{AppContext as _, Context, Window};
use kg_domain::{
    EnvironmentId, EnvironmentOp, EnvironmentSpec, EnvironmentStatus, Op, OpResult, ProjectBranch,
    ProjectId, ProjectKind, Run, ThreadOp,
};

use super::{pinned_setup, project_kind, project_path};
use crate::kagan::Kagan;
use crate::kagan::actions::{
    DeleteSavedProgram, PinSavedProgram, RenameSavedProgram, RetryBranches, RetryPrograms,
    SaveSavedProgram, ToggleCustomCommand, UseChatLink, UseProjectFolder, UseTerminalLink,
    UseWorktreeFolder,
};
use crate::kagan::screen::state::Shown;
impl Kagan {
    pub(in crate::kagan) fn load_branches(&mut self, project: ProjectId, cx: &mut Context<Self>) {
        let epoch = self.start.setup_epoch;
        let op = Op::Environment(EnvironmentOp::Branches {
            project_id: project.clone(),
        });
        let task = crate::kagan::dispatch::send(op, cx);
        self.start.load = Some(cx.spawn(async move |this, cx| {
            let branches = match task.await {
                Ok(OpResult::Branches(branches)) => Branches::Loaded(branches),
                Ok(_) => Branches::Failed("the reply had no branches".into()),
                Err(error) => Branches::Failed(error.to_string()),
            };
            let rev = match &branches {
                Branches::Loaded(list) => base_of(list),
                Branches::Loading | Branches::Failed(_) => None,
            };
            let setup = match rev {
                Some(rev) => pinned_setup(project.clone(), rev, cx).await,
                None => None,
            };
            _ = this.update(cx, |this, cx| {
                if matches!(this.screen.shown(), Shown::Start(shown) if *shown == project) {
                    this.start.branches = branches;
                    this.refresh_busy(cx);
                    if this.start.setup_epoch == epoch
                        && matches!(this.start.pick, BranchPick::Current)
                    {
                        this.start.setup = setup;
                    } else {
                        this.reload_setup(cx);
                    }
                    cx.notify();
                }
            });
        }));
    }

    pub(in crate::kagan) fn retry_branches_action(
        &mut self,
        _: &RetryBranches,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Shown::Start(project) = self.screen.shown() else {
            return;
        };
        let project = project.clone();
        self.start.setup_epoch = self.start.setup_epoch.wrapping_add(1);
        self.close_branch_menu(window, cx);
        self.start.branches = Branches::Loading;
        self.start.setup = None;
        self.load_branches(project, cx);
        cx.notify();
    }

    pub(super) fn setup_ready(&self) -> bool {
        if self.start.reuse.is_some() {
            return true;
        }
        match self.chosen_folder() {
            Some(StartFolder::Worktree) => self.start.setup.is_some(),
            Some(StartFolder::Project) | None => true,
        }
    }

    pub(super) fn chosen_folder(&self) -> Option<StartFolder> {
        match &self.start.branches {
            Branches::Loading | Branches::Failed(_) => None,
            Branches::Loaded(branches) => {
                if branches.head.is_none() {
                    return Some(StartFolder::Project);
                }
                Some(self.start.folder.unwrap_or(StartFolder::Worktree))
            }
        }
    }

    pub(super) fn start_environment(&self, kind: ProjectKind) -> Option<EnvironmentSpec> {
        if let Some(reuse) = &self.start.reuse {
            return Some(EnvironmentSpec::Reuse {
                environment_id: reuse.environment.clone(),
            });
        }
        match kind {
            ProjectKind::Personal => Some(EnvironmentSpec::Personal),
            ProjectKind::Standard => match self.chosen_folder()? {
                StartFolder::Project => self.project_environment(),
                StartFolder::Worktree => {
                    if !matches!(&self.start.branches, Branches::Loaded(_)) {
                        return None;
                    }
                    // The commit resolved for the branch on screen, not the branch name.
                    let commit = self.start.setup.as_ref()?.commit.clone();
                    Some(EnvironmentSpec::Worktree {
                        base_branch: Some(commit),
                        branch: None,
                    })
                }
            },
        }
    }

    fn project_environment(&self) -> Option<EnvironmentSpec> {
        let Branches::Loaded(list) = &self.start.branches else {
            return None;
        };
        if self.switches(list) && self.switch_block().is_some() {
            return None;
        }
        match &self.start.pick {
            BranchPick::Current => Some(EnvironmentSpec::ProjectDefault),
            // A named branch stays a checkout even when the loaded list called it current.
            // HEAD may have moved since that read, and core treats a checkout of the live
            // branch as a no-op.
            BranchPick::Named(name) => Some(EnvironmentSpec::ProjectOn {
                branch: ProjectBranch::Checkout { name: name.clone() },
            }),
            BranchPick::NewFrom(base) => Some(EnvironmentSpec::ProjectOn {
                branch: ProjectBranch::New { base: base.clone() },
            }),
        }
    }

    fn switches(&self, list: &kg_domain::BranchList) -> bool {
        match &self.start.pick {
            BranchPick::Current => false,
            BranchPick::Named(name) => list.current.as_deref() != Some(name.as_str()),
            BranchPick::NewFrom(_) => true,
        }
    }

    pub(super) fn switch_block(&self) -> Option<String> {
        if self.chosen_folder() != Some(StartFolder::Project) {
            return None;
        }
        let (moving, blocked) = {
            let Branches::Loaded(list) = &self.start.branches else {
                return None;
            };
            (self.switches(list), list.checkout_block.clone())
        };
        moving
            .then(|| branch_move_block(blocked, self.start.busy.is_busy()))
            .flatten()
    }

    pub(in crate::kagan) fn refresh_busy(&mut self, cx: &mut Context<Self>) {
        self.start.busy_epoch = self.start.busy_epoch.wrapping_add(1);
        let epoch = self.start.busy_epoch;
        let Shown::Start(project) = self.screen.shown() else {
            self.start.busy = FolderUse::Free;
            return;
        };
        let project = project.clone();
        let Some(path) = project_path(&project, cx) else {
            self.start.busy = FolderUse::Free;
            return;
        };
        let snapshot = crate::HostClient::global(cx).snapshot(cx);
        let environments: HashMap<&EnvironmentId, &Path> = snapshot
            .environments
            .iter()
            .filter(|environment| environment.status != EnvironmentStatus::Destroyed)
            .map(|environment| (&environment.id, environment.path.as_path()))
            .collect();
        let paths: Vec<_> = snapshot
            .threads
            .iter()
            .filter(|thread| thread.project_id == project && thread.archived_at.is_none())
            .filter_map(|thread| thread.environment_id.as_ref())
            .filter_map(|id| environments.get(id).map(|path| (*path).to_path_buf()))
            .collect();
        let remote = kg_ui_shared::client::UiClient::is_remote(&crate::HostClient::global(cx));
        cx.spawn(async move |this, cx| {
            let busy = cx
                .background_spawn(async move {
                    if remote {
                        return paths.iter().any(|environment| environment == &path);
                    }
                    let folder = dunce::canonicalize(&path).unwrap_or(path);
                    paths.iter().any(|environment| {
                        dunce::canonicalize(environment).unwrap_or_else(|_| environment.clone())
                            == folder
                    })
                })
                .await;
            _ = this.update(cx, |this, cx| {
                if this.start.busy_epoch == epoch {
                    let next = FolderUse::of(busy);
                    if this.start.busy != next {
                        this.start.busy = next;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn base_rev(&self) -> Option<String> {
        let Branches::Loaded(list) = &self.start.branches else {
            return None;
        };
        match &self.start.pick {
            BranchPick::Named(name) | BranchPick::NewFrom(name) => Some(name.clone()),
            BranchPick::Current => base_of(list),
        }
    }

    pub(super) fn reload_setup(&mut self, cx: &mut Context<Self>) {
        self.start.setup_epoch = self.start.setup_epoch.wrapping_add(1);
        let epoch = self.start.setup_epoch;
        if self.chosen_folder() != Some(StartFolder::Worktree) {
            self.start.setup = None;
            self.start.setup_task = None;
            return;
        }
        let Shown::Start(project) = self.screen.shown() else {
            return;
        };
        let project = project.clone();
        let rev = self.base_rev();
        self.start.setup = None;
        self.start.setup_task = Some(cx.spawn(async move |this, cx| {
            let setup = match rev {
                Some(rev) => pinned_setup(project.clone(), rev, cx).await,
                None => None,
            };
            _ = this.update(cx, |this, cx| {
                if this.start.setup_epoch == epoch
                    && matches!(this.screen.shown(), Shown::Start(shown) if *shown == project)
                {
                    this.start.setup = setup;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn apply_pick(&mut self, pick: BranchPick, cx: &mut Context<Self>) {
        if self.start.starting {
            return;
        }
        self.start.pick = pick;
        self.start.panel = Panel::Closed;
        self.start.setup_failure = None;
        if self.chosen_folder() == Some(StartFolder::Worktree) {
            self.reload_setup(cx);
        }
        cx.notify();
    }

    pub(in crate::kagan) fn choose_folder(&mut self, folder: StartFolder, cx: &mut Context<Self>) {
        if !matches!(self.screen.shown(), Shown::Start(_)) || self.start.starting {
            return;
        }
        let offered = match (folder, &self.start.branches) {
            (StartFolder::Project, Branches::Loaded(_)) => true,
            (StartFolder::Worktree, Branches::Loaded(branches)) => branches.head.is_some(),
            (_, Branches::Loading | Branches::Failed(_)) => false,
        };
        if offered {
            let current = self.start.folder.unwrap_or(StartFolder::Worktree);
            self.start.folder = Some(folder);
            if current != folder {
                self.start.pick = BranchPick::Current;
                self.start.intent = ProjectIntent::Current;
                self.start.panel = Panel::Closed;
                self.start.setup_failure = None;
                if folder == StartFolder::Worktree {
                    self.reload_setup(cx);
                } else {
                    self.start.setup_epoch = self.start.setup_epoch.wrapping_add(1);
                    self.start.setup = None;
                    self.start.setup_task = None;
                }
            }
            cx.notify();
        }
    }

    pub(in crate::kagan) fn branch_menu_open(&self) -> bool {
        self.start.panel == Panel::Open
    }

    pub(in crate::kagan) fn close_branch_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.start.panel == Panel::Closed {
            return false;
        }
        self.start.panel = Panel::Closed;
        self.picker
            .update(cx, |picker, cx| picker.focus(window, cx));
        true
    }

    pub(in crate::kagan) fn use_project_folder(
        &mut self,
        _: &UseProjectFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_folder(StartFolder::Project, cx);
    }

    pub(in crate::kagan) fn use_worktree_folder(
        &mut self,
        _: &UseWorktreeFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_folder(StartFolder::Worktree, cx);
    }

    pub(in crate::kagan) fn use_terminal_link(
        &mut self,
        _: &UseTerminalLink,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start.link = Some(kg_domain::Link::Terminal);
        cx.notify();
    }

    pub(in crate::kagan) fn use_chat_link(
        &mut self,
        _: &UseChatLink,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start.link = Some(kg_domain::Link::Acp);
        cx.notify();
    }

    pub(in crate::kagan) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Shown::Start(project) = self.screen.shown() else {
            return;
        };
        let project_id = project.clone();
        if self.start.starting {
            return;
        }
        let program = match self.picker.read(cx).command(cx) {
            Ok(program) => program,
            Err(message) => {
                self.note = Some(message.into());
                cx.notify();
                return;
            }
        };
        let Some(kind) = project_kind(&project_id, cx) else {
            return;
        };
        let Some(environment) = self.start_environment(kind) else {
            return;
        };
        let link = self.start.link(&program, cx);
        let run = ThreadOp::Run(Box::new(Run {
            link,
            project_id,
            program,
            title: self
                .start
                .ask_title
                .clone()
                .or_else(|| self.start.title_text(cx)),
            environment,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }));
        self.start.setup_failure = None;
        self.start.starting = true;
        let task = crate::kagan::dispatch::send(Op::Thread(run), cx);
        let window = window.window_handle();
        self.start.run = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.start.starting = false;
                    if let Err(error) = &result
                        && error.to_string().contains(".kagan/setup")
                    {
                        this.start.setup_failure = Some(error.clone());
                        cx.notify();
                    } else {
                        let follow = match (&result, this.start.prompt.take()) {
                            (Ok(OpResult::Thread(thread)), Some(text)) => {
                                Some((thread.id.clone(), text))
                            }
                            _ => None,
                        };
                        // A chat holds the first message in its box, where the model, effort and
                        // mode chips are; a terminal gets it typed in and waits for Enter.
                        let seeds = follow.clone().filter(|_| link == kg_domain::Link::Acp);
                        if let Some((id, text)) = seeds {
                            crate::kagan::chat::seed(&id, text, cx);
                        }
                        this.finish(result, "start the thread", window, cx);
                        if let Some((id, text)) = follow
                            && link != kg_domain::Link::Acp
                        {
                            this.start.fork_follow = Some(cx.spawn(async move |this, cx| {
                                let pasted = follow_prompt(id.clone(), text.clone(), cx).await;
                                _ = this.update(cx, |this, cx| {
                                    if !pasted {
                                        this.prompt_notice = Some((id, text));
                                    }
                                    this.start.fork_follow = None;
                                    cx.notify();
                                });
                            }));
                        }
                    }
                });
            });
        }));
        cx.notify();
    }

    pub(in crate::kagan) fn toggle_custom_command(
        &mut self,
        _: &ToggleCustomCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker
            .update(cx, |picker, cx| picker.toggle_custom(window, cx));
    }

    pub(in crate::kagan) fn retry_programs(
        &mut self,
        _: &RetryPrograms,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker.update(cx, |picker, cx| {
            let project = picker.project();
            picker.load(project, window, cx);
        });
    }

    pub(in crate::kagan) fn pin_saved_program(
        &mut self,
        _: &PinSavedProgram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker
            .update(cx, |picker, cx| picker.pin_selected(window, cx));
    }

    pub(in crate::kagan) fn rename_saved_program(
        &mut self,
        _: &RenameSavedProgram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker
            .update(cx, |picker, cx| picker.rename_selected(window, cx));
    }

    pub(in crate::kagan) fn delete_saved_program(
        &mut self,
        action: &DeleteSavedProgram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = crate::kagan::person::PersonAction::from_action(action) {
            self.picker
                .update(cx, |picker, cx| picker.delete_selected(action, window, cx));
        }
    }

    pub(in crate::kagan) fn save_saved_program(
        &mut self,
        _: &SaveSavedProgram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker
            .update(cx, |picker, cx| picker.save_program(window, cx));
    }
}

pub(super) fn branch_move_block(git: Option<String>, busy: bool) -> Option<String> {
    git.or_else(|| busy.then(|| kg_domain::FOLDER_IN_USE.to_owned()))
}
