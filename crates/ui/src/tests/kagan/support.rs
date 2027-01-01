use crate::kagan::screen_read;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext as _, ElementId, Entity, InputEvent as _, TestAppContext};
use kg_core::Workspace;
use kg_domain::{
    EnvironmentSpec, Grid, InteractionOption, Op, OpError, OpResult, PluginOp, PreferenceOp,
    Project, ProjectId, ProjectKind, Run, ThreadId, ThreadOp, ThreadOptionValue, ThreadStatus,
    UI_PERSON_ONLY, UiOp, Visibility,
};

use crate::kagan::Kagan;

use super::shell;
use crate::terminal::TerminalView;

use super::paint::shows;

pub(crate) fn option_values(
    values: &[(&str, &str)],
    describe: impl Fn(&str, &str) -> Option<String>,
) -> Vec<ThreadOptionValue> {
    values
        .iter()
        .map(|(value, name)| ThreadOptionValue {
            value: (*value).into(),
            name: (*name).into(),
            description: describe(value, name),
        })
        .collect()
}

pub(in crate::tests) fn yes_option() -> InteractionOption {
    InteractionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
        role: None,
    }
}

pub(in crate::tests) fn decline_install() -> InteractionOption {
    InteractionOption {
        id: "decline".into(),
        label: "Cancel".into(),
        description: None,
        role: Some(kg_domain::OptionRole::Safe),
    }
}

pub(in crate::tests) fn ask_delete_plugin(
    cx: &mut TestAppContext,
) -> kg_core::RuntimeTask<Result<String, OpError>> {
    cx.update(|cx| {
        Workspace::ask_for_person(
            None,
            None,
            "Delete the plugin?".into(),
            vec![yes_option()],
            cx,
        )
    })
}

pub(in crate::tests) fn type_command_search(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    text: &str,
) {
    let state = cx
        .update(|cx| crate::kagan::commands::search(kagan.read(cx)))
        .expect("the command list is open");
    cx.update_window(window, |_, window, cx| {
        state.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            cx.emit(kg_kit::component::input::InputEvent::Change);
        });
    })
    .unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn dispatch_key(window: &mut gpui::Window, cx: &mut gpui::App, key: &str) {
    let keystroke = crate::keys::parse_key(key).unwrap();
    window.dispatch_event(
        gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }
        .to_platform_input(),
        cx,
    );
    window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
}

pub(in crate::tests) fn yes_no_options() -> Vec<InteractionOption> {
    vec![
        InteractionOption {
            id: "yes".into(),
            label: "Yes".into(),
            description: None,
            role: None,
        },
        InteractionOption {
            id: "no".into(),
            label: "No".into(),
            description: None,
            role: None,
        },
    ]
}

pub(in crate::tests) fn ask_yes_no(
    cx: &mut TestAppContext,
    id: &ThreadId,
    title: &str,
) -> kg_core::RuntimeTask<Result<OpResult, OpError>> {
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
                title: title.into(),
                options: yes_no_options(),
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    })
}

pub(in crate::tests) fn approvals_waiting(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| Workspace::global(cx).read(cx).approvals().count())
}

pub(in crate::tests) fn next_approval(cx: &mut TestAppContext) -> kg_domain::PendingInteractionId {
    cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval waiting")
            .id
            .clone()
    })
}

pub(in crate::tests) fn approval_answer(cx: &mut TestAppContext) -> String {
    format!("answer-{}-yes", next_approval(cx).0)
}

pub(in crate::tests) fn ui(cx: &mut TestAppContext, op: UiOp) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Ui(op), cx));
    cx.foreground_executor().block_test(task)
}

pub(in crate::tests) fn assert_person_only(result: &Result<OpResult, OpError>) {
    assert!(
        matches!(result, Err(OpError::Invalid(message)) if message == UI_PERSON_ONLY),
        "{result:?}"
    );
}

pub(in crate::tests) fn terminal_focused(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
) -> bool {
    cx.update_window(window, |_, window, cx| {
        screen_read::terminal_focused(kagan.read(cx), window, cx)
    })
    .unwrap()
}

pub(in crate::tests) fn draw_frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn bounds_found(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<(f32, f32, f32, f32)> {
    bounds_found_id(cx, window, &ElementId::Name(name.to_owned().into()))
}

pub(in crate::tests) fn bounds_found_id(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &ElementId,
) -> Option<(f32, f32, f32, f32)> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, id).map(|element| {
            let bounds = element.bounds;
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
    })
    .unwrap()
}

