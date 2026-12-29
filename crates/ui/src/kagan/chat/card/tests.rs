use super::*;

#[test]
fn only_a_command_or_an_edit_says_where_it_runs() {
    assert_eq!(
        runs_in(Some(kg_domain::ToolKind::Execute), true),
        Some(RunsIn::Worktree)
    );
    assert_eq!(
        runs_in(Some(kg_domain::ToolKind::Edit), true),
        Some(RunsIn::Worktree)
    );
    assert_eq!(
        runs_in(Some(kg_domain::ToolKind::Execute), false),
        Some(RunsIn::OwnFolder)
    );
    assert_eq!(runs_in(Some(kg_domain::ToolKind::Read), true), None);
}
