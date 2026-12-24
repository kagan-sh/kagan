use gpui::{App, KeyBinding, Keystroke, Window};
use kg_domain::{SHORTCUTS, ShortcutScope};

fn is_use_built_in(action: &str) -> bool {
    matches!(
        action,
        "kagan::UseBuiltInSidebar" | "kagan::UseBuiltInReview" | "kagan::UseBuiltInChat"
    )
}

fn is_window_binding(binding: &KeyBinding) -> bool {
    let action = binding.action();
    SHORTCUTS
        .iter()
        .any(|shortcut| shortcut.action == action.name() && shortcut.scope == ShortcutScope::Window)
        || kg_domain::FIXED_KEYS
            .iter()
            .any(|key| key.action == action.name())
        || action.as_any().is::<crate::run_command::RunCommand>()
}

fn host_modifier(keystroke: &Keystroke) -> bool {
    if cfg!(target_os = "macos") {
        keystroke.modifiers.platform
    } else {
        keystroke.modifiers.control && keystroke.modifiers.shift
    }
}

fn is_host_chord(keystroke: &Keystroke, window: &Window, cx: &App) -> bool {
    let context = window.context_stack();
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let host_modifier = host_modifier(keystroke);
    keymap.bindings().any(|binding| {
        if !is_window_binding(binding)
            || binding
                .predicate()
                .is_some_and(|predicate| predicate.depth_of(&context).is_none())
        {
            return false;
        }
        let keys = binding.keystrokes();
        keys.len() == 1
            && keystroke.should_match(&keys[0])
            && (host_modifier || is_use_built_in(binding.action().name()))
    })
}

pub(crate) fn page_host_key(keystroke: Keystroke, window: &mut Window, cx: &mut App) -> bool {
    if !is_host_chord(&keystroke, window, cx) {
        return false;
    }
    window.dispatch_keystroke(keystroke, cx)
}