#[cfg(unix)]
pub(in crate::tests) fn hint_of_id(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &ElementId,
) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, id)
            .and_then(|element| element.hint.as_deref().map(str::to_owned))
    })
    .unwrap()
}

pub(in crate::tests) fn tab_until(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    limit: usize,
    mut done: impl FnMut(&mut TestAppContext, AnyWindowHandle) -> bool,
) -> bool {
    for _ in 0..limit {
        if done(cx, window) {
            return true;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    false
}

pub(in crate::tests) fn tab_to(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> bool {
    tab_until(cx, window, 40, |cx, window| {
        crate::tests::kagan::focused_of(cx, window, name) == Some(true)
    })
}

pub(in crate::tests) fn terminal_run(project_id: ProjectId, program: &str) -> Run {
    Run {
        link: kg_domain::Link::Terminal,
        project_id,
        program: program.into(),
        title: None,
        environment: EnvironmentSpec::Personal,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    }
}

pub(in crate::tests) fn run_thread(cx: &mut TestAppContext, run: Run) -> ThreadId {
    let task = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(Box::new(run))), cx));
    let OpResult::Thread(thread) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("thread");
    };
    cx.run_until_parked();
    thread.id
}

pub(in crate::tests) fn run_in_project(cx: &mut TestAppContext, project_id: ProjectId) -> ThreadId {
    run_thread(
        cx,
        Run {
            environment: EnvironmentSpec::ProjectDefault,
            ..terminal_run(project_id, shell())
        },
    )
}

pub(in crate::tests) fn acp_thread(
    id: ThreadId,
    title: &str,
    status: ThreadStatus,
) -> kg_domain::Thread {
    kg_domain::Thread {
        id,
        project_id: ProjectId("prj_kagan".into()),
        environment_id: None,
        title: title.into(),
        title_locked: false,
        provider: "opencode".into(),
        link: kg_domain::Link::Acp,
        status,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: kg_domain::ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: None,
        latest_attention_at: kg_domain::Timestamp(0),
        mark: kg_domain::ThreadMark::None,
        archived_at: None,
        created_at: kg_domain::Timestamp(0),
        updated_at: kg_domain::Timestamp(0),
    }
}

pub(in crate::tests) fn reveal_chat(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &ThreadId,
) {
    refresh_thread(cx, id);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
}

pub(in crate::tests) fn approve_next(cx: &mut TestAppContext) {
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    let approval = next_approval(cx);
    let answered = cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn approve_removal(
    cx: &mut TestAppContext,
    removal: kg_core::RuntimeTask<Result<OpResult, OpError>>,
) {
    approve_next(cx);
    cx.foreground_executor().block_test(removal).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn refresh_thread(cx: &mut TestAppContext, id: &ThreadId) {
    let read = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::SetPinned {
                id: id.clone(),
                pinned: false,
            }),
            cx,
        )
    });
    let _ = cx.foreground_executor().block_test(read);
}

pub(crate) fn with_sh(cx: &mut TestAppContext) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(
                std::path::Path::new(&path),
                std::path::Path::new("/bin/sh"),
            );
        });
    });
}

#[cfg(unix)]
pub(in crate::tests) fn use_environment(cx: &mut TestAppContext, bin: &Path, shell: &Path) {
    let (bin, shell) = (bin.to_path_buf(), shell.to_path_buf());
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &shell);
        });
    });
}

