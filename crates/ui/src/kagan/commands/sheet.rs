use crate::kagan::commands::state::{CommandList, Mode};
use gpui::{
    Context, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, WeakEntity,
    div, px,
};
use kg_core::Workspace;
use kg_domain::{FIXED_KEYS, KeyPlatform, SHORTCUTS, ShortcutGroup};
use kg_kit::component::StyledExt as _;
use kg_kit::component::command::{Command, CommandGroup, CommandItem};
use kg_kit::component::{ActiveTheme as _, IndexPath, v_flex};

use super::{holds, key_item, strokes};
use crate::design::geometry::pages;
use crate::kagan::Kagan;
use crate::kagan::chord::chord_for;
use crate::kagan::controls::search_words;
use crate::theme::{SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;

const GROUPS: [(ShortcutGroup, &str); 5] = [
    (ShortcutGroup::Window, "Window"),
    (ShortcutGroup::Thread, "Thread"),
    (ShortcutGroup::NewThread, "New thread"),
    (ShortcutGroup::Review, "Review"),
    (ShortcutGroup::SavedPrompts, "Saved prompts"),
];

pub(super) fn view(
    list: &CommandList,
    this: WeakEntity<Kagan>,
    cx: &mut Context<Kagan>,
) -> (Command, usize) {
    let keymap = Workspace::global(cx).read(cx).keymap().clone();
    let platform = KeyPlatform::host();
    let query = list.query.read(cx).value().to_string();
    let groups: Vec<(&str, Vec<_>)> = GROUPS
        .into_iter()
        .filter_map(|(group, title)| {
            let mut items: Vec<_> = SHORTCUTS
                .iter()
                .filter(|shortcut| shortcut.settings_group == group)
                .filter_map(|shortcut| {
                    let chord = chord_for(shortcut.name, &keymap, platform);
                    item(&query, shortcut.name, shortcut.label, &chord)
                })
                .collect();
            if group == ShortcutGroup::Window {
                items.extend(FIXED_KEYS.iter().filter_map(|key| {
                    let chord = key.chord(platform);
                    item(&query, key.name, key.name, chord)
                }));
            }
            (!items.is_empty()).then_some((title, items))
        })
        .collect();
    let page = super::page_rows(std::iter::repeat_n(
        crate::design::ROW_ONE_LINE,
        groups.iter().map(|(_, items)| items.len()).sum(),
    ));
    let fade = if groups
        .iter()
        .map(|(_, items)| 24. + f32::from(u16::try_from(items.len()).unwrap_or(u16::MAX)) * 28.)
        .sum::<f32>()
        > pages::COMMAND_HEIGHT
    {
        crate::design::overlay::Fade::Cut
    } else {
        crate::design::overlay::Fade::None
    };
    let command = groups
        .into_iter()
        .fold(Command::new(&list.state), |command, (title, items)| {
            command.group(CommandGroup::new().label(title).items(items))
        });
    let closing = this;
    let query = list.query.clone();
    (
        command
            .searchable(false)
            .bordered(false)
            .max_h(px(pages::COMMAND_HEIGHT))
            .header(move |_, window, cx| {
                v_flex()
                    .id("shortcut-sheet-head")
                    .ui_container()
                    .px(px(space(SpaceStep::Lg, cx)))
                    .pt(px(space(SpaceStep::Lg, cx)))
                    .gap(px(fixed::GAP_TIGHT))
                    .child(div().type_title(cx).font_semibold().child("Shortcut sheet"))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child("Every key that has one, grouped by where it applies."),
                    )
                    .child(
                        div()
                            .pt(px(space(SpaceStep::Sm, cx)))
                            .pb(px(space(SpaceStep::Sm, cx)))
                            .child(crate::design::search_field(
                                "command-search",
                                Mode::Sheet.search_name(),
                                &query,
                                window,
                                cx,
                            )),
                    )
            })
            .empty(|_, _, cx| {
                div()
                    .id("shortcut-sheet-empty")
                    .ui_container()
                    .p(px(space(SpaceStep::Sm, cx)))
                    .type_body(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("No key matches.")
            })
            .footer(move |_, _, cx| crate::design::overlay::footer(None, fade, cx))
            .on_confirm(move |_: IndexPath, window, cx| {
                _ = closing.update(cx, |this, cx| this.close_commands(window, cx));
            }),
        page,
    )
}

fn item(query: &str, id: &str, label: &str, chord: &str) -> Option<CommandItem> {
    if chord.is_empty() {
        return None;
    }
    let keys = strokes(chord);
    let words = search_words(&keys);
    holds(query, label, [chord, words.as_str()]).then(|| {
        key_item(
            "sheet",
            id,
            label,
            keys,
            None,
            vec![SharedString::from(chord.to_owned()), words.into()],
        )
    })
}
