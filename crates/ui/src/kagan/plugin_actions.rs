pub(super) mod state;
use crate::kagan::plugin_actions::state::{
    AddIndex, CheckPluginUpdates, InstallPlugin, Plugins, ReloadPlugin, RemovePlugin,
    SearchIndexes, ShowPluginLogs, ToggleInstallForm, TogglePluginDetails, TogglePluginEnabled,
    UpdateAllPlugins, UpdatePlugin, Updates,
};
use std::path::Path;

use gpui::{AppContext as _, Context, KeyBinding, PathPromptOptions, Task, Window};
use kg_domain::{Op, OpError, OpResult, PluginId, PluginOp, is_git_source};
use kg_kit::component::input::{InputEvent, InputState};
use kg_plugins::PluginHost;

use super::Kagan;
use crate::kagan::controls::picked_path;
use gpui::{Action, InteractiveElement};

const LOG_LINES: usize = 8;
const MANIFEST: &str = "kagan.json";

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("enter", TogglePluginDetails, Some("PluginRow")),
        KeyBinding::new("space", TogglePluginEnabled, Some("PluginRow")),
        KeyBinding::new("u", UpdatePlugin, Some("PluginUpdate")),
        KeyBinding::new("r", ReloadPlugin, Some("PluginRow")),
        KeyBinding::new("l", ShowPluginLogs, Some("PluginRow")),
        KeyBinding::new("x", RemovePlugin, Some("PluginRow")),
        KeyBinding::new("enter", InstallPlugin, Some("PluginInstall")),
        KeyBinding::new("enter", AddIndex, Some("PluginIndex")),
        KeyBinding::new("enter", SearchIndexes, Some("PluginSearch")),
    ]
}

impl Plugins {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Kagan>) -> Self {
        let index =
            cx.new(|cx| InputState::new(window, cx).placeholder("git:<url>@<ref> or a folder"));
        let index_watch = cx.subscribe(&index, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.plugins.index_error = None;
                cx.notify();
            }
        });
        let source =
            cx.new(|cx| InputState::new(window, cx).placeholder("Folder path or git:<url>@<ref>"));
        let source_watch = cx.subscribe(&source, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            updates: None,
            note: None,
            busy: false,
            source,
            form: false,
            expanded: None,
            logs: None,
            focus: None,
            index,
            index_error: None,
            query: cx.new(|cx| InputState::new(window, cx).placeholder("Plugin name or words")),
            found: None,
            load: Task::ready(()),
            ops: Vec::new(),
            _index_watch: index_watch,
            _source_watch: source_watch,
        }
    }
}

// A chosen folder that cannot hold a plugin says so before any op runs, in words a person reads.
fn folder_problem(source: &str) -> Option<String> {
    if is_git_source(source) {
        return None;
    }
    let path = Path::new(source);
    if !path.is_dir() {
        return Some(format!(
            "There is no folder at {source}. Choose the plugin's folder and try again."
        ));
    }
    (!path.join(MANIFEST).is_file()).then(|| {
        format!("There is no {MANIFEST} in {source}. Choose the plugin's folder and try again.")
    })
}

// A plugin's own complaint names what in the folder is wrong, and a git source keeps git's. Any
// other failure came from the system, so it says what to try instead of repeating an OS sentence
// at the top of the window.
fn install_failure(source: &str, error: &OpError) -> String {
    match error {
        OpError::Invalid(why) => format!("Could not install the plugin from {source}: {why}"),
        OpError::Failed(why) if is_git_source(source) => {
            format!("Could not install the plugin from {source}: {why}")
        }
        _ => format!("Could not install the plugin from {source}. Check the source and try again."),
    }
}

