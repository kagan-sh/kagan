use gpui::{App, KeyBinding, is_unbind};
use kg_domain::KeyPlatform;
use kg_plugins::HostWindow;
use kg_plugins::keys::Taken;

use crate::kagan::actions::CONTEXT;
use crate::run_command::RunCommand;

#[must_use]
pub(crate) fn window_keys(cx: &App) -> Vec<Taken> {
    cx.key_bindings()
        .borrow()
        .bindings()
        .filter(|binding| !binding.action().as_any().is::<RunCommand>())
        .filter(|binding| !is_unbind(binding.action()))
        .filter(|binding| in_window(binding.predicate()))
        .map(|binding| {
            let action = binding.action().name();
            let name = kg_domain::SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.action == action)
                .map(|shortcut| shortcut.name)
                .or_else(|| {
                    kg_domain::FIXED_KEYS
                        .iter()
                        .find(|key| key.action == action)
                        .map(|key| key.name)
                });
            (sequence(binding), name.unwrap_or(action).to_owned())
        })
        .collect()
}

#[must_use]
pub(crate) fn sequence(binding: &KeyBinding) -> Vec<String> {
    let os = match KeyPlatform::host() {
        KeyPlatform::Mac => gpui::OperatingSystem::Mac,
        KeyPlatform::Windows => gpui::OperatingSystem::Windows,
        KeyPlatform::Linux => gpui::OperatingSystem::Linux,
    };
    binding
        .keystrokes()
        .iter()
        .map(|key| key.unparse(os))
        .collect()
}

fn in_window(predicate: Option<std::rc::Rc<gpui::KeyBindingContextPredicate>>) -> bool {
    predicate.is_none_or(|predicate| predicate.to_string().contains(CONTEXT))
}

pub(crate) fn host_window(id: gpui::WindowId) -> HostWindow {
    HostWindow::new(id.as_u64())
}
