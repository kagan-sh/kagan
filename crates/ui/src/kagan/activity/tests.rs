use super::*;

fn strip(cx: &mut gpui_kit::TestAppContext) -> Strip {
    cx.update(Strip::new)
}

#[gpui_kit::test]
fn the_log_keeps_the_last_hundred_lines(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    for line in 0..120 {
        strip.say(line.to_string());
    }
    assert_eq!(strip.kept(), KEEP);
    assert_eq!(
        strip.lines.front().map(|(_, line)| line.as_ref()),
        Some("20")
    );
}

#[gpui_kit::test]
fn the_log_shows_the_last_seven_oldest_first(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    for line in 1..=10 {
        strip.say(line.to_string());
    }
    let lines: Vec<String> = strip
        .tail()
        .into_iter()
        .map(|(_, line)| line.to_string())
        .collect();
    assert_eq!(lines, ["4", "5", "6", "7", "8", "9", "10"]);
}

#[gpui_kit::test]
fn a_repeated_update_or_install_line_is_written_once(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    let ready = UpdateState::Ready {
        version: "2.0.0".into(),
        notes: String::new(),
        at_quit: false,
    };
    strip.update_state(&ready);
    strip.update_state(&ready);
    strip.installing(Some("demo"));
    strip.installing(Some("demo"));
    strip.installing(None);
    assert_eq!(strip.kept(), 2);
}

#[gpui_kit::test]
fn an_install_from_a_path_reads_as_a_plugin_and_keeps_the_path_in_the_hint(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut strip = strip(cx);
    let path = "/Users/me/.kagan/worktrees/kagan/review-night-sky/plugin";
    strip.installing(Some(path));
    let install = strip.install.as_ref().expect("an install runs");
    assert_eq!(install.line.as_ref(), "Installing a plugin");
    assert_eq!(install.source.as_ref(), path);
    strip.installing(Some("demo"));
    let install = strip.install.as_ref().expect("an install runs");
    assert_eq!(install.line.as_ref(), "Installing demo");
    assert_eq!(install.source.as_ref(), "demo");
    strip.installing(Some("git:https://example.com/team/plugin@main"));
    let install = strip.install.as_ref().expect("an install runs");
    assert_eq!(install.line.as_ref(), "Installing a plugin");
}

#[gpui_kit::test]
fn an_automation_pause_is_written_to_the_log(cx: &mut gpui_kit::TestAppContext) {
    let mut strip = strip(cx);
    strip.automation_paused("Morning", "3 runs failed in a row");
    let lines: Vec<String> = strip
        .tail()
        .into_iter()
        .map(|(_, line)| line.to_string())
        .collect();
    assert_eq!(
        lines,
        ["Automation “Morning” paused: 3 runs failed in a row"]
    );
}