/// Writes fake ACP providers named `agents` under a new folder in `data` and points the workspace
/// at them. Each answers `--version` and otherwise stays up with stdout open, reading its input
/// until the test closes the pipes, so a thread outlives its first prompt.
#[cfg(unix)]
pub(in crate::tests) fn use_fake_providers(cx: &mut TestAppContext, data: &Path, agents: &[&str]) {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = data.join("fake-providers");
    std::fs::create_dir_all(&bin).unwrap();
    for agent in agents {
        let path = bin.join(agent);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"{agent} 1.0.0\"; exit 0; fi\nwhile IFS= read -r _; do :; done\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    use_environment(cx, &bin, Path::new("/bin/sh"));
}

thread_local! {
    static TEST_RUNTIME: std::cell::RefCell<Option<kg_core::Runtime>> =
        const { std::cell::RefCell::new(None) };
}

fn test_runtime() -> kg_core::Runtime {
    TEST_RUNTIME.with(|runtime| runtime.borrow().clone().expect("a test runtime"))
}

pub(crate) fn host_then(cx: &mut TestAppContext, install: impl FnOnce(&Path)) -> tempfile::TempDir {
    let data = app_then(cx, install);
    let workspace = cx.update(|cx| kg_core::Workspace::global(cx).handle());
    let host = cx.update(|cx| {
        let started = kg_plugins::init(workspace, test_runtime());
        cx.on_app_quit(|_| async {}).detach();
        started
    });
    cx.foreground_executor().block_test(host).unwrap();
    // The plugin host owns its own quit work; register it once the handle exists.
    let handle = cx.update(|cx| kg_plugins::PluginHost::try_global(cx));
    if let Some(handle) = handle {
        cx.update(|cx| {
            cx.on_app_quit(move |_| {
                let handle = handle.clone();
                async move {
                    handle.quit().await;
                }
            })
            .detach();
        });
    }
    data
}

pub(in crate::tests) fn open_workspace(cx: &mut TestAppContext, data: &Path) {
    let background = cx.background_executor.clone();
    let ordered = cx.foreground_executor.to_send();
    let runtime = kg_core::test_runtime!(gpui, background, ordered);
    TEST_RUNTIME.with(|slot| *slot.borrow_mut() = Some(runtime.clone()));
    let opened = kg_core::open_test_workspace(
        data.to_path_buf(),
        std::env::current_exe().unwrap(),
        None,
        runtime,
        |_| {},
    );
    let workspace = cx.foreground_executor().block_test(opened).unwrap();
    cx.update(|cx| crate::HostClient::install_in_process(cx, workspace.handle()));
    crate::HostClient::arm_event_pump(cx);
}

/// The workspace, kit and theme alone, for a test that needs a theme but mounts no window.
pub(crate) fn theme_only(cx: &mut TestAppContext) -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    open_workspace(cx, data.path());
    cx.update(|cx| {
        kg_kit::init(cx);
        crate::theme::init_in(data.path().join("themes"), cx);
    });
    data
}

/// The workspace and app, as `host_then` builds them, but with no plugin host.
pub(in crate::tests) fn app_then(
    cx: &mut TestAppContext,
    install: impl FnOnce(&Path),
) -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    seed(data.path());
    install(data.path());
    // A terminal's reader and exit threads wake the workspace from outside the test thread.
    cx.executor().allow_parking();
    open_workspace(cx, data.path());
    cx.update(|cx| {
        kg_kit::init(cx);
        crate::init(cx);
    });
    data
}

pub(in crate::tests) fn git(path: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args([
            "-c",
            "user.name=Kagan",
            "-c",
            "user.email=kagan@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(in crate::tests) fn pending(
    cx: &mut TestAppContext,
    id: &ThreadId,
) -> Vec<kg_domain::PendingInteraction> {
    let task = cx.update(|cx| {
        Workspace::dispatch(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
    });
    let OpResult::Interactions(list) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("interactions");
    };
    list
}

pub(crate) fn open(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    open_then(cx, |_| {})
}

/// The same app, with `keys` run after the kit's own keys and before the window's, as a library's
/// bindings arrive.
pub(crate) fn open_then(
    cx: &mut TestAppContext,
    keys: impl FnOnce(&mut gpui::App),
) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let data = setup_then(cx, true, keys);
    let task = cx.update(crate::kagan::open);
    let kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    (kagan, window, data)
}

/// A window on a data folder with no project, thread or setting yet: a fresh install.
pub(crate) fn open_empty(
    cx: &mut TestAppContext,
) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let data = setup_with(cx, false);
    let task = cx.update(crate::kagan::open);
    let kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    (kagan, window, data)
}

pub(in crate::tests) fn reopen(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle) {
    cx.run_until_parked();
    let task = cx.update(crate::kagan::open);
    let kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    (kagan, window)
}

pub(in crate::tests) fn setup(cx: &mut TestAppContext) -> tempfile::TempDir {
    setup_with(cx, true)
}

pub(in crate::tests) fn setup_with(cx: &mut TestAppContext, seeded: bool) -> tempfile::TempDir {
    setup_then(cx, seeded, |_| {})
}

