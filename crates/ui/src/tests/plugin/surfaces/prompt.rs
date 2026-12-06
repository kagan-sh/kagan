#[cfg(unix)]
use std::path::Path;

use gpui_kit::{AppContext as _, TestAppContext};

use kg_core::Workspace;
use kg_domain::{Op, PluginOp};

use super::{height_of, narrow, run, wide, width_of};
use crate::tests::kagan::{click, focused_of, label, open, press_key, set_program, shell};
#[cfg(unix)]
use crate::tests::kagan::{grid_text, thread_record};
use crate::tests::kagan::{shows, value_of, wait_until};

// The ask with its program list loaded, which is when Build plugin can start anything.
#[cfg(unix)]
fn ready(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) -> bool {
    shows(cx, window, "plugin-ask") && shows(cx, window, "program-list")
}

// Start is off until the ask's project has a program and its setup is read, which a machine with
// no agent installed never gives; the test names its own program so it runs anywhere.
fn start_is_on(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) {
    wait_until(cx, |cx| {
        crate::tests::kagan::disabled(cx, window, "start") == Some(false)
    });
}

fn thread_count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| Workspace::global(cx).read(cx).thread_records(cx).len())
}

#[gpui_kit::test]
fn the_start_op_opens_the_ask(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    run(cx, Op::Plugin(PluginOp::Start)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    assert_eq!(focused_of(cx, window, "plugin-ask"), Some(true));
}

#[gpui_kit::test]
fn new_plugin_opens_the_ask_and_starts_nothing(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    assert_eq!(focused_of(cx, window, "plugin-ask"), Some(true));
    assert_eq!(label(cx, window, "start-prompt"), "New plugin in Personal");
    assert_eq!(label(cx, window, "start"), "Build plugin");
    // A program of the test's own, so Start is on where no agent is installed.
    set_program(cx, window, &kagan, "kagan-test-agent");
    start_is_on(cx, window);
    assert!(!shows(cx, window, "plugin-ask-note"));
    assert_eq!(thread_count(cx), 0);
}

#[gpui_kit::test]
fn build_plugin_says_what_to_type_and_starts_nothing(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    // A machine with no agent installed, as a CI runner is: with an empty catalog, Start can
    // only stay on after the second `+` if the ask keeps the program this test names.
    let bin = data.path().join("no-programs");
    std::fs::create_dir_all(&bin).unwrap();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, std::path::Path::new(shell()));
        });
    });
    click(cx, window, "plugins-add");
    // A program of the test's own, so Start is on where no agent is installed.
    set_program(cx, window, &kagan, "kagan-test-agent");
    start_is_on(cx, window);
    click(cx, window, "plugin-ask");
    wait_until(cx, |cx| focused_of(cx, window, "plugin-ask") == Some(true));
    click(cx, window, "start");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask-note"));
    assert_eq!(
        value_of(cx, window, "plugin-ask-note"),
        Some("Say what the plugin should do first.".to_owned())
    );
    assert_eq!(thread_count(cx), 0);
    // + again opens a fresh ask, so the note from the last Build is not on it.
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    assert!(!shows(cx, window, "plugin-ask-note"));
    // The fresh ask reads its project again, so Start is off until its setup is read.
    start_is_on(cx, window);
    // Typing clears the note too.
    click(cx, window, "start");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask-note"));
    click(cx, window, "plugin-ask");
    cx.simulate_input(window, "a");
    wait_until(cx, |cx| !shows(cx, window, "plugin-ask-note"));
}

#[gpui_kit::test]
fn escape_from_the_ask_returns_to_the_thread_the_person_was_on(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = crate::tests::kagan::run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "plugin-ask"));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(id),
        "Escape puts the thread back"
    );
}

#[gpui_kit::test]
fn the_ask_is_opened_for_the_personal_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    wide(cx, window);
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt").starts_with("New thread")
    });
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    assert_eq!(label(cx, window, "start-prompt"), "New plugin in Personal");
}

#[gpui_kit::test]
fn the_ask_follows_the_project_the_person_picks(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    wide(cx, window);
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    cx.simulate_input(window, "adds a hello button");
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == "New plugin in Kagan project"
    });
    assert_eq!(
        value_of(cx, window, "plugin-ask"),
        Some("adds a hello button".to_owned())
    );
}

