use kg_core::test_support::TestAppContext;
use kg_domain::*;

pub(crate) async fn diff_paths(
    id: &ThreadId,
    scope: DiffScope,
    cx: &mut TestAppContext,
) -> Vec<String> {
    let OpResult::Diff(list) = super::common::op(
        Op::Diff(DiffOp::List {
            query: DiffQuery {
                thread_id: id.clone(),
                scope,
                base: None,
                rev: None,
                worktrees: Vec::new(),
            },
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("diff")
    };
    list.files.into_iter().map(|file| file.path).collect()
}
