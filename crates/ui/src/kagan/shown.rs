use gpui::{App, Context, Entity, KeyBinding, Subscription, Window, actions, px};
use kg_core::Workspace;
use kg_domain::{Thread, ThreadId, ThreadNotify};
use kg_kit::component::input::InputState;
use kg_kit::component::menu::PopupMenu;

use super::{Kagan, actions::MoveThread};

mod menu;
mod move_card;
mod title;
mod view;

use menu::thread_menu_with_head;
pub(super) use menu::{menu_group, thread_menu};
use move_card::MoveCard;

actions!(shown, [MoveCardNext, MoveCardPrevious]);

const MOVE_CARD: &str = "MoveCard";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("tab", MoveCardNext, Some(MOVE_CARD)),
        KeyBinding::new("shift-tab", MoveCardPrevious, Some(MOVE_CARD)),
    ]
}

// A menu is as tall as its rows; past the window's own inset it scrolls rather than reaching off.
fn menu_cap(window: &Window) -> gpui::Pixels {
    window.viewport_size().height - px(2. * crate::design::fixed::PAGE_INSET)
}

pub(in crate::kagan) fn ended_text(id: &ThreadId, cx: &gpui::App) -> String {
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    let mut line = workspace
        .end_line(id)
        .unwrap_or_else(|| "The program is not running.".to_owned());
    if let Some(note) = workspace.screen_note(id) {
        line.push(' ');
        line.push_str(note);
    }
    line
}

#[derive(Default)]
pub(super) struct TitleState {
    pub(super) menu: Option<(Entity<PopupMenu>, Subscription)>,
    pub(super) move_card: Option<MoveCard>,
    pub(super) parent_card: Option<super::parent::ParentCard>,
    pub(super) rename: Option<Entity<InputState>>,
    pub(super) rename_watch: Option<Subscription>,
}

#[derive(Clone)]
pub(super) enum ThreadPick {
    Stop,
    Pin,
    Notify(ThreadNotify),
    Archive,
    Rename,
    OpenMove,
    OpenParent(ThreadId),
    AttachParent,
    DetachParent,
    CopyId,
    NewAutomation,
    SaveDiagnostics,
}

impl Kagan {
    pub(super) fn shown_open_thread(&self, cx: &App) -> Option<Thread> {
        let id = self.shown_thread(cx)?;
        let thread = self.record(&id, cx)?.clone();
        thread.archived_at.is_none().then_some(thread)
    }

    pub(super) fn open_move_menu(
        &mut self,
        _: &MoveThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.open_move_menu_for(&thread, window, cx);
    }
}

pub(super) fn heading_title(title: &str) -> String {
    if title.chars().count() <= crate::design::fixed::MOVE_HEADING_CHARS {
        return title.to_owned();
    }
    let mut shown = String::new();
    for word in title.split_whitespace() {
        let next = if shown.is_empty() {
            word.to_owned()
        } else {
            format!("{shown} {word}")
        };
        if next.chars().count() > crate::design::fixed::MOVE_HEADING_CHARS {
            break;
        }
        shown = next;
    }
    if shown.is_empty() {
        shown = title
            .trim_start()
            .chars()
            .take(crate::design::fixed::MOVE_HEADING_CHARS)
            .collect();
    }
    format!("{shown}…")
}

fn empty_projects(query: &str) -> String {
    if query.is_empty() {
        "No other project matches.".to_owned()
    } else {
        format!("No project matches “{query}”. Clear the search to see them all.")
    }
}
#[cfg(test)]
mod tests {
    use super::heading_title;

    #[test]
    fn a_short_heading_title_is_shown_whole() {
        assert_eq!(heading_title("Fix login"), "Fix login");
    }

    #[test]
    fn a_long_heading_title_is_cut_on_a_word() {
        assert_eq!(
            heading_title("Investigate the flaky checkout test"),
            "Investigate the flaky…"
        );
    }
}