pub(in crate::tests) fn setup_then(
    cx: &mut TestAppContext,
    seeded: bool,
    keys: impl FnOnce(&mut gpui::App),
) -> tempfile::TempDir {
    cx.executor().allow_parking();
    let data = tempfile::tempdir().unwrap();
    if seeded {
        seed(data.path());
    }
    // A terminal's reader and exit threads wake the workspace from outside the test thread.
    cx.executor().allow_parking();
    open_workspace(cx, data.path());
    // No test finds a program in the machine's own install folders.
    let no_home = data.path().join("no-home");
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_home(&no_home);
        });
    });
    cx.update(|cx| {
        kg_kit::init(cx);
        keys(cx);
        crate::init(cx);
    });
    data
}

pub(in crate::tests) fn seed(dir: &Path) {
    let store = kg_store::Store::open(dir.join("kagan.sqlite3")).unwrap();
    store
        .put_project(&Project {
            id: ProjectId("prj_kagan".into()),
            kind: ProjectKind::Personal,
            name: "Kagan project".into(),
            path: dir.to_path_buf(),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .unwrap();
}

pub(crate) fn run_shell(cx: &mut TestAppContext) -> ThreadId {
    run_program(cx, shell())
}

// The command-list door to a new plugin, which the sidebar no longer carries a `+` for.
pub(crate) fn start_plugin(cx: &mut TestAppContext) {
    let start = cx.update(|cx| Workspace::dispatch(Op::Plugin(PluginOp::Start), cx));
    cx.foreground_executor().block_test(start).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn run_program(cx: &mut TestAppContext, program: &str) -> ThreadId {
    run_thread(cx, terminal_run(ProjectId("prj_kagan".into()), program))
}

thread_local! {
    static NEXT_IDLE_THREAD: Cell<u64> = const { Cell::new(0) };
}

fn idle_thread_record(id: ThreadId, index: u64) -> kg_domain::Thread {
    let mut thread = acp_thread(id, &format!("Idle {index}"), ThreadStatus::Idle);
    thread.provider = "sh".into();
    thread.link = kg_domain::Link::Terminal;
    thread.created_at = kg_domain::Timestamp(1 + i64::try_from(index).expect("a small count"));
    thread.updated_at = thread.created_at;
    thread.latest_attention_at = thread.created_at;
    thread
}

/// Seeds idle threads straight into the store: no program is forked and no screen is kept.
pub(crate) fn seed_idle_threads(cx: &mut TestAppContext, count: usize) -> Vec<ThreadId> {
    let first = NEXT_IDLE_THREAD.with(|next| {
        let start = next.get();
        next.set(start + u64::try_from(count).expect("a small count"));
        start
    });
    let dir = cx
        .update(|cx| crate::HostClient::global(cx).data_dir(cx))
        .expect("an open workspace has a data dir");
    let store = kg_store::Store::open(dir.join("kagan.sqlite3")).unwrap();
    let ids: Vec<_> = (0..count)
        .map(|offset| {
            let index = first + u64::try_from(offset).expect("a small count");
            let id = ThreadId(format!("thr_idle_{index}"));
            store
                .put_thread(&idle_thread_record(id.clone(), index))
                .unwrap();
            id
        })
        .collect();
    drop(store);
    if let Some(first) = ids.first() {
        refresh_thread(cx, first);
        cx.run_until_parked();
    }
    ids
}

pub(crate) fn seed_idle_thread(cx: &mut TestAppContext) -> ThreadId {
    seed_idle_threads(cx, 1).pop().expect("one idle thread")
}

/// A thread run under `parent`, shown in the sidebar under it.
pub(in crate::tests) fn run_child(cx: &mut TestAppContext, parent: &ThreadId) -> ThreadId {
    run_child_with(cx, parent, Visibility::Visible)
}

/// A thread run under `parent` that the sidebar never draws, as `kg thread run --visibility hidden`.
pub(in crate::tests) fn run_hidden_child(cx: &mut TestAppContext, parent: &ThreadId) -> ThreadId {
    run_child_with(cx, parent, Visibility::Hidden)
}

fn run_child_with(cx: &mut TestAppContext, parent: &ThreadId, visibility: Visibility) -> ThreadId {
    run_thread(
        cx,
        Run {
            visibility: Some(visibility),
            parent_thread_id: Some(parent.clone()),
            ..terminal_run(ProjectId("prj_kagan".into()), shell())
        },
    )
}

pub(in crate::tests) fn input(id: &ThreadId, text: &str) -> Op {
    Op::Thread(ThreadOp::Input {
        id: id.clone(),
        text: text.into(),
        terminal: None,
        attachments: Vec::new(),
    })
}

/// Writes one preference through the same Op `kg preference set` runs.
pub(in crate::tests) fn set_preference(
    cx: &mut TestAppContext,
    key: &str,
    value: serde_json::Value,
) {
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Preference(PreferenceOp::Set {
                key: key.into(),
                value,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn click_within(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
    within: &str,
) {
    cx.update_window(window, |_, window, cx| {
        let id = ElementId::Name(name.to_owned().into());
        let scope = ElementId::Name(within.to_owned().into());
        crate::ui_dispatch::click_within(window, &id, Some(&scope), cx)
            .unwrap_or_else(|error| panic!("{name} in {within}: {error}"));
    })
    .unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn click(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) {
    cx.update_window(window, |_, window, cx| {
        let id = ElementId::Name(name.to_owned().into());
        crate::ui_dispatch::click(window, &id, cx)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    })
    .unwrap();
    cx.run_until_parked();
}

/// Opens Settings from the bottom utility rail.
pub(in crate::tests) fn open_settings(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "settings-door");
}

/// Opens Settings → Plugins from the Plugins shelf.
pub(in crate::tests) fn open_manage_plugins(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "plugins-door");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
    click(cx, window, "plugins-manage");
}

/// Opens the drawer's add-panel menu from the dedicated `+` control.
pub(in crate::tests) fn open_panel_menu(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "right-tab-add");
}

/// Opens the shown thread's right panel when it is closed, the way its toggle does for that thread.
/// A panel the app drew over the center for a question becomes the column at a width that fits.
pub(in crate::tests) fn show_panels(cx: &mut TestAppContext, window: AnyWindowHandle) {
    if shows(cx, window, "right-sidebar") {
        return;
    }
    if shows(cx, window, "right-overlay-panel") {
        click(cx, window, "right-sidebar-toggle");
        assert!(
            shows(cx, window, "right-sidebar"),
            "the overlay becomes the column"
        );
        return;
    }
    cx.simulate_keystrokes(window, &super::chord("ToggleRightSidebar"));
    cx.run_until_parked();
}

/// Counts how often the view asks to be drawn. Keep the subscription alive as long as the count.
pub(in crate::tests) fn count_repaints(
    cx: &mut TestAppContext,
    view: &Entity<TerminalView>,
) -> (Rc<Cell<usize>>, gpui::Subscription) {
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    let subscription = cx.update(|cx| cx.observe(view, move |_, _| seen.set(seen.get() + 1)));
    (count, subscription)
}

pub(in crate::tests) fn host_grid(cx: &mut TestAppContext, id: &ThreadId) -> std::sync::Arc<Grid> {
    cx.update(|cx| Workspace::global(cx).read(cx).grid(id, None))
        .expect("the host holds a screen")
}

pub(in crate::tests) fn grid_text(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> String {
    let grid = cx.update(|cx| screen_read::terminal_grid(kagan.read(cx), cx));
    grid.map_or_else(String::new, |grid| screen_text(&grid))
}

// The screen as the program printed it: a row the terminal wrapped continues on the next row
// with no break, so a word split by the wrap still reads as one word.
pub(in crate::tests) fn screen_text(grid: &Grid) -> String {
    let mut text = String::new();
    for (index, line) in grid.lines.iter().enumerate() {
        text.extend(line.iter().map(|cell| cell.c));
        if !grid.wrapped.get(index).copied().unwrap_or(false) {
            text.push('\n');
        }
    }
    text
}

pub(in crate::tests) fn thread_record(cx: &mut TestAppContext, id: &ThreadId) -> kg_domain::Thread {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Get { id: id.clone() }), cx));
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::Thread(thread) => thread,
        other => panic!("{other:?}"),
    }
}

pub(in crate::tests) fn thread_status(cx: &mut TestAppContext, id: &ThreadId) -> ThreadStatus {
    thread_record(cx, id).status
}

/// Stops as soon as the open surface's plugin starts loading, before the load settles the open.
pub(in crate::tests) fn wait_for_plugin_loading(cx: &mut TestAppContext, plugin: &str) {
    let id = kg_domain::PluginId(plugin.into());
    wait_or_report(
        cx,
        Duration::from_secs(5),
        Duration::ZERO,
        |cx| {
            kg_plugins::PluginHost::try_global(cx).is_some_and(|host| host.read(cx).is_loading(&id))
        },
        |_| format!("{plugin} never started loading its pending surface"),
    );
}

#[track_caller]
pub(crate) fn wait_until(cx: &mut TestAppContext, done: impl FnMut(&mut TestAppContext) -> bool) {
    wait_or_report(cx, WAIT_LIMIT, STEP, done, |_| String::new());
}

#[cfg(unix)]
#[track_caller]
pub(crate) fn wait_until_stepping(
    cx: &mut TestAppContext,
    advance: Duration,
    done: impl FnMut(&mut TestAppContext) -> bool,
) {
    wait_or_report(cx, WAIT_LIMIT, advance, done, |_| String::new());
}

// A wait for an app event whose timeout prints `report`, such as the marks it saw.
#[track_caller]
pub(in crate::tests) fn wait_until_reporting(
    cx: &mut TestAppContext,
    done: impl FnMut(&mut TestAppContext) -> bool,
    report: impl FnOnce(&mut TestAppContext) -> String,
) {
    wait_or_report(cx, WAIT_LIMIT, STEP, done, report);
}

// A wait on the terminal grid. A timeout prints the grid rows, their lengths, and whether each row
// wraps, so a failure shows where the text went.
#[track_caller]
pub(in crate::tests) fn wait_for_screen(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    done: impl FnMut(&mut TestAppContext) -> bool,
) {
    wait_or_report(cx, WAIT_LIMIT, STEP, done, |cx| grid_report(cx, kagan));
}

// A wait for output a program prints in real time, which the test clock cannot speed up. A timeout
// prints the grid.
#[track_caller]
pub(in crate::tests) fn wait_for_output(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    done: impl FnMut(&mut TestAppContext) -> bool,
) {
    wait_or_report(cx, OUTPUT_LIMIT, STEP, done, |cx| grid_report(cx, kagan));
}

// A wait ends when its event happens, never when the clock says so: a loaded machine runs the same
// test as an idle one. STEP is one app tick, and the test clock advances 50 ms per poll, so a timer
// a test waits on fires within a few polls. POLL is real time only for what happens outside the app
// (a program's output, another thread's write), which the app's clock cannot move.
const STEP: Duration = Duration::from_millis(50);
const POLL: Duration = Duration::from_millis(20);
// A safety net, not a speed limit: a wait that has run this long with no event found the app
// stuck, not slow. nextest flags a test slow at the same minute and terminates it at 120 s.
const WAIT_LIMIT: Duration = Duration::from_secs(60);
// A program's output arrives in real time the app's clock cannot move, so it keeps the pty wait's
// old budget: the first program of a test can take over a minute on a loaded machine.
const OUTPUT_LIMIT: Duration = Duration::from_secs(120);

#[track_caller]
fn wait_or_report(
    cx: &mut TestAppContext,
    limit: Duration,
    advance: Duration,
    mut done: impl FnMut(&mut TestAppContext) -> bool,
    report: impl FnOnce(&mut TestAppContext) -> String,
) {
    let waited = std::panic::Location::caller();
    let deadline = Instant::now() + limit;
    loop {
        if advance.is_zero() {
            let _ = cx.executor().tick();
        } else {
            cx.executor().advance_clock(advance);
            cx.run_until_parked();
        }
        if done(cx) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out at {waited}: no event in {limit:?}\n{}",
            report(cx)
        );
        std::thread::sleep(POLL);
    }
}

