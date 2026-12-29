use gpui::Entity;
use kg_domain::SavedPromptId;
use kg_kit::component::input::{InputState, TextareaState};

#[derive(Clone)]
pub(in crate::kagan::commands) struct Draft {
    pub(in crate::kagan::commands) title: Entity<InputState>,
    pub(in crate::kagan::commands) body: Entity<TextareaState>,
    // The prompt this form edits. Empty for a new one.
    pub(super) editing: Option<SavedPromptId>,
}
