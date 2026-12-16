use gpui_kit::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction, Subscription,
    Unbind, Window, is_unbind,
};
use kg_core::{Workspace, keymap_file};
use kg_domain::{KeyPlatform, Keymap, SHORTCUTS, ShortcutScope, expand_secondary};

use super::{
    CONTEXT, CloseCustomCommand, DismissLeftOverlay, DismissRightOverlay, DismissToast, settings,
    sidebar,
};
use crate::terminal;

const COPY: &str = if cfg!(target_os = "macos") {
    "cmd-c"
} else {
    "ctrl-shift-c"
};
pub(crate) const NAV_CONTEXT: &str = "ReviewNav";
// A composer card closes on Tab instead of walking out and leaving itself open.
pub(crate) const CHAT_MENU: &str = "ChatMenu";
const INSPECTOR: &str = "inspector::ToggleInspector";

fn contextual_bindings() -> Vec<KeyBinding> {
    terminal_bindings()
        .into_iter()
        .chain(tree_bindings())
        // The list keeps the keyboard until Escape: Tab must not walk out and leave it open.
        .chain(super::ask_card::bindings())
        .chain([
            KeyBinding::new(
                "enter",
                super::commands::SavedPromptEnter,
                Some(super::commands::saved::CONTEXT),
            ),
            KeyBinding::new("tab", super::commands::LayerNext, Some("CommandList")),
            KeyBinding::new(
                "shift-tab",
                super::commands::LayerPrevious,
                Some("CommandList"),
            ),
            KeyBinding::new("tab", super::usage::Next, Some(super::usage::CONTEXT)),
            KeyBinding::new(
                "shift-tab",
                super::usage::Previous,
                Some(super::usage::CONTEXT),
            ),
            KeyBinding::new("tab", NoAction, Some(CHAT_MENU)),
            KeyBinding::new("shift-tab", NoAction, Some(CHAT_MENU)),
            KeyBinding::new("enter", super::chat::PickComposerRow, Some(CHAT_MENU)),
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

pub(crate) fn chord_for(action: &str, keymap: &Keymap, platform: KeyPlatform) -> String {
    // An empty saved chord is a shortcut the person took the key off. A saved chord that does not
    // parse would panic when bound, and one a fixed key owns can never run, so both count as no
    // override; Settings says so on the row. A saved chord reads as kagan writes one, so
    // `secondary` is Ctrl+Shift and `primary` is Ctrl off macOS.
    if let Some(saved) = keymap.binding(action).filter(|saved| {
        saved.is_empty()
            || (saved
                .split_whitespace()
                .all(|key| kg_core::parse_key(&expand_secondary(key, platform)).is_ok())
                && kg_core::fixed_owner(saved, platform).is_none())
    }) {
        return expand_secondary(saved, platform);
    }
    kg_domain::default_chord(action, platform).unwrap_or_default()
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
                        eprintln!("kg: could not bind shortcut {}: {error}", shortcut.action);
                        None
                    }
                }
            })
        })
        .collect()
}

fn shortcut_chords(keymap: &Keymap) -> Vec<String> {
    SHORTCUTS
        .iter()
        .map(|shortcut| chord_for(shortcut.name, keymap, KeyPlatform::host()))
        .filter(|chord| !chord.is_empty())
        .collect()
}

// A binding with no context ranks deeper than the window's, and the kit's development inspector
// binds one: off macOS it takes Ctrl+Shift+I, the chord saved prompts answer to, so the list never
// opened from inside a panel. A shortcut keeps its chord; the inspector keeps every other one.
fn inspector_unbinds(chords: &[String], cx: &App) -> Vec<KeyBinding> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let holds = |chord: &str| {
        let keys = kg_plugins::keys::text_sequence(chord, KeyPlatform::host());
        keymap.bindings().any(|binding| {
            binding.predicate().is_none()
                && binding.action().name() == INSPECTOR
                && kg_plugins::keys::sequence(binding) == keys
        })
    };
    chords
        .iter()
        .filter(|chord| holds(chord))
        .filter_map(|chord| bind(chord, Box::new(Unbind(INSPECTOR.into())), None, cx).ok())
        .collect()
}

pub(crate) fn is_chord(action: &dyn Action) -> bool {
    let name = action.name();
    SHORTCUTS.iter().any(|shortcut| shortcut.action == name)
}

fn is_use_built_in(action: &str) -> bool {
    matches!(
        action,
        "kagan::UseBuiltInSidebar" | "kagan::UseBuiltInReview" | "kagan::UseBuiltInChat"
    )
}

fn is_window_binding(binding: &KeyBinding) -> bool {
    let action = binding.action();
    is_chord(action)
        || kg_domain::FIXED_KEYS
            .iter()
            .any(|key| key.action == action.name())
        || action.as_any().is::<kg_plugins::RunCommand>()
}

