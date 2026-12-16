use super::no_window_message;

#[test]
fn a_missing_window_says_how_to_get_one() {
    assert_eq!(no_window_message(0, 0), "no window yet: run kg open");
    assert_eq!(
        no_window_message(1, 1),
        "no window 1; the open windows are numbered 0 to 0"
    );
}

#[test]
fn a_screenshot_renders_the_scene_and_calls_no_external_program() {
    let driver = include_str!("../ui_driver.rs");
    assert!(
        driver.contains("render_to_image"),
        "a screenshot renders the window's own scene"
    );
    assert!(
        !driver.contains("screencapture"),
        "a screenshot must not use screencapture or require Screen Recording"
    );
    assert!(
        !driver.contains("Command::new"),
        "a screenshot must not call an external program"
    );
    let windows = include_str!("windows.rs");
    assert!(
        !windows.contains("Command::new"),
        "the Windows screenshot must not call an external program"
    );
}
