use gpui::App;
use gpui::Window;
use kg_domain::{Op, PluginId, PluginOp, Slot, SlotChoice};
use kg_kit::component::menu::PopupMenu;
use kg_plugins::PluginHost;

use super::Kagan;
use super::row::Row;
use crate::kagan::controls::{choice_item, choice_trigger};

pub(super) fn row(kagan: &Kagan, slot: Slot, window: &mut Window, cx: &mut App) -> Row {
    let chosen = kagan
        .slots
        .replaced
        .chosen(slot)
        .map_or(SlotChoice::Kagan, |id| SlotChoice::Plugin(id.clone()));
    let names: Vec<(PluginId, String)> = PluginHost::try_global(cx).map_or_default(|host| {
        host.read(cx)
            .status()
            .into_iter()
            .map(|status| (status.id.clone(), status.name.as_str().to_owned()))
            .collect()
    });
    let offers = kg_plugins::contributions(cx)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, ui)| ui.replacement(slot).is_some())
        .map(|(id, _)| {
            let name = names
                .iter()
                .find(|(named, _)| *named == id)
                .map_or_else(|| id.0.clone(), |(_, name)| name.clone());
            (SlotChoice::Plugin(id), name)
        });
    let choices: Vec<(SlotChoice, String)> =
        std::iter::once((SlotChoice::Kagan, "Built-in".to_owned()))
            .chain(offers)
            .collect();
    let shown = choices
        .iter()
        .find(|(choice, _)| choice == &chosen)
        .map_or_else(|| chosen.to_string(), |(_, name)| name.clone());
    let id = format!("slot-{}", slot.id());
    let focus = crate::design::tab_stop(window, cx, format!("{id}-focus"));
    let control = choice_trigger(&focus, &id, shown, move |menu, _, _| {
        slot_menu(menu, slot, &chosen, &choices)
    });
    let (title, note) = match slot {
        Slot::Threads => (
            "Sidebar",
            "A plugin can draw the thread list. The rail, questions and counts stay kagan’s.",
        ),
        Slot::Review => (
            "Review",
            "A plugin can draw the changes of a review. Kagan’s footer still sends and discards.",
        ),
        Slot::Chat => (
            "Chat",
            "A plugin can draw an ACP thread’s transcript. The prompt box, approvals and Send stay kagan’s.",
        ),
    };
    super::row::row(&format!("slot-{}", slot.id()), title, note, control)
}

fn slot_menu(
    menu: PopupMenu,
    slot: Slot,
    chosen: &SlotChoice,
    choices: &[(SlotChoice, String)],
) -> PopupMenu {
    choices
        .iter()
        .fold(menu.scrollable(true), |menu, (choice, label)| {
            let item = choice_item(
                format!("slot-{}-{choice}", slot.id()),
                label.clone(),
                choice == chosen,
            );
            let pick = choice.clone();
            menu.item(item.on_click(move |_, _, cx| {
                let op = Op::Plugin(PluginOp::Use {
                    slot,
                    id: pick.clone(),
                    thread_id: None,
                });
                if kg_core::asks_person(&op) {
                    crate::kagan::person::with_person_action(|action| {
                        crate::kagan::dispatch::logged_person_only(op, action, cx);
                    });
                } else {
                    crate::kagan::dispatch::logged(op, cx);
                }
            }))
        })
}
