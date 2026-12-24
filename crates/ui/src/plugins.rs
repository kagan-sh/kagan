use async_channel::Sender;
use gpui::{App, AppContext as _, Context, Entity, Global, KeyBinding, is_unbind};
use kg_domain::{KeyPlatform, PluginId, conflict};
use kg_plugins::keys::Taken;
use kg_plugins::{CommandWhen, HostWindow, PluginHost, PluginHostHandle, StoreRemoveResult};

use crate::kagan::actions::CONTEXT;

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json)]
pub(crate) struct RunCommand {
    plugin: PluginId,
    command: String,
}

impl RunCommand {
    #[must_use]
    pub(crate) fn new(plugin: PluginId, command: String) -> Self {
        Self { plugin, command }
    }

    #[must_use]
    pub(crate) fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    #[must_use]
    pub(crate) fn command(&self) -> &str {
        &self.command
    }
}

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

pub(crate) struct PluginNotify {
    generation: u64,
}

struct PluginNotifyGlobal(Entity<PluginNotify>);
impl Global for PluginNotifyGlobal {}

pub(crate) fn notify_entity(cx: &mut App) -> Entity<PluginNotify> {
    if let Some(global) = cx.try_global::<PluginNotifyGlobal>() {
        return global.0.clone();
    }
    let entity = cx.new(|_| PluginNotify { generation: 0 });
    let weak = entity.downgrade();
    let changes = kg_plugins::subscribe_changes();
    cx.spawn(async move |cx| {
        while changes.recv().await.is_ok() {
            if weak
                .update(cx, |state, cx| {
                    state.generation += 1;
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    cx.set_global(PluginNotifyGlobal(entity.clone()));
    entity
}

pub(crate) enum UiCommand {
    DropPages(PluginId),
    Refresh,
    OpenUrl(String),
    ClipboardPng(Vec<u8>),
    RemoveStore {
        id: [u8; 16],
        done: Box<dyn FnOnce(StoreRemoveResult) + Send>,
    },
}

struct PluginDispatch(Sender<UiCommand>);
impl Global for PluginDispatch {}

pub(crate) fn install_dispatch(cx: &mut App) -> Sender<UiCommand> {
    let (sender, receiver) = async_channel::unbounded::<UiCommand>();
    cx.set_global(PluginDispatch(sender.clone()));
    cx.spawn(async move |cx| {
        while let Ok(command) = receiver.recv().await {
            cx.update(|cx| match command {
                UiCommand::DropPages(plugin) => crate::kagan::drop_web_panel(&plugin, cx),
                UiCommand::Refresh => cx.refresh_windows(),
                UiCommand::OpenUrl(url) => cx.open_url(&url),
                UiCommand::ClipboardPng(bytes) => {
                    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
                }
                UiCommand::RemoveStore { id, done } => {
                    kg_webview::remove_data_store(&id, move |result| {
                        done(match result {
                            Ok(()) => StoreRemoveResult::Removed,
                            Err(kg_webview::Error::DataStoreInUse) => StoreRemoveResult::InUse,
                            Err(error) => StoreRemoveResult::Failed(error.to_string()),
                        });
                    });
                }
            });
        }
    })
    .detach();
    sender
}

pub(crate) fn send(dispatch: &Sender<UiCommand>, command: UiCommand) {
    let _ = dispatch.try_send(command);
}

pub(crate) fn dispatch_remove_store(
    dispatch: &Sender<UiCommand>,
    id: [u8; 16],
    done: Box<dyn FnOnce(StoreRemoveResult) + Send>,
) {
    send(dispatch, UiCommand::RemoveStore { id, done });
}

struct Bindings {
    host: PluginHostHandle,
    keys: Vec<(PluginId, String, String, CommandWhen)>,
    refused: Vec<Refused>,
    _subscription: gpui::Subscription,
}

#[derive(Clone)]
pub(crate) struct Refused {
    pub(crate) action: String,
    pub(crate) key: String,
    pub(crate) why: Why,
}

#[derive(Clone)]
pub(crate) enum Why {
    Taken(String),
    Unreadable(String),
}

struct PluginBindings {
    bindings: Entity<Bindings>,
}
impl Global for PluginBindings {}

pub(crate) fn init(cx: &mut App) {
    let notify = notify_entity(cx);
    crate::theme::follow_plugins(cx);
    let dispatch = match cx.try_global::<PluginDispatch>() {
        Some(dispatch) => dispatch.0.clone(),
        None => install_dispatch(cx),
    };
    let Some(host) = PluginHost::try_global(cx) else {
        return;
    };
    let changed = notify.clone();
    host.set_changed_hook(move |cx| {
        let Some(app) = cx.downcast_mut::<gpui::App>() else {
            return false;
        };
        changed.update(app, |state, cx| {
            state.generation += 1;
            cx.notify();
        });
        true
    });
    host.set_window_keys(window_keys(cx));
    let drop_dispatch = dispatch.clone();
    host.update(cx, |host, _| {
        host.set_drop_pages(std::sync::Arc::new(move |plugin, _stores| {
            send(&drop_dispatch, UiCommand::DropPages(plugin.clone()));
        }));
    });
    let clipboard_dispatch = dispatch.clone();
    host.set_clipboard_png(move |_, bytes| {
        send(&clipboard_dispatch, UiCommand::ClipboardPng(bytes));
        Ok(())
    });
    let open_dispatch = dispatch.clone();
    host.set_open_url(move |url| {
        send(&open_dispatch, UiCommand::OpenUrl(url.to_owned()));
    });
    let refresh_dispatch = dispatch.clone();
    host.set_refresh(move || {
        send(&refresh_dispatch, UiCommand::Refresh);
    });
    kg_plugins::set_store_remover(cx, move |id, done| {
        dispatch_remove_store(&dispatch, id, done);
    });
    if cx.try_global::<PluginBindings>().is_some() {
        return;
    }
    let bindings = cx.new(|cx| {
        let subscription = cx.observe(&notify, |this: &mut Bindings, _, cx| {
            let host = this.host.clone();
            this.refresh(&host, cx);
        });
        let mut this = Bindings {
            host: host.clone(),
            keys: Vec::new(),
            refused: Vec::new(),
            _subscription: subscription,
        };
        this.refresh(&host, cx);
        this
    });
    cx.set_global(PluginBindings { bindings });
}

pub(crate) fn rebind(cx: &mut App) {
    if let Some(host) = PluginHost::try_global(cx) {
        host.set_window_keys(window_keys(cx));
    }
    let Some(bindings) = cx
        .try_global::<PluginBindings>()
        .map(|global| global.bindings.clone())
    else {
        return;
    };
    bindings.update(cx, Bindings::rebind);
}

pub(crate) fn refused(cx: &App) -> Vec<Refused> {
    cx.try_global::<PluginBindings>()
        .map_or_default(|global| global.bindings.read(cx).refused.clone())
}

impl Bindings {
    fn refresh(&mut self, host: &PluginHostHandle, cx: &mut Context<Self>) {
        let mut commands = host.read(cx).commands();
        // A key the person saved wins over any manifest's, whatever the plugin order.
        commands.sort_by_key(|command| command.source);
        let keys = commands
            .into_iter()
            .filter_map(|command| {
                command.key.as_deref().map(|key| {
                    (
                        command.plugin.clone(),
                        command.id.clone(),
                        key.to_owned(),
                        command.when,
                    )
                })
            })
            .collect::<Vec<_>>();
        if keys == self.keys {
            return;
        }
        self.keys = keys;
        self.rebind(cx);
    }

    fn rebind(&mut self, cx: &mut Context<Self>) {
        let mut taken = window_keys(cx);
        let mut bindings: Vec<KeyBinding> = cx
            .key_bindings()
            .borrow()
            .bindings()
            .filter(|binding| !binding.action().as_any().is::<RunCommand>())
            .cloned()
            .collect();
        let mut refused = Vec::new();
        for (plugin, command, key, when) in &self.keys {
            let action = format!("{plugin}:{command}");
            let refuse = |why| {
                (
                    plugin.clone(),
                    command.clone(),
                    Refused {
                        action: action.clone(),
                        key: key.clone(),
                        why,
                    },
                )
            };
            let binding = match crate::kagan::bind(
                key,
                Box::new(RunCommand::new(plugin.clone(), command.clone())),
                Some(&binding_context(*when)),
                cx,
            ) {
                Ok(binding) => binding,
                Err(error) => {
                    refused.push(refuse(Why::Unreadable(error)));
                    continue;
                }
            };
            let keys = sequence(&binding);
            if let Some(by) = conflict(&taken, &keys) {
                refused.push(refuse(Why::Taken(by)));
            } else {
                taken.push((keys, action));
                bindings.push(binding);
            }
        }
        cx.clear_key_bindings();
        cx.bind_keys(bindings);
        for (plugin, command, refused) in &refused {
            let message = match &refused.why {
                Why::Taken(by) => format!(
                    "command {command} is not bound to {}: {by} takes that key",
                    refused.key
                ),
                Why::Unreadable(error) => format!(
                    "command {command} is not bound to {}: kagan cannot read that key: {error}",
                    refused.key
                ),
            };
            self.host
                .update(&mut **cx, |host, cx| host.report(plugin, &message, cx));
        }
        self.refused = refused.into_iter().map(|(_, _, refused)| refused).collect();
    }
}

pub(crate) const THREAD: &str = "thread";
pub(crate) const PROJECT: &str = "project";

fn binding_context(when: CommandWhen) -> String {
    match when {
        CommandWhen::Always => CONTEXT.to_owned(),
        CommandWhen::Thread => format!("{CONTEXT} && {THREAD} == true"),
        CommandWhen::Project => format!("{CONTEXT} && {PROJECT} == true"),
    }
}

pub(crate) fn host_window(id: gpui::WindowId) -> HostWindow {
    HostWindow::new(id.as_u64())
}
