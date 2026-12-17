mod language_name;
pub use crate::base::input::{
    Diagnostic, DiagnosticEntry, DiagnosticRelatedInformation, DiagnosticSet, DiagnosticSeverity,
    DiagnosticSummary, DiagnosticTag, RelatedInformation,
};
pub(crate) use language_name::language_name;

mod diagnostic_styles;
pub(crate) use diagnostic_styles::*;

pub(crate) fn input_highlighter_factory() -> crate::base::input::InputHighlighterFactory {
    std::rc::Rc::new(|_| None)
}

mod wasm_stub;
pub use wasm_stub::*;
