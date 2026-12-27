use super::state::SCOPES;
use kg_domain::DiffScope;

#[test]
fn the_changes_scope_control_offers_last_commit_like_the_review() {
    assert_eq!(
        SCOPES
            .iter()
            .map(|(_, label, _)| *label)
            .collect::<Vec<_>>(),
        ["Uncommitted", "Branch", "Last commit"]
    );
    assert_eq!(SCOPES[2].0, DiffScope::Commit);
    assert_eq!(SCOPES[2].2, "changes-scope-commit");
}