// The ask belongs to the start screen: a cancelled one is gone, so the next door opens the form.
#[gpui_kit::test]
fn a_cancelled_ask_does_not_reopen_on_the_next_screen(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    wide(cx, window);
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    cx.simulate_input(window, "adds a hello button");
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "plugin-ask"));
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == "New thread in Kagan project"
    });
    assert!(!shows(cx, window, "plugin-ask"));
    assert_eq!(value_of(cx, window, "plugin-ask"), None);
}

// A second `+` on the ask screen keeps the thread Escape returns to.
#[gpui_kit::test]
fn escape_after_a_second_plus_returns_to_the_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = crate::tests::kagan::run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "plugin-ask"));
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
}

// The fork note belongs to a skill's prompt; the plugin ask has its own hint, not that sentence.
#[gpui_kit::test]
fn the_plugin_ask_never_shows_the_skill_fork_note(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    cx.simulate_input(window, "adds a hello button");
    // An empty custom program fails the start after Build has made the line, which is the
    // moment a skill's fork note would be drawn over the ask.
    cx.update_window(window, |_, window, cx| {
        let picker = kagan.read(cx).picker_entity();
        picker.update(cx, |picker, cx| picker.use_custom("", "", window, cx));
    })
    .unwrap();
    click(cx, window, "plugin-ask");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        label(cx, window, "note").contains("Enter a program")
    });
    // The note sits at the end of the form, under the folder.
    crate::tests::kagan::scroll_form_to_end(cx, window);
    assert!(shows(cx, window, "plugin-ask"));
    assert!(!shows(cx, window, "start-fork-note"));
}

#[gpui_kit::test]
fn the_ask_holds_the_form_column_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    narrow(cx, window);
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    assert!(
        (width_of(cx, window, "plugin-ask") - width_of(cx, window, "program-search")).abs() < 0.5,
        "the ask and the search share the form column"
    );
    assert!((height_of(cx, window, "plugin-ask") - 32.).abs() < 0.5);
    assert!((height_of(cx, window, "start") - 32.).abs() < 0.5);
    assert_eq!(focused_of(cx, window, "plugin-ask"), Some(true));
}

#[cfg(unix)]
#[gpui_kit::test]
fn build_plugin_starts_a_thread_with_the_words_and_the_authoring_skill(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(
        cx,
        data.path(),
        "printf 'Ready> '\nread line\nprintf 'SUBMITTED:%s' \"$line\"\nsleep 30",
    );
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "reads our git log and says what changed");
    click(cx, window, "start");
    wait_until(cx, |cx| {
        grid_text(cx, &kagan).contains("kg-plugin-authoring")
    });
    let id = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    let thread = thread_record(cx, &id);
    assert_eq!(thread.title, "New plugin");
    assert_eq!(thread.project_id.0, "personal");
    assert_eq!(thread.provider, "aider");
    let text = grid_text(cx, &kagan);
    assert!(
        text.contains(
            "Build a kagan plugin that does this: reads our git log and says what changed."
        ),
        "{text}"
    );
    assert!(text.contains("kg skill show kg-plugin-authoring"), "{text}");
    assert!(!text.contains("SUBMITTED:"), "{text}");
}

// The chat link is the lane's claim: the first line waits in the thread's own box, beside the
// model and effort chips, and the finished ask does not reopen on the next screen.
#[cfg(unix)]
#[gpui_kit::test]
fn build_plugin_with_a_chat_agent_leaves_the_first_message_in_the_chats_box(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, data) = open(cx);
    plugin_chat_agent(cx, data.path());
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    click(cx, window, "start");
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(
        value_of(cx, window, "chat-prompt"),
        Some(
            "Build a kagan plugin that does this: adds a hello button. Load the \
             `kg-plugin-authoring` skill first, or read it with `kg skill show \
             kg-plugin-authoring`, and follow it end to end."
                .to_owned()
        )
    );
    // The restored line is measured for height as typed text is, so the person sees all of it
    // rather than the last row of a one-row box.
    cx.run_until_parked();
    let restored = height_of(cx, window, "chat-box");
    assert!(
        restored > 96.,
        "the seeded line takes more than one row: {restored}"
    );
    click(cx, window, "sidebar-new-thread");
    wait_until(cx, |cx| shows(cx, window, "start-prompt"));
    assert!(!shows(cx, window, "plugin-ask"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_picked_project_is_where_the_plugin_thread_runs(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(cx, data.path(), "printf 'Ready> '\nread line\nsleep 30");
    wide(cx, window);
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == "New plugin in Kagan project" && ready(cx, window)
    });
    click(cx, window, "start");
    wait_until(cx, |cx| thread_count(cx) == 1);
    let id = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    assert_eq!(thread_record(cx, &id).project_id.0, "prj_kagan");
}

