use super::Kagan;
#[cfg(feature = "desktop")]
use super::SurfaceCommit;
#[cfg(feature = "desktop")]
use crate::kagan::toast::state::{Toast, ToastCommand};

#[cfg(feature = "desktop")]
use super::{surface, web_panel};
#[cfg(feature = "desktop")]
use async_channel::Sender;
use gpui::{App, Context, Window};
#[cfg(feature = "desktop")]
use kg_domain::{PluginId, SurfaceOp};

use crate::HostClient;
#[cfg(feature = "desktop")]
use crate::run_command::RunCommand;
#[cfg(feature = "desktop")]
use kg_plugins::{Follows, HostUi, HostUiEvent, PluginHost};
#[cfg(feature = "desktop")]
use serde_json::Value;

impl Kagan {
    #[cfg(feature = "desktop")]
    pub(super) fn watch_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The plugin host starts after the UI's own setup, so the key bindings for its commands are
        // installed here, once the host exists. Installing them again does nothing.
        crate::plugins::init(cx);
        let notify = crate::plugin_notify::notify_entity(cx);
        let strip_notify = crate::plugin_notify::strip_notify_entity(cx);
        if self.slots.plugin_watch.is_none()
            && let Some(strip) = kg_plugins::PluginStrip::global(cx)
        {
            let ids = plugin_ids(strip.read(cx).items().cloned());
            self.sync_plugin_focus(&ids, cx);
            self.slots
                .host_events
                .push(cx.observe(&strip_notify, |this, _, cx| {
                    let ids = kg_plugins::PluginStrip::global(cx)
                        .map_or_default(|strip| plugin_ids(strip.read(cx).items().cloned()));
                    this.sync_plugin_focus(&ids, cx);
                    cx.notify();
                }));
        }
        if self.slots.plugin_watch.is_some() {
            return;
        }
        let Some(host) = kg_plugins::PluginHost::try_global(cx) else {
            return;
        };
        self.slots.plugin_watch = Some(cx.observe_in(&notify, window, |this, _, window, cx| {
            let host = kg_plugins::PluginHost::global(cx);
            this.activity.installing(
                host.read(cx).installing().as_deref(),
                super::activity::now(),
            );
            this.sync_slots(window, cx);
            super::settings::plugins::sync(&mut this.settings.drafts, window, cx);
            cx.notify();
        }));
        self.activity.installing(
            host.read(cx).installing().as_deref(),
            super::activity::now(),
        );
        if let Some(ui) = HostUi::global(cx) {
            let (sender, receiver) = async_channel::unbounded::<HostUiEvent>();
            ui.on_event(move |event| {
                let _ = sender.try_send(event);
            });
            let weak = cx.entity().downgrade();
            cx.spawn_in(window, async move |_, cx| {
                while let Ok(event) = receiver.recv().await {
                    if weak
                        .update_in(cx, |this, window, cx| this.host_ui(&event, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    #[cfg(feature = "desktop")]
    pub(super) fn tell_host(&self, window: &Window, cx: &mut App) {
        let Some(host) = HostUi::global(cx) else {
            return;
        };
        let thread = self.shown_thread(cx);
        let project = self.shown_project(cx);
        let follows: Vec<PluginId> = kg_plugins::contributions(cx).map_or_default(|list| {
            list.into_iter()
                .filter(|(_, ui)| {
                    ui.panels
                        .iter()
                        .any(|panel| matches!(panel.follows, Some(Follows::Thread)))
                })
                .map(|(plugin, _)| plugin)
                .collect()
        });
        let handle = crate::plugins::host_window(window.window_handle().window_id());
        let focused = window.is_window_active();
        let theme = crate::web::workbench_theme(cx);
        host.update(cx, |host, cx| {
            host.set_context(handle, thread, project, focused, &follows, cx);
            host.set_theme(theme, cx);
        });
    }
    #[cfg(feature = "desktop")]
    pub(super) fn host_ui(
        &mut self,
        event: &HostUiEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            HostUiEvent::OpenThread { id, reply } => {
                self.select(id.clone(), window, cx);
                let _ = reply.try_send(Ok(())); // A caller that gave up reads no reply.
            }
            HostUiEvent::OpenNewThread { project, reply } => {
                let opened = self.open_new_thread(project.clone(), window, cx);
                let _ = reply.try_send(opened);
            }
            HostUiEvent::OpenPanel {
                plugin,
                panel,
                props,
                reply,
            } => {
                let op = SurfaceOp::Open {
                    plugin: plugin.clone(),
                    id: panel.clone(),
                };
                Self::open_panel(
                    self,
                    op,
                    Some(props.clone()),
                    reply.clone(),
                    None,
                    window,
                    cx,
                );
            }
            HostUiEvent::Toast {
                plugin,
                message,
                action,
                reply,
            } => {
                self.show_toast(
                    Toast {
                        message: message.clone().into(),
                        action: action.as_ref().map(|action| ToastCommand {
                            plugin: plugin.clone(),
                            command: action.command.clone(),
                            label: action.label.clone().into(),
                        }),
                        undo: Vec::new(),
                    },
                    cx,
                );
                let _ = reply.try_send(Ok(()));
            }
            HostUiEvent::Comment { reply, .. } => {
                let _ = reply.try_send(Err("no plugin review is on screen".into()));
            }
            HostUiEvent::PostPage {
                plugin,
                panel,
                message,
                reply,
            } => {
                let _ = reply.try_send(web_panel::deliver(plugin, panel, message, cx));
            }
            HostUiEvent::LoadPage {
                plugin,
                panel,
                url,
                reply,
            } => {
                let _ = reply.try_send(web_panel::load(plugin, panel, url.as_deref(), cx));
            }
        }
    }

    #[cfg(feature = "desktop")]
    fn open_panel(
        kagan: &mut Kagan,
        op: SurfaceOp,
        props: Option<Value>,
        reply: Sender<Result<(), String>>,
        warm: Option<Result<(), String>>,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) {
        let step = kagan.commit(op, props, window, cx, warm);
        match step {
            Ok(SurfaceCommit::Ready(_)) => {
                let _ = reply.try_send(Ok(()));
            }
            Ok(SurfaceCommit::Paint) => {
                let entity = cx.entity();
                surface::schedule_settle(entity, window, cx, move |settled| {
                    let _ = reply.try_send(settled.map(|_| ()).map_err(|error| error.to_string()));
                });
            }
            Err(error) => {
                let _ = reply.try_send(Err(error.to_string()));
            }
        }
    }

    pub(super) fn open_new_thread(
        &mut self,
        project: Option<kg_domain::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let project = match project {
            Some(project) => {
                let listed = self
                    .sidebar
                    .read(cx)
                    .listing
                    .projects
                    .iter()
                    .any(|item| item.id == project);
                if !listed {
                    return Err(format!("project {project} does not exist"));
                }
                project
            }
            None => self
                .default_new_thread_project(cx)
                .ok_or("Add a project first.")?,
        };
        self.start.clear_ask();
        self.show_start(project, window, cx);
        Ok(())
    }

    fn default_new_thread_project(&self, cx: &App) -> Option<kg_domain::ProjectId> {
        self.sidebar
            .read(cx)
            .chosen()
            .cloned()
            .or_else(|| {
                self.shown_thread(cx)
                    .and_then(|id| self.record(&id, cx).map(|thread| thread.project_id.clone()))
            })
            .or_else(|| {
                self.sidebar
                    .read(cx)
                    .listing
                    .projects
                    .first()
                    .map(|project| project.id.clone())
            })
    }

    pub(super) fn open_thread(
        &mut self,
        id: &kg_domain::ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let listed = HostClient::global(cx)
            .thread(id, cx)
            .is_some_and(|thread| thread.visibility == kg_domain::Visibility::Visible);
        if listed {
            self.select(id.clone(), window, cx);
        }
    }

    #[cfg(feature = "desktop")]
    pub(super) fn run_command(
        &mut self,
        action: &RunCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = PluginHost::try_global(cx) else {
            return;
        };
        self.activity
            .plugin_command(&action.plugin().0, super::activity::now());
        let task = PluginHost::dispatch_command(
            &host,
            action.plugin(),
            action.command(),
            self.shown_thread(cx),
            self.shown_project(cx),
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Err(error) = task.await {
                _ = this.update(cx, |this, cx| {
                    this.note = Some(error.to_string().into());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(feature = "desktop")]
fn plugin_ids(items: impl Iterator<Item = kg_plugins::StatusItem>) -> Vec<PluginId> {
    items.map(|item| item.id).collect()
}

#[cfg(not(feature = "desktop"))]
impl Kagan {
    pub(super) fn watch_plugins(&mut self, _: &mut Window, _: &mut Context<Self>) {
        let _ = self.window;
    }

    pub(super) fn tell_host(&self, _: &Window, _: &mut App) {
        let _ = self.window;
    }

    pub(super) fn run_command(
        &mut self,
        _: &gpui::NoAction,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        let _ = self.window;
    }
}
