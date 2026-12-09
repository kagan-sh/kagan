use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::super::Kagan;
use super::Labels;
use super::Recording;
use super::Save;
use super::Shortcut;
use super::button;
use super::caps::{parse, taken};
use super::label;
use crate::kagan::controls::keys_text;
use crate::plugins::{Refused, Why};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;

/// What a row says under its keys, and what it offers: a conflict is a decision, not a failure.
pub(super) struct Line {
    pub(super) text: String,
    tone: Tone,
    /// The key another command holds and that command, while the person may take it anyway.
    pub(super) take: Option<(String, String)>,
    /// The row's menu holds a Reset to default.
    pub(super) reset: bool,
    /// The row's menu holds a Remove.
    pub(super) remove: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Muted,
    Needs,
    Failed,
}

pub(super) fn note_for(
    kagan: &Kagan,
    shortcut: &Shortcut,
    recording: Recording<'_>,
    refused: &[Refused],
    labels: &Labels,
) -> Line {
    let action = shortcut.target.to_string();
    let mut line = Line {
        text: String::new(),
        tone: Tone::Muted,
        take: None,
        reset: shortcut.changed,
        remove: !shortcut.keys.is_empty(),
    };
    if !recording.is_off() {
        line.text = String::from(match recording {
            Recording::Next(_) => "Press the next key, Escape cancels.",
            _ => "Press a key, Escape cancels.",
        });
        return line;
    }
    let mut said: Vec<String> = Vec::new();
    let decision = kagan
        .settings
        .keyboard
        .replace
        .as_ref()
        .filter(|(held, _, _)| *held == action);
    if let Some((_, key, owner)) = decision {
        line.tone = Tone::Needs;
        let other = label(labels, owner);
        said.push(format!(
            "{} would leave {other} with no key.",
            keys_text(&parse(key))
        ));
        line.take = Some((key.clone(), owner.clone()));
    }
    for refused in refused.iter().filter(|refused| refused.action == action) {
        line.tone = Tone::Failed;
        say(&mut said, &refused.why, &refused.key, labels);
    }
    if decision.is_none()
        && let Some((_, fault)) = kagan
            .settings
            .keyboard
            .fault
            .as_ref()
            .filter(|(held, _)| *held == action)
    {
        line.tone = Tone::Failed;
        said.push(fault.clone());
    }
    if said.is_empty()
        && let Some(fixed) = &shortcut.fixed
    {
        line.tone = Tone::Failed;
        said.push(fixed.clone());
    }
    said.extend(
        refused
            .iter()
            .filter(|refused| matches!(&refused.why, Why::Taken(by) if *by == action))
            .map(|refused| format!("{} also wants this key.", label(labels, &refused.action))),
    );
    if !shortcut.keys.is_empty() && shortcut.fixed.is_none() {
        said.extend(shortcut.shadowed.iter().map(|other| {
            format!(
                "{} is also {}. The screen in front gets the key.",
                keys_text(&shortcut.keys),
                label(labels, other)
            )
        }));
    }
    if let Some((_, freed)) = kagan
        .settings
        .keyboard
        .freed
        .as_ref()
        .filter(|(held, _)| *held == action)
    {
        said.push(format!("{freed} has no key now."));
    }
    line.text = said.join(" ");
    line
}

fn say(said: &mut Vec<String>, why: &Why, key: &str, labels: &Labels) {
    said.push(match why {
        Why::Taken(by) => taken(key, &label(labels, by)),
        Why::Unreadable(error) => format!("{key} is not a key kagan can read: {error}."),
    });
}

pub(super) fn note_line(
    id: &str,
    action: &str,
    line: Line,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let color = match line.tone {
        Tone::Muted => cx.theme().muted_foreground,
        Tone::Needs => cx.theme().warning,
        Tone::Failed => cx.theme().danger,
    };
    let text = line.text.clone();
    let note = div()
        .id(ElementId::Name(id.to_owned().into()))
        .ui_container()
        .aria_label(text.clone())
        .type_caption(cx)
        .text_color(color)
        .child(text);
    let Some((key, owner)) = line.take else {
        return note.into_any_element();
    };
    let shortcut = id
        .trim_start_matches("setting-row-")
        .trim_end_matches("-note")
        .to_owned();
    let taken = action.to_owned();
    let use_label = format!("Use {}", keys_text(&parse(&key)));
    h_flex()
        .w_full()
        .items_center()
        .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .child(div().flex_1().min_w_0().child(note))
        .child(button(
            &shortcut,
            "use",
            &use_label,
            window,
            cx,
            move |this, _, cx| {
                this.save_shortcut(
                    taken.clone(),
                    Save::Take {
                        key: key.clone(),
                        owner: owner.clone(),
                    },
                    cx,
                );
            },
        ))
        .child(button(
            &shortcut,
            "cancel",
            "Cancel",
            window,
            cx,
            move |this, _, cx| this.dismiss_conflict(cx),
        ))
        .into_any_element()
}
