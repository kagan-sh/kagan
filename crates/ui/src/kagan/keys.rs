use crate::kagan::actions::{
    CHAT_MENU, CONTEXT, CloseCustomCommand, DismissLeftOverlay, DismissRightOverlay, DismissToast,
    NAV_CONTEXT,
};
use crate::kagan::chat::view::PickComposerRow;
use crate::kagan::chord::{bind, chord_for};
use crate::kagan::commands::state::{LayerNext, LayerPrevious, SavedPromptEnter};
use crate::kagan::usage::state::{Next, Previous};
use gpui::{
    Action, App, AppContext as _, Global, KeyBinding, NoAction, Subscription, Task, is_unbind,
};
use kg_core::{WorkspaceEvent, keymap_file};
use kg_domain::{KeyPlatform, Keymap, SHORTCUTS, ShortcutScope};
use kg_watch::{Folder, FolderEventKind, WatchId, Watcher};
use std::path::{Path, PathBuf};

use super::{settings, sidebar};
use crate::HostClient;
use crate::terminal;

const COPY: &str = if cfg!(target_os = "macos") {
    "cmd-c"
} else {
    "ctrl-shift-c"
};

fn contextual_bindings() -> Vec<KeyBinding> {
    terminal_bindings()
        .into_iter()
        .chain(tree_bindings())
        // The list keeps the keyboard until Escape: Tab must not walk out and leave it open.
        .chain(super::ask_card::bindings())
        .chain([
            KeyBinding::new(
                "enter",
                SavedPromptEnter,
                Some(super::commands::saved::CONTEXT),
            ),
            KeyBinding::new("tab", LayerNext, Some("CommandList")),
            KeyBinding::new("shift-tab", LayerPrevious, Some("CommandList")),
            KeyBinding::new("tab", Next, Some(crate::kagan::usage::state::CONTEXT)),
            KeyBinding::new(
                "shift-tab",
                Previous,
                Some(crate::kagan::usage::state::CONTEXT),
            ),
            KeyBinding::new("tab", NoAction, Some(CHAT_MENU)),
            KeyBinding::new("shift-tab", NoAction, Some(CHAT_MENU)),
            KeyBinding::new("enter", PickComposerRow, Some(CHAT_MENU)),
        ])
        .collect()
}

fn terminal_bindings() -> Vec<KeyBinding> {
    let paste = if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-shift-v"
    };
    vec![
        KeyBinding::new("tab", NoAction, Some(terminal::CONTEXT)),
        KeyBinding::new("shift-tab", NoAction, Some(terminal::CONTEXT)),
        KeyBinding::new("ctrl-c", NoAction, Some(terminal::CONTEXT)),
        KeyBinding::new(COPY, terminal::CopySelection, Some(terminal::CONTEXT)),
        KeyBinding::new(paste, terminal::Paste, Some(terminal::CONTEXT)),
        KeyBinding::new(
            "shift-pageup",
            terminal::ScrollPageUp,
            Some(terminal::CONTEXT),
        ),
        KeyBinding::new(
            "shift-pagedown",
            terminal::ScrollPageDown,
            Some(terminal::CONTEXT),
        ),
    ]
}

fn chord_bindings(keymap: &Keymap, cx: &App) -> Vec<KeyBinding> {
    SHORTCUTS
        .iter()
        .flat_map(|shortcut| {
            let chord = chord_for(shortcut.name, keymap, KeyPlatform::host());
            let contexts: &[&str] = match shortcut.scope {
                ShortcutScope::Window => &[CONTEXT],
                ShortcutScope::Chat => &[super::chat::CONTEXT],
                ShortcutScope::Review => &[super::review::CONTEXT],
                ShortcutScope::ReviewSend => &[NAV_CONTEXT, "Review > Input"],
                ShortcutScope::Start => &[super::start::START_CONTEXT],
                ShortcutScope::SavedPrompts => &[super::commands::saved::CONTEXT],
            };
            contexts.iter().filter_map(move |context| {
                if chord.is_empty() {
                    return None;
                }
                let result = cx
                    .build_action(shortcut.action, None)
                    .map_err(|error| error.to_string())
                    .and_then(|action| bind(&chord, action, Some(*context), cx));
                match result {
                    Ok(binding) => Some(binding),
                    Err(error) => {
                        kg_core::log::error(format_args!(
                            "could not bind shortcut {}: {error}",
                            shortcut.action
                        ));
                        None
                    }
                }
            })
        })
        .collect()
}

