use gpui::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px, svg,
};
use kg_domain::{AGENT_MARKS, Program, ProgramSource, agent_mark};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, IconName, Sizable as _};

use crate::kagan::controls::program_key;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;

// The one mark for a program: a shell gets the terminal, a known agent its mark, anything else
// its first letter. Every mark takes one tint, so it reads in light and dark alike. An icon and a
// letter have different ids, so a screen shows which one a program has.
pub(crate) fn program_mark(
    program: &Program,
    color: Hsla,
    size: f32,
    scope: Option<&str>,
    cx: &App,
) -> AnyElement {
    let label = program.label.clone();
    let key = program_key(program);
    let prefix = scope.unwrap_or_default();
    let frame = div()
        .flex_shrink_0()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center();
    if program.source == ProgramSource::Shell {
        return frame
            .id(format!("program-icon-{prefix}{key}"))
            .ui_container()
            .child(Icon::new(IconName::SquareTerminal).text_color(color))
            .into_any_element();
    }
    // A saved program keeps its letter: its name is its own, not the agent's.
    if let Some(path) =
        agent_path(&program.command).filter(|_| program.source != ProgramSource::Saved)
    {
        return frame
            .id(format!("program-icon-{prefix}{key}"))
            .ui_container()
            .child(svg().path(path).size(px(size)).text_color(color))
            .into_any_element();
    }
    if program.source == ProgramSource::Saved
        && let Some(icon_path) = &program.icon
        && let Some(bytes) =
            kg_core::Workspace::try_global(cx).and_then(|w| w.read(cx).saved_icon(icon_path))
    {
        return frame
            .id(format!("program-icon-{prefix}{key}"))
            .ui_container()
            .child(
                Icon::default()
                    .data(bytes.as_ref())
                    .with_size(px(size))
                    .text_color(color),
            )
            .into_any_element();
    }
    let letter = label
        .chars()
        .next()
        .map_or_default(|letter| letter.to_uppercase().to_string());
    let frame = frame
        .id(format!("program-mark-{prefix}{key}"))
        .ui_container()
        .type_body(cx)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground);
    let frame = if scope.is_none() {
        frame
    } else {
        frame
            .rounded(px(crate::theme::radius(cx)))
            .bg(cx.theme().border)
    };
    frame.child(letter).into_any_element()
}

fn agent_path(command: &str) -> Option<&'static str> {
    agent_mark(command).map(|(_, path)| path)
}

pub(crate) fn is_acp_program(program: &str, cx: &App) -> bool {
    kg_domain::chat_command(program).is_some()
        || kg_core::Workspace::try_global(cx)
            .is_some_and(|workspace| workspace.read(cx).is_saved_acp(program))
}

/// The bundled mark of the agent whose command name is `name`, for any surface that shows an
/// agent, such as the picker or the usage popup.
pub(crate) fn command_mark(name: &str) -> Option<&'static str> {
    AGENT_MARKS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, path)| *path)
}

#[cfg(test)]
mod tests {
    use super::agent_path;

    #[test]
    fn a_known_command_maps_to_its_mark_with_or_without_arguments_or_a_path() {
        assert_eq!(agent_path("claude --resume"), Some("agents/claude.svg"));
        assert_eq!(agent_path("/usr/local/bin/grok"), Some("agents/grok.svg"));
        assert_eq!(agent_path("aider"), None);
    }

    #[test]
    fn every_mark_path_is_bundled() {
        use gpui::AssetSource as _;
        for (command, path) in kg_domain::AGENT_MARKS {
            let bundled = crate::brand::Assets.load(path).ok().flatten();
            assert!(
                bundled.is_some(),
                "the mark for {command} is not bundled: {path}"
            );
        }
    }
}
