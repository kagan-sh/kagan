use gpui::Context;
use kg_domain::{Event, PluginId};

use super::PluginHost;
use crate::ask::post;
use crate::event_data;
use crate::jobs::Job;

impl PluginHost {
    pub(crate) fn has_event_subscriber(&self, kind: &str) -> bool {
        self.active.values().any(|active| active.subscribes(kind))
    }

    fn deliver_event(
        &mut self,
        event: &Event,
        project_id: &kg_domain::ProjectId,
        cx: &mut Context<Self>,
    ) {
        let kind = event.kind.type_name();
        let plugins: Vec<PluginId> = self
            .active
            .iter()
            .filter(|(_, active)| active.subscribes(kind))
            .map(|(id, _)| id.clone())
            .collect();
        if plugins.is_empty() {
            return;
        }
        let data = event_data(&event.kind);
        let job = Job::Event {
            type_name: kind,
            thread_id: &event.thread_id,
            project_id,
            data: &data,
        };
        for plugin in plugins {
            post(self, &plugin, &job, cx);
        }
    }

    pub(crate) fn deliver_workspace_event(
        &self,
        event: &kg_core::WorkspaceEvent,
        cx: &mut Context<Self>,
    ) {
        let kg_core::WorkspaceEvent::Event { event, project_id } = event else {
            return;
        };
        if !self.has_event_subscriber(event.kind.type_name()) {
            return;
        }
        let (event, project_id) = (event.clone(), project_id.clone());
        cx.spawn(async move |host, cx| {
            let _ = host.update(cx, |host, cx| host.deliver_event(&event, &project_id, cx));
        })
        .detach();
    }
}
