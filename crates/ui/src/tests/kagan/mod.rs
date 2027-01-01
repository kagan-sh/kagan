use kg_domain::{KeyPlatform, Keymap};

use crate::kagan::chord_for;

/// The chord the window answers to for an action on this machine, as the keyboard sends it.
pub(super) fn chord(action: &str) -> String {
    chord_for(action, &Keymap::default(), KeyPlatform::host())
}

/// A written key text, such as a plugin manifest's `secondary-alt-y`, as this machine sends it.
pub(super) fn pressed(key: &str) -> String {
    kg_core::expand_secondary(key, KeyPlatform::host())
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
mod modal;
mod motion;
mod paint;
mod panel_state;
mod panels;
mod plugin_browser;
mod plugins;
mod prototype;
mod remove;
mod review;
mod review_annotations;
mod review_comments;
mod review_split;
mod review_wrap;
mod right_panel_page;
mod setup;
mod setup_guide;
mod sidebar;
mod skills;
mod start;
mod support;
mod surfaces;
mod synthetic;
mod terminal;
mod threads;
mod worktree;

pub(in crate::tests) use commands::{NAVIGATOR, run_navigator};
#[cfg(unix)]
pub(in crate::tests) use keys::notice_of;
pub(in crate::tests) use marks::{install_navigator, plugin_log, wait_for_mark};
#[cfg(unix)]
pub(in crate::tests) use paint::host_dimensions;
pub(in crate::tests) use paint::{
    bounds_of, chosen_card_row_stands_out, clipped_of, contrast, filled_with, focused_name,
    focused_of, frames_requested_by_a_draw, hint_of, label, painted, point_at, present, ringed_box,
    ringed_with, role_of, row_top, selected_of, shows, shows_within, value_of, visible_of,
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
#[cfg(unix)]
pub(in crate::tests) use support::bounds_found_id;
#[cfg(unix)]
pub(in crate::tests) use support::hint_of_id;
pub(in crate::tests) use support::open_workspace;
pub(crate) use support::refresh_open;
pub(in crate::tests) use support::reload_keymap;
pub(in crate::tests) use support::setup_with;
pub(in crate::tests) use support::{
    acp_thread, approval_answer, approvals_waiting, approve_next, approve_removal,
    ask_delete_plugin, ask_yes_no, assert_person_only, bounds_found, click, click_within,
    count_repaints, decline_install, dispatch_key, draw_frame, git, grid_text, host_grid, input,
    next_approval, open_change, open_fold, open_manage_plugins, open_panel_menu, open_settings,
    pending, refresh_thread, reopen, reveal_chat, run_child, run_hidden_child, run_in_project,
    run_program, run_thread, screen_text, scroll_form_to_end, scroll_form_to_start, scroll_to_end,
    scroll_transcript, set_preference, setup, show_panels, tab_to, tab_until,
    tabs_stay_in_command_lists, terminal_focused, terminal_run, thread_record, thread_status,
    type_command_search, ui, wait_for_output, wait_for_plugin_loading, wait_for_screen,
    wait_until_reporting, yes_no_options, yes_option,
};
pub(crate) use support::{
    host_then, open, open_empty, open_then, run_shell, seed_idle_thread, seed_idle_threads,
    start_plugin, theme_only, wait_until,
};
pub(crate) use support::{option_values, with_sh};
#[cfg(unix)]
pub(in crate::tests) use support::{use_environment, use_fake_providers, wait_until_stepping};
pub(in crate::tests) use surfaces::{click_through_driver, observed_label, open_surface, run_op};
#[cfg(unix)]
pub(in crate::tests) use terminal::{cell_point, selection, shown_row};
pub(in crate::tests) use terminal::{
    drag_to, hover_to, line, press, release, send, shell, shell_path, split_command,
};
#[cfg(unix)]
pub(in crate::tests) use worktree::threads_in;
pub(in crate::tests) use worktree::{
    choose_project_folder, environment_of, head_commit, open_plain_folder_form, set_program, shown,
    start_worktree_thread,
};
