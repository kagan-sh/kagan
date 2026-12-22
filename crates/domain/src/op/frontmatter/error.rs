#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {kind}")]
pub(in crate::op) struct FrontmatterError {
    pub(in crate::op) line: usize,
    pub(in crate::op) kind: String,
}

impl FrontmatterError {
    pub(super) fn at(line: usize, kind: impl Into<String>) -> Self {
        Self {
            line: line + 1,
            kind: kind.into(),
        }
    }
}