pub(crate) fn is_chord(action: &dyn Action) -> bool {
    let name = action.name();
    SHORTCUTS.iter().any(|shortcut| shortcut.action == name)
}

fn screen_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new(
            "escape",
            DismissRightOverlay,
            Some(super::layout::RIGHT_OVERLAY),
        ),
        KeyBinding::new(
            "escape",
            DismissLeftOverlay,
            Some(super::layout::LEFT_OVERLAY),
        ),
        KeyBinding::new("escape", CloseCustomCommand, Some(super::picker::CONTEXT)),
        KeyBinding::new(
            "escape",
            crate::kagan::actions::CloseActivityLog,
            Some(super::activity::CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            super::start::CloseBranchMenu,
            Some(super::start::BRANCH_CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            super::start::LeaveStart,
            Some(super::start::START_CONTEXT),
        ),
        KeyBinding::new(
            "enter",
            super::start::StartThread,
            Some(super::start::START_CONTEXT),
        ),
        KeyBinding::new(
            "tab",
            crate::kagan::actions::StartNextField,
            Some(super::start::START_CONTEXT),
        ),
        KeyBinding::new(
            "shift-tab",
            crate::kagan::actions::StartPreviousField,
            Some(super::start::START_CONTEXT),
        ),
        KeyBinding::new("enter", NoAction, Some(super::start::CONTROLS_CONTEXT)),
        KeyBinding::new(
            "escape",
            crate::kagan::actions::ToggleRightSidebar,
            Some("RightDrawer"),
        ),
        KeyBinding::new("escape", DismissToast, Some(super::toast::CONTEXT)),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            kg_kit::component::input::SelectAll,
            Some(NAV_CONTEXT),
        ),
        KeyBinding::new(COPY, kg_kit::component::input::Copy, Some(NAV_CONTEXT)),
        KeyBinding::new("j", super::review::NextFile, Some(NAV_CONTEXT)),
        KeyBinding::new("k", super::review::PrevFile, Some(NAV_CONTEXT)),
        KeyBinding::new("n", super::review::NextChange, Some(NAV_CONTEXT)),
        KeyBinding::new("p", super::review::PrevChange, Some(NAV_CONTEXT)),
        KeyBinding::new("v", super::review::ToggleViewed, Some(NAV_CONTEXT)),
        KeyBinding::new(
            "escape",
            super::review::CloseReview,
            Some(super::review::CONTEXT),
        ),
    ]
}

fn comment_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("up", super::review::PrevLine, Some(NAV_CONTEXT)),
        KeyBinding::new("down", super::review::NextLine, Some(NAV_CONTEXT)),
        KeyBinding::new("shift-up", super::review::ExtendPrevLine, Some(NAV_CONTEXT)),
        KeyBinding::new(
            "shift-down",
            super::review::ExtendNextLine,
            Some(NAV_CONTEXT),
        ),
        KeyBinding::new("c", super::review::AddComment, Some(NAV_CONTEXT)),
    ]
}

// A comment's own box types the review's letters and keeps its arrows: the draft's context sits
// deeper than the patch's, so these suppress the gutter's keys without hiding them elsewhere.
fn draft_bindings() -> Vec<KeyBinding> {
    [
        "c",
        "j",
        "k",
        "n",
        "p",
        "v",
        "up",
        "down",
        "shift-up",
        "shift-down",
    ]
    .into_iter()
    .map(|chord| KeyBinding::new(chord, NoAction, Some(super::review::DRAFT)))
    .collect()
}

fn tree_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new(
            "up",
            super::review::tree::Up,
            Some(super::review::tree::CONTEXT),
        ),
        KeyBinding::new(
            "down",
            super::review::tree::Down,
            Some(super::review::tree::CONTEXT),
        ),
        KeyBinding::new(
            "left",
            super::review::tree::Left,
            Some(super::review::tree::CONTEXT),
        ),
        KeyBinding::new(
            "right",
            super::review::tree::Right,
            Some(super::review::tree::CONTEXT),
        ),
        KeyBinding::new(
            "home",
            super::review::tree::Home,
            Some(super::review::tree::CONTEXT),
        ),
        KeyBinding::new(
            "end",
            super::review::tree::End,
            Some(super::review::tree::CONTEXT),
        ),
        KeyBinding::new(
            "enter",
            super::review::tree::Open,
            Some(super::review::tree::CONTEXT),
        ),
    ]
}

// Keeps the saved watch alive for the app's lifetime.
struct ChordWatch {
    _watch: Subscription,
    _keymap: Option<Task<()>>,
}
impl Global for ChordWatch {}

