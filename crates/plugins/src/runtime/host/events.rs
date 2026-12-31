use kg_domain::{Event, EventKind, Link, PluginId, ProjectId, Role};
use serde_json::{Value, json};

use super::{HostCx, PluginHost};
use crate::ask::post;
use crate::event_data;
use crate::jobs::Job;

const ASSISTANT_CAP: usize = 64 * 1024;

#[derive(Default)]
pub(crate) struct LastAssistant {
    text: String,
    seq: u64,
    message_id: Option<String>,
}

impl LastAssistant {
    fn record(&mut self, seq: u64, text: &str, message_id: Option<&str>) {
        let starts = match (&self.message_id, message_id) {
            (_, Some(id)) => self.message_id.as_deref() != Some(id),
            (Some(_), None) => true,
            (None, None) => self.seq == 0,
        };
        if starts {
            self.text.clear();
            self.message_id = message_id.map(str::to_owned);
        }
        let room = ASSISTANT_CAP.saturating_sub(self.text.len());
        let end = char_boundary(text, room);
        self.text.push_str(&text[..end]);
        self.seq = seq;
    }
}

fn char_boundary(text: &str, limit: usize) -> usize {
    let mut end = limit.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

impl PluginHost {
    pub(crate) fn has_event_subscriber(&self, kind: &str) -> bool {
        self.active.values().any(|active| active.subscribes(kind))
    }

    fn track_event(&mut self, event: &Event) -> Option<LastAssistant> {
        match &event.kind {
            EventKind::TurnStarted
            | EventKind::Archived
            | EventKind::Deleted
            | EventKind::Message {
                role: Role::User, ..
            } => {
                self.turn_assistant.remove(&event.thread_id);
                None
            }
            EventKind::Message {
                role: Role::Agent,
                text,
                message_id,
                ..
            } => {
                self.turn_assistant
                    .entry(event.thread_id.clone())
                    .or_default()
                    .record(event.seq, text, message_id.as_deref());
                None
            }
            EventKind::TurnEnded { .. } => self.turn_assistant.remove(&event.thread_id),
            _ => None,
        }
    }

    fn event_payload(&mut self, event: &Event, last: Option<LastAssistant>) -> Value {
        let mut data = event_data(&event.kind);
        if let (Some(last), EventKind::TurnEnded { .. }) = (last, &event.kind)
            && !last.text.is_empty()
            && self
                .workspace
                .read(|workspace, _| {
                    workspace
                        .thread(&event.thread_id)
                        .is_some_and(|thread| thread.record().link == Link::Acp)
                })
                .unwrap_or(false)
            && let Some(fields) = data.as_object_mut()
        {
            fields.insert(
                "lastAssistantMessage".into(),
                json!({ "text": last.text, "seq": last.seq }),
            );
        }
        data
    }

    fn deliver_event(
        &mut self,
        event: &Event,
        project_id: &ProjectId,
        data: &Value,
        cx: &mut HostCx,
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
        let job = Job::Event {
            type_name: kind,
            thread_id: Some(&event.thread_id),
            project_id: Some(project_id),
            data,
        };
        for plugin in plugins {
            post(self, &plugin, &job, cx);
        }
    }

    pub fn deliver_panel_closed(&mut self, plugin: &PluginId, panel: &str, cx: &mut HostCx) {
        if !self
            .active
            .get(plugin)
            .is_some_and(|active| active.subscribes("panel.closed"))
        {
            return;
        }
        let data = json!({ "panelId": panel });
        let job = Job::Event {
            type_name: "panel.closed",
            thread_id: None,
            project_id: None,
            data: &data,
        };
        post(self, plugin, &job, cx);
    }

    pub(crate) fn deliver_workspace_event(
        &mut self,
        event: &Event,
        project_id: &ProjectId,
        cx: &mut HostCx,
    ) {
        let last = self
            .has_event_subscriber("turn.ended")
            .then(|| self.track_event(event))
            .flatten();
        if !self.has_event_subscriber(event.kind.type_name()) {
            return;
        }
        let data = self.event_payload(event, last);
        self.deliver_event(event, project_id, &data, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::LastAssistant;

    #[test]
    fn assistant_text_keeps_the_last_named_message_and_caps_utf8_safely() {
        let mut last = LastAssistant::default();
        last.record(1, "first", Some("a"));
        last.record(2, " second", Some("a"));
        last.record(3, "other", Some("b"));
        assert_eq!(
            (last.text.as_str(), last.message_id.as_deref(), last.seq),
            ("other", Some("b"), 3)
        );
        let wide = "é".repeat(40_000);
        last.record(4, &wide, Some("c"));
        assert!(last.text.len() <= 64 * 1024);
        assert!(last.text.is_char_boundary(last.text.len()));
        assert!(last.text.chars().all(|ch| ch == 'é'));
        assert_eq!(last.seq, 4);
    }

    #[test]
    fn an_unnamed_message_after_a_named_one_starts_a_new_message() {
        let mut last = LastAssistant::default();
        last.record(1, "named", Some("a"));
        last.record(2, " next", None);
        assert_eq!(
            (last.text.as_str(), last.message_id.as_deref(), last.seq),
            (" next", None, 2)
        );
        last.record(3, " more", None);
        assert_eq!(
            (last.text.as_str(), last.message_id.as_deref(), last.seq),
            (" next more", None, 3)
        );
    }
}