fn grid_report(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> String {
    let grid = cx.update(|cx| screen_read::terminal_grid(kagan.read(cx), cx));
    grid.map_or_else(String::new, |grid| {
        let cols = grid.lines.first().map_or(0, Vec::len);
        let rows = grid
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let text: String = line.iter().map(|cell| cell.c).collect();
                let wrapped = grid.wrapped.get(index).copied().unwrap_or(false);
                format!(
                    "[{index} len={} wrapped={wrapped}] {text:?}",
                    text.chars().count()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!("cols={cols} rows={}\n{rows}", grid.lines.len())
    })
}

pub(in crate::tests) fn scroll_to_end(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name(id.into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-10_000.))),
            cx,
        )
        .unwrap();
    })
    .unwrap();
    cx.run_until_parked();
}

// In a short window the controls below the fields sit below the fold, so a person scrolls the form to
// its end; the delta is far past any form's height so the scroll always reaches the bottom.
pub(in crate::tests) fn scroll_form_to_end(cx: &mut TestAppContext, window: AnyWindowHandle) {
    scroll_to_end(cx, window, "start-fields");
}

// A form taller than the window: the top of the page, where its heading and sentence are.
pub(in crate::tests) fn scroll_form_to_start(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("start-fields".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(10_000.))),
            cx,
        )
        .unwrap();
    })
    .unwrap();
    cx.run_until_parked();
}