pub(crate) fn install_keys(cx: &mut App) {
    super::menus::bind(cx);
    super::update::bind(cx);
    cx.bind_keys(contextual_bindings());
    cx.bind_keys(sidebar::bindings());
    cx.bind_keys(super::skills::bindings());
    cx.bind_keys(super::archived::bindings());
    cx.bind_keys(super::shown::bindings());
    cx.bind_keys(super::automations::bindings());
    cx.bind_keys(super::design::bindings());
    cx.bind_keys(settings::bindings());
    cx.bind_keys(settings::project::bindings());
    cx.bind_keys(super::changes::bindings());
    cx.bind_keys(super::plugin_actions::bindings());
    cx.bind_keys(super::right::bindings());
    cx.bind_keys(super::picker::bindings());
    cx.bind_keys(super::surface::bindings());
    cx.bind_keys(screen_bindings());
    cx.bind_keys(comment_bindings());
    cx.bind_keys(draft_bindings());
    let host = HostClient::global(cx);
    let mut applied = host.keymap(cx);
    cx.bind_keys(chord_bindings(&applied, cx));
    super::menus::refresh(cx);
    let watch = host.subscribe_workspace_app(cx, move |event, cx| {
        if !matches!(event, WorkspaceEvent::Changed) {
            return;
        }
        let keymap = HostClient::global(cx).keymap(cx);
        if keymap == applied {
            return;
        }
        let mut kept: Vec<KeyBinding> = cx
            .key_bindings()
            .borrow()
            .bindings()
            .filter(|binding| !is_chord(binding.action()) && !is_unbind(binding.action()))
            .cloned()
            .collect();
        kept.extend(chord_bindings(&keymap, cx));
        applied = keymap;
        cx.clear_key_bindings();
        cx.bind_keys(kept);
        // Plugin keys are bound against the window's keys, so they follow a changed shortcut.
        crate::plugins::rebind(cx);
        super::menus::refresh(cx);
    });
    let keymap = watch_keymap(cx);
    cx.set_global(ChordWatch {
        _watch: watch,
        _keymap: keymap,
    });
}

struct KeymapWatch {
    watcher: Watcher,
    id: WatchId,
}

impl Drop for KeymapWatch {
    fn drop(&mut self) {
        let _ = self.watcher.unwatch(self.id);
    }
}

// The keymap file is the store, so an edit outside the window lands without a restart. The file is
// written by rename, so a reader never sees half of one.
fn watch_keymap(cx: &mut App) -> Option<Task<()>> {
    let dir: PathBuf = HostClient::global(cx).data_dir(cx)?;
    let path = keymap_file(&dir);
    Some(cx.spawn(async move |cx| {
        let watcher = Watcher::new();
        let mut armed: Option<KeymapWatch> = None;
        let mut watching_dir = true;
        loop {
            let _ = armed.take();
            let target = if watching_dir {
                dir.clone()
            } else {
                let Some(parent) = dir.parent() else {
                    return;
                };
                parent.to_path_buf()
            };
            let opened = cx
                .background_spawn(async move {
                    let root = crate::theme::watch::root_handle(&target)?;
                    Folder::open(&root, Path::new(""), &target)
                })
                .await;
            let folder = match opened {
                Ok(folder) => folder,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound && watching_dir => {
                    watching_dir = false;
                    continue;
                }
                Err(_) => return,
            };
            let (sender, events) = async_channel::unbounded();
            let Ok(id) = watcher.clone().watch_folder(folder, move |event| {
                let _ = sender.try_send(event);
            }) else {
                return;
            };
            armed = Some(KeymapWatch {
                watcher: watcher.clone(),
                id,
            });
            let exists = cx
                .background_spawn({
                    let dir = dir.clone();
                    async move { dir.is_dir() }
                })
                .await;
            if !watching_dir && exists {
                watching_dir = true;
                continue;
            }
            while let Ok(event) = events.recv().await {
                if watching_dir {
                    if event.path == dir && event.kind == FolderEventKind::Removed {
                        watching_dir = false;
                        break;
                    }
                    if event.path == path
                        && cx
                            .update(|cx| HostClient::global(cx).reload_keymap(cx))
                            .is_err()
                    {
                        return;
                    }
                } else if event.path == dir {
                    let created = cx
                        .background_spawn({
                            let dir = dir.clone();
                            async move { dir.is_dir() }
                        })
                        .await;
                    if created {
                        watching_dir = true;
                        break;
                    }
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests;