fn is_host_chord(keystroke: &Keystroke, window: &Window, cx: &App) -> bool {
    let host_modifier = if cfg!(target_os = "macos") {
        keystroke.modifiers.platform
    } else {
        keystroke.modifiers.control && keystroke.modifiers.shift
    };
    let context = window.context_stack();
    let keymap = cx.key_bindings();
    keymap.borrow().bindings().any(|binding| {
        if !is_window_binding(binding)
            || binding
                .predicate()
                .is_some_and(|predicate| predicate.depth_of(&context).is_none())
        {
            return false;
        }
        let Some(first) = binding.keystrokes().first() else {
            return false;
        };
        keystroke.should_match(first) && (host_modifier || is_use_built_in(binding.action().name()))
    })
}

fn continues_pending(keystroke: &Keystroke, window: &Window, cx: &App) -> bool {
    let Some(pending) = window.pending_input_keystrokes() else {
        return false;
    };
    let mut input = pending.to_vec();
    input.push(keystroke.clone());
    let context = window.context_stack();
    let keymap = cx.key_bindings();
    let (bindings, pending) = keymap.borrow().bindings_for_input(&input, &context);
    pending || !bindings.is_empty()
}

pub(crate) fn page_host_key(keystroke: Keystroke, window: &mut Window, cx: &mut App) -> bool {
    if !is_host_chord(&keystroke, window, cx) && !continues_pending(&keystroke, window, cx) {
        return false;
    }
    let _ = window.dispatch_keystroke(keystroke, cx);
    true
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
            super::CloseActivityLog,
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
            super::StartNextField,
            Some(super::start::START_CONTEXT),
        ),
        KeyBinding::new(
            "shift-tab",
            super::StartPreviousField,
            Some(super::start::START_CONTEXT),
        ),
        KeyBinding::new("enter", NoAction, Some(super::start::CONTROLS_CONTEXT)),
        KeyBinding::new("escape", super::ToggleRightSidebar, Some("RightDrawer")),
        KeyBinding::new("escape", DismissToast, Some(super::toast::CONTEXT)),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            gpui_kit::component::input::SelectAll,
            Some(NAV_CONTEXT),
        ),
        KeyBinding::new(COPY, gpui_kit::component::input::Copy, Some(NAV_CONTEXT)),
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
}
impl Global for ChordWatch {}

pub(crate) fn install_keys(cx: &mut App) {
    super::menus::bind(cx);
    super::update::bind(cx);
    cx.bind_keys(contextual_bindings());
    cx.bind_keys(sidebar::bindings());
    cx.bind_keys(super::skills::bindings());
    cx.bind_keys(super::archived::bindings());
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
    let workspace = Workspace::global(cx);
    let mut applied = workspace.read(cx).keymap().clone();
    let mut bindings = chord_bindings(&applied, cx);
    bindings.extend(inspector_unbinds(&shortcut_chords(&applied), cx));
    cx.bind_keys(bindings);
    super::menus::refresh(cx);
    let watch = cx.observe(&workspace, move |workspace, cx| {
        let keymap = workspace.read(cx).keymap().clone();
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
        kept.extend(inspector_unbinds(&shortcut_chords(&keymap), cx));
        applied = keymap;
        cx.clear_key_bindings();
        cx.bind_keys(kept);
        // Plugin keys are bound against the window's keys, so they follow a changed shortcut.
        crate::plugins::rebind(cx);
        super::menus::refresh(cx);
    });
    cx.set_global(ChordWatch { _watch: watch });
    watch_keymap(cx);
}

// The keymap file is the store, so an edit outside the window lands without a restart. The file is
// written by rename, so a reader never sees half of one.
fn watch_keymap(cx: &mut App) {
    let workspace = Workspace::global(cx);
    let path = keymap_file(workspace.read(cx).data_dir());
    let workspace = workspace.downgrade();
    let mut last = file_stamp(&path);
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let now = file_stamp(&path);
            if now == last {
                continue;
            }
            last = now;
            if workspace.update(cx, Workspace::reload_keymap).is_err() {
                return;
            }
        }
    })
    .detach();
}

fn file_stamp(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

// A binding for a key known only at run time, read the way this host spells it. GPUI's
// `KeyBinding::new` panics on a key it cannot parse, such as `secondary-` without a host. `None`
// binds in every context.
pub(crate) fn bind(
    key: &str,
    action: Box<dyn Action>,
    context: Option<&str>,
    cx: &App,
) -> Result<KeyBinding, String> {
    let context = context
        .map(KeyBindingContextPredicate::parse)
        .transpose()
        .map_err(|error| error.to_string())?;
    KeyBinding::load(key, action, context.map(Into::into), false, None, cx)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