// One wheel scroll over the transcript: a positive delta scrolls up, towards the older rows.
pub(in crate::tests) fn scroll_transcript(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    by: f32,
) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("chat-transcript".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(by))),
            cx,
        )
        .expect("the transcript scrolls");
    })
    .unwrap();
}

// The form's door opens the controls it holds: the sentence's own door, whether the fold holds
// only `Run as` or the folder's controls too.
pub(in crate::tests) fn open_change(cx: &mut TestAppContext, window: AnyWindowHandle) {
    if !shows(cx, window, "run-as-segments") && !shows(cx, window, "folder-segments") {
        scroll_form_to_end(cx, window);
        click(cx, window, "start-change");
    }
}

// The form's rest is folded: the door opens the controls the one sentence stands for.
pub(in crate::tests) fn open_fold(cx: &mut TestAppContext, window: AnyWindowHandle) {
    if !shows(cx, window, "folder-segments") {
        open_change(cx, window);
        wait_until(cx, |cx| shows(cx, window, "folder-segments"));
    }
}

pub(in crate::tests) fn reload_keymap(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let workspace = Workspace::global(cx).handle();
        crate::keymap::reload(&workspace).unwrap();
    });
    cx.run_until_parked();
}

/// Simulates the workspace change event a file edit or focus refresh delivers.
pub(crate) fn refresh_open(cx: &mut TestAppContext) {
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(kg_core::WorkspaceEvent::Changed);
        });
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
}

