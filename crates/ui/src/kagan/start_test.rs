use kg_domain::{EnvironmentId, ProjectId, ThreadId};

use super::{BranchPick, FolderUse, ProjectIntent, Reuse, StartState};

#[test]
fn a_folder_is_busy_only_when_a_thread_runs_in_it() {
    assert!(FolderUse::of(true).is_busy());
    assert!(!FolderUse::of(false).is_busy());
    assert!(matches!(FolderUse::of(true), FolderUse::Busy));
    assert!(matches!(FolderUse::of(false), FolderUse::Free));
}

#[test]
fn following_another_project_closes_its_setup_script() {
    let mut state = StartState {
        setup_open: true,
        ..Default::default()
    };
    state.follow_project();
    assert!(!state.setup_open);
}

#[test]
fn reset_returns_the_screen_to_its_initial_state() {
    let mut state = StartState {
        reuse: Some(Reuse {
            project: ProjectId("prj_1".into()),
            thread: ThreadId("thr_1".into()),
            environment: EnvironmentId("env_1".into()),
            title: "title".into(),
            name: "name".into(),
            shown: "shown".into(),
        }),
        setup_open: true,
        pick: BranchPick::Named("main".into()),
        intent: ProjectIntent::New,
        ..Default::default()
    };
    state
        .scroll
        .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-120.)));
    state.reset();
    assert!(state.take_reuse_thread().is_none());
    assert!(!state.setup_open);
    assert!(matches!(state.pick, BranchPick::Current));
    assert!(matches!(state.intent, ProjectIntent::Current));
    assert_eq!(
        f32::from(state.scroll.offset().y),
        0.,
        "a reset form starts at its top"
    );
}

#[test]
fn a_long_path_keeps_its_last_three_whole_segments() {
    let sep = std::path::MAIN_SEPARATOR;
    let long = format!(
        "{sep}private{sep}var{sep}folders{sep}8j{sep}x{sep}T{sep}kg-form-proof2{sep}data{sep}worktrees"
    );
    assert_eq!(
        super::folder::short_path(&long),
        format!("…{sep}kg-form-proof2{sep}data{sep}worktrees")
    );
    let home = format!("~{sep}.kagan{sep}worktrees{sep}repo");
    assert_eq!(super::folder::short_path(&home), home);
    let deep = format!("~{sep}.kagan{sep}worktrees{sep}kagan{sep}branch");
    assert_eq!(
        super::folder::short_path(&deep),
        format!("~{sep}…{sep}worktrees{sep}kagan{sep}branch")
    );
    let short = format!("{sep}data{sep}worktrees");
    assert_eq!(super::folder::short_path(&short), short);
}