impl Kagan {
    pub(super) fn refresh_plugins(&mut self, cx: &mut Context<Self>) {
        let window = self.window;
        self.plugins.load = cx.spawn(async move |this, cx| {
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.sync_slots(window, cx);
                    cx.notify();
                });
            });
        });
    }

    pub(super) fn plugin_op(
        &mut self,
        op: PluginOp,
        attempt: &'static str,
        done: impl FnOnce(&mut Self, &Result<OpResult, OpError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = crate::kagan::dispatch::send(Op::Plugin(op), cx);
        self.plugin_op_task(task, attempt, done, cx);
    }

    pub(super) fn plugin_op_person_only(
        &mut self,
        op: PluginOp,
        action: &crate::kagan::PersonAction,
        attempt: &'static str,
        done: impl FnOnce(&mut Self, &Result<OpResult, OpError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = crate::kagan::dispatch::send_person_only(Op::Plugin(op), action, cx);
        self.plugin_op_task(task, attempt, done, cx);
    }

    fn plugin_op_task(
        &mut self,
        task: Task<Result<OpResult, OpError>>,
        attempt: &'static str,
        done: impl FnOnce(&mut Self, &Result<OpResult, OpError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.after_plugin_op(
            task,
            move |this, result, cx| {
                done(this, &result, cx);
                if let Err(error) = result {
                    this.note = Some(format!("Could not {attempt}: {error}").into());
                }
            },
            cx,
        );
    }

    pub(super) fn run_plugin_op(
        &mut self,
        op: PluginOp,
        finish: impl FnOnce(&mut Self, Result<OpResult, OpError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = crate::kagan::dispatch::send(Op::Plugin(op), cx);
        self.after_plugin_op(task, finish, cx);
    }

    pub(super) fn run_plugin_op_person_only(
        &mut self,
        op: PluginOp,
        action: &crate::kagan::PersonAction,
        finish: impl FnOnce(&mut Self, Result<OpResult, OpError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = crate::kagan::dispatch::send_person_only(Op::Plugin(op), action, cx);
        self.after_plugin_op(task, finish, cx);
    }

    fn after_plugin_op(
        &mut self,
        task: Task<Result<OpResult, OpError>>,
        finish: impl FnOnce(&mut Self, Result<OpResult, OpError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        // A failure belongs to the attempt that caused it, so the next attempt starts clean.
        self.note = None;
        let running = cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                finish(this, result, cx);
                this.refresh_plugins(cx);
                cx.notify();
            });
        });
        self.plugins.ops.retain(|task| !task.is_ready());
        self.plugins.ops.push(running);
    }

    pub(super) fn install_plugin(
        &mut self,
        action: &crate::kagan::PersonAction,
        cx: &mut Context<Self>,
    ) {
        let source = self.plugins.source.read(cx).value().trim().to_owned();
        if source.is_empty() {
            self.note = Some("Choose a plugin folder or git address first.".into());
            cx.notify();
            return;
        }
        self.install_source(source, None, action, cx);
    }

    pub(super) fn install_source(
        &mut self,
        source: String,
        plugin: Option<String>,
        action: &crate::kagan::PersonAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(note) = folder_problem(&source) {
            self.note = Some(note.into());
            cx.notify();
            return;
        }
        let op = PluginOp::Install {
            source: source.clone(),
            plugin,
            thread_id: None,
        };
        let before: Vec<_> = PluginHost::try_global(cx).map_or_default(|host| {
            host.read(cx)
                .status()
                .into_iter()
                .map(|status| status.id)
                .collect()
        });
        self.run_plugin_op_person_only(
            op,
            action,
            move |this, result, cx| {
                if let Err(error) = result {
                    this.note = Some(install_failure(&source, &error).into());
                    return;
                }
                this.plugins.form = false;
                this.reconcile_setup_guide(cx);
                let id = PluginHost::try_global(cx).and_then(|host| {
                    host.read(cx)
                        .status()
                        .into_iter()
                        .find(|status| !before.contains(&status.id))
                        .map(|status| status.id)
                });
                this.plugins.focus = id;
                let window = this.window;
                let source = this.plugins.source.clone();
                cx.spawn(async move |_, cx| {
                    _ = cx.update_window(window, |_, window, cx| {
                        source.update(cx, |state, cx| state.set_value(String::new(), window, cx));
                    });
                })
                .detach();
            },
            cx,
        );
    }

    pub(super) fn choose_plugin_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        let window = self.window;
        let source = self.plugins.source.clone();
        cx.spawn(async move |_, cx| {
            if let Some(path) = picked_path(picked).await {
                _ = cx.update_window(window, |_, window, cx| {
                    source.update(cx, |state, cx| {
                        state.set_value(path.to_string_lossy().into_owned(), window, cx);
                    });
                });
            }
        })
        .detach();
    }

    pub(super) fn toggle_form(&mut self, cx: &mut Context<Self>) {
        self.plugins.form = !self.plugins.form;
        cx.notify();
    }

    pub(super) fn toggle_form_action(
        &mut self,
        _: &ToggleInstallForm,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_form(cx);
    }

    pub(super) fn check_updates_action(
        &mut self,
        _: &CheckPluginUpdates,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_updates(true, cx);
    }

    fn check_updates(&mut self, clear_note: bool, cx: &mut Context<Self>) {
        if self.plugins.busy {
            return;
        }
        self.plugins.busy = true;
        self.plugin_op(
            PluginOp::Outdated,
            "check for updates",
            move |this, result, _| {
                this.plugins.busy = false;
                if let Ok(OpResult::Outdated { plugins, failed }) = result {
                    if clear_note {
                        this.plugins.note = None;
                    }
                    this.plugins.updates = Some(Updates {
                        plugins: plugins.clone(),
                        failed: failed.clone(),
                    });
                }
            },
            cx,
        );
    }

    pub(super) fn update_all_action(
        &mut self,
        _: &UpdateAllPlugins,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugins.busy {
            return;
        }
        self.plugins.busy = true;
        self.plugin_op(
            PluginOp::Update {
                target: kg_domain::UpdateTarget::All,
                thread_id: None,
            },
            "update the plugins",
            |this, result, cx| {
                this.plugins.busy = false;
                match result {
                    Ok(OpResult::Updated {
                        updated,
                        failed,
                        needs_approval,
                    }) => {
                        this.plugins.note = Some(super::settings::update_outcome(
                            updated,
                            failed,
                            needs_approval,
                        ));
                    }
                    Err(error) => this.plugins.note = Some(error.to_string()),
                    Ok(_) => {}
                }
                this.plugins.updates = None;
                this.check_updates(false, cx);
            },
            cx,
        );
    }

    pub(super) fn toggle_details(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        if self.plugins.expanded.as_ref() == Some(id) {
            self.plugins.expanded = None;
        } else {
            self.plugins.expanded = Some(id.clone());
            self.plugins.logs = None;
        }
        cx.notify();
    }

    pub(super) fn open_plugin_logs(
        &mut self,
        id: &PluginId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.manage_plugins(window, cx);
        self.show_plugin_logs(id, cx);
    }

    pub(super) fn toggle_plugin_enabled(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        let on = PluginHost::try_global(cx).is_some_and(|host| {
            host.read(cx)
                .status()
                .iter()
                .any(|status| &status.id == id && status.enabled)
        });
        let op = if on {
            PluginOp::Disable { id: id.clone() }
        } else {
            PluginOp::Enable { id: id.clone() }
        };
        self.plugin_op(op, "change the plugin", |_, _, _| {}, cx);
    }

    pub(super) fn show_plugin_logs(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        self.plugins.expanded = Some(id.clone());
        self.plugins.logs = None;
        self.show_logs(id, cx);
    }

    pub(super) fn show_logs(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        let op = PluginOp::Logs {
            id: id.clone(),
            follow: false,
            after: None,
        };
        let id = id.clone();
        self.plugin_op(
            op,
            "read the logs",
            move |this, result, _| {
                if let Ok(OpResult::Logs { text, .. }) = result {
                    let mut lines: Vec<&str> = text.lines().rev().take(LOG_LINES).collect();
                    lines.reverse();
                    this.plugins.logs = Some((id, lines.join("\n")));
                }
            },
            cx,
        );
    }
}

pub(super) fn answer<A: Action, E: InteractiveElement>(
    row: E,
    id: &PluginId,
    cx: &mut Context<Kagan>,
    run: fn(&mut Kagan, &PluginId, &mut Context<Kagan>),
) -> E {
    let id = id.clone();
    row.on_action(cx.listener(move |this, _: &A, _, cx| run(this, &id, cx)))
}