pub(in crate::tests) fn tabs_stay_in_command_lists<T: Clone + PartialEq + std::fmt::Debug>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    hidden: impl Fn(&Kagan, &gpui::App) -> T,
    what: &str,
) {
    let before = cx.update(|cx| hidden(kagan.read(cx), cx));
    let still = |cx: &mut TestAppContext| cx.update(|cx| hidden(kagan.read(cx), cx)) == before;
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenCommandList"));
    cx.run_until_parked();
    crate::tests::kagan::wait_until(cx, |cx| {
        crate::tests::kagan::shows(cx, window, "command-list")
    });
    assert_eq!(
        crate::tests::kagan::focused_name(cx, window).as_deref(),
        Some("command-search")
    );
    crate::tests::kagan::press_key(cx, window, "shift-tab");
    assert!(
        still(cx),
        "Shift+Tab on the command list moved the hidden {what}"
    );
    crate::tests::kagan::press_key(cx, window, "tab");
    assert_eq!(
        crate::tests::kagan::focused_name(cx, window).as_deref(),
        Some("command-search")
    );
    assert!(still(cx), "Tab on the command list moved the hidden {what}");

    crate::tests::kagan::press_key(cx, window, "escape");
    crate::tests::kagan::wait_until(cx, |cx| {
        !crate::tests::kagan::shows(cx, window, "command-list")
    });
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSavedPrompts"));
    cx.run_until_parked();
    crate::tests::kagan::wait_until(cx, |cx| {
        crate::tests::kagan::shows(cx, window, "command-list")
    });
    assert_eq!(
        crate::tests::kagan::focused_name(cx, window).as_deref(),
        Some("command-search")
    );
    crate::tests::kagan::press_key(cx, window, "tab");
    assert_eq!(
        crate::tests::kagan::focused_name(cx, window).as_deref(),
        Some("saved-prompt-new"),
        "Tab did not move inside the saved prompts"
    );
    assert!(
        still(cx),
        "Tab on the saved prompts moved the hidden {what}"
    );
    crate::tests::kagan::press_key(cx, window, "shift-tab");
    assert_eq!(
        crate::tests::kagan::focused_name(cx, window).as_deref(),
        Some("command-search")
    );
    assert!(
        still(cx),
        "Shift+Tab on the saved prompts moved the hidden {what}"
    );
}