#[cfg(unix)]
#[gpui_kit::test]
fn enter_in_the_ask_builds_the_plugin(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(cx, data.path(), "printf 'Ready> '\nread line\nsleep 30");
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        grid_text(cx, &kagan).contains("kg-plugin-authoring")
    });
    assert_eq!(thread_count(cx), 1);
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_program_the_person_picks_is_the_agent_that_starts(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(cx, data.path(), "printf 'Ready> '\nread line\nsleep 30");
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    set_program(cx, window, &kagan, "/bin/sh");
    click(cx, window, "start");
    wait_until(cx, |cx| thread_count(cx) == 1);
    let id = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    assert_eq!(thread_record(cx, &id).provider, "/bin/sh");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_second_build_while_starting_starts_one_thread(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    plugin_agent(cx, data.path(), "printf 'Ready> '; read line; sleep 30");
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    cx.update_window(window, |_, window, cx| {
        let id = gpui_kit::ElementId::Name("start".into());
        crate::ui_dispatch::click(window, &id, cx).unwrap();
        crate::ui_dispatch::click(window, &id, cx).unwrap();
    })
    .unwrap();
    wait_until(cx, |cx| thread_count(cx) == 1);
    pump_for(cx, std::time::Duration::from_secs(2));
    assert_eq!(thread_count(cx), 1);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_terminal_thread_offers_copy_when_output_never_settles(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};
    let (kagan, window, data) = open(cx);
    plugin_agent(
        cx,
        data.path(),
        "i=0; while :; do printf '%s\\n' \"$i\"; i=$((i + 1)); sleep 0.1; done",
    );
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    click(cx, window, "start");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !shows(cx, window, "prompt-notice") {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "no copy notice");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!crate::tests::kagan::grid_text(cx, &kagan).contains("Build a kagan plugin"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_paused_splash_still_receives_the_prompt(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(
        cx,
        data.path(),
        "printf 'Ready> '; sleep 8; printf 'SECOND'; read line; sleep 30",
    );
    click(cx, window, "plugins-add");
    wait_until(cx, |cx| ready(cx, window));
    cx.simulate_input(window, "adds a hello button");
    click(cx, window, "start");
    wait_until(cx, |cx| {
        crate::tests::kagan::grid_text(cx, &kagan).contains("Build a kagan plugin that")
    });
    assert!(!crate::tests::kagan::grid_text(cx, &kagan).contains("SECOND"));
}

#[cfg(unix)]
pub(in crate::tests) fn plugin_agent(cx: &mut TestAppContext, data: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = data.join("agent-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("aider");
    std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    use_path(cx, &bin);
}

// A fake agent that answers over ACP, so a build starts a chat rather than a terminal.
#[cfg(unix)]
fn plugin_chat_agent(cx: &mut TestAppContext, data: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = data.join("chat-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("opencode");
    std::fs::write(
        &program,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"opencode 1.0.0\"; exit 0; fi\nexec cat >/dev/null\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    use_path(cx, &bin);
}

/// Finds programs in `bin` only, so the agents on this machine do not matter.
#[cfg(unix)]
pub(in crate::tests) fn use_path(cx: &mut TestAppContext, bin: &Path) {
    use_environment(cx, bin, Path::new("/bin/sh"));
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

#[cfg(unix)]
pub(in crate::tests) fn wait_for_plugin(
    cx: &mut TestAppContext,
    kagan: &gpui_kit::Entity<crate::kagan::Kagan>,
) -> kg_domain::ThreadId {
    wait_until(cx, |cx| {
        crate::tests::kagan::grid_text(cx, kagan).contains("Ready>")
    });
    cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap()
}

#[cfg(unix)]
pub(in crate::tests) fn pump_for(cx: &mut TestAppContext, duration: std::time::Duration) {
    let until = std::time::Instant::now() + duration;
    while std::time::Instant::now() < until {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
