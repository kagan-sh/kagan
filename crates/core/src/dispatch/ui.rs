use kg_domain::{BrowserOp, DiffOp, SurfaceOp, ThreadId, UiOp};

#[derive(Clone, Debug)]
pub enum UiJob {
    Op(UiOp),
    Surface(SurfaceOp),
    Browser(BrowserOp),
    Diff(DiffOp),
    NewTheme {
        id: String,
        from: Option<String>,
    },
    Preview {
        thread: Option<ThreadId>,
        path: String,
    },
}
