use kg_domain::{KeyPlatform, Keymap};

use crate::kagan::chord_for;

/// The chord the window answers to for an action on this machine, as the keyboard sends it.
pub(super) fn chord(action: &str) -> String {
    chord_for(action, &Keymap::default(), KeyPlatform::host())
}

/// A written key text, such as a plugin manifest's `secondary-alt-y`, as this machine sends it.
pub(super) fn pressed(key: &str) -> String {
    kg_domain::expand_secondary(key, KeyPlatform::host())
}

mod agent_rules;
mod approvals;
mod browser_tab;
mod changes;
mod chat;
mod cleanup;
mod commands;
mod ended;
mod focus;
mod keys;
mod list_options;
mod marks;
mod motion;
mod paint;
mod panel_state;
mod panels;
mod plugin_browser;
mod plugins;
mod prototype;
mod remove;
mod review;
mod review_comments;
mod review_split;
mod review_wrap;
mod setup;
mod setup_guide;
mod sidebar;
mod skills;
mod start;
mod support;
mod surfaces;
mod terminal;
mod threads;
mod usage;
mod worktree;

pub(in crate::tests) use approvals::approvals_waiting;
pub(in crate::tests) use commands::{NAVIGATOR, run_navigator};
#[cfg(unix)]
pub(in crate::tests) use keys::notice_of;
pub(in crate::tests) use marks::{install_navigator, plugin_log, wait_for_mark};
#[cfg(unix)]
pub(in crate::tests) use paint::host_dimensions;
pub(in crate::tests) use paint::{
    border_at_row, bounds_of, clipped_of, contrast, filled_with, focused_name, focused_of,
    frames_requested_by_a_draw, highlighted_at, hint_of, label, painted, point_at, present,
    quad_at_row, ringed_box, ringed_inside, ringed_with, role_of, row_top, selected_of, shows,
    shows_within, value_of, visible_of,
};
#[cfg(unix)]
pub(in crate::tests) use plugins::host;
pub(in crate::tests) use plugins::{
    PAGE, PAGE_FRAME, add_project, committed_repo, init_repo, install_page, open_lines,
    open_with_plugins, open_with_plugins_then, repo_thread, run_hidden_shell,
};
pub(in crate::tests) use remove::right_click;
#[cfg(unix)]
pub(in crate::tests) use remove::{only_worktree, worktree_dirs};
pub(in crate::tests) use review::two_changes;
pub(in crate::tests) use setup::{commit_setup, disabled};
pub(in crate::tests) use start::{choice_focused, press_key};
#[cfg(unix)]
pub(in crate::tests) use support::app_then;
pub(in crate::tests) use support::setup_with;
pub(in crate::tests) use support::{
    click, click_within, count_repaints, git, grid_text, host_grid, host_then, input, open_change,
    open_fold, open_manage_plugins, open_panel_menu, open_settings, pending, run_child,
    run_hidden_child, run_program, screen_text, scroll_form_to_end, scroll_form_to_start,
    scroll_transcript, set_preference, setup, show_panels, thread_record, thread_status,
    wait_for_output, wait_for_screen, wait_until, wait_until_reporting,
};
pub(crate) use support::{open, open_empty, open_then, run_shell, start_plugin};
#[cfg(unix)]
pub(in crate::tests) use support::{use_environment, use_fake_providers};
pub(in crate::tests) use surfaces::{click_through_driver, observed_label, open_surface, run_op};
#[cfg(unix)]
pub(in crate::tests) use terminal::{cell_point, selection, shown_row};
pub(in crate::tests) use terminal::{
    drag_to, hover_to, line, press, release, send, shell, shell_path, split_command,
};
#[cfg(unix)]
pub(in crate::tests) use worktree::threads_in;
pub(in crate::tests) use worktree::{environment_of, head_commit, set_program, shown};
