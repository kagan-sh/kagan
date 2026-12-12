use std::collections::{HashSet, VecDeque};

use agent_client_protocol::Responder;
use agent_client_protocol::v1::schema::{
    PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
};
use kg_domain::ToolKind;

use super::AcpEvent;
use super::map;

const KAGAN_MCP_PREFIX: &str = "mcp__kagan__";

#[derive(Default)]
pub(super) struct Asking {
    queue: VecDeque<Held>,
    grants: HashSet<(Option<ToolKind>, String)>,
}

struct Held {
    answer: async_channel::Receiver<crate::workspace::Reply>,
    responder: Responder<RequestPermissionResponse>,
    grant_key: Option<(Option<ToolKind>, String)>,
    allow_always_ids: Vec<String>,
}

impl Asking {
    pub(super) fn opening(
        &mut self,
    ) -> Option<&mut async_channel::Receiver<crate::workspace::Reply>> {
        self.queue.front_mut().map(|held| &mut held.answer)
    }

    pub(super) fn answered(
        &mut self,
        answer: Result<crate::workspace::Reply, async_channel::RecvError>,
    ) {
        let Some(asking) = self.queue.pop_front() else {
            return;
        };
        let response = match answer {
            Ok(reply) => {
                if asking.allow_always_ids.contains(&reply.option)
                    && let Some(key) = asking.grant_key
                {
                    self.grants.insert(key);
                }
                selected(reply.option)
            }
            Err(_) => cancelled(),
        };
        let _ = asking.responder.respond(response);
    }

    pub(super) fn cancel(&mut self) {
        for asking in self.queue.drain(..) {
            let _ = asking.responder.respond(cancelled());
        }
    }

    pub(super) async fn ask(
        &mut self,
        request: RequestPermissionRequest,
        responder: Responder<RequestPermissionResponse>,
        events: &async_channel::Sender<AcpEvent>,
    ) {
        let options = map::options(&request.options);
        if options.is_empty() {
            let _ = responder.respond(cancelled());
            return;
        }
        let tool = map::tool_delta(
            request.tool_call.tool_call_id.to_string(),
            &request.tool_call.fields,
        );
        let grant_key = grant_key(&tool);
        if let Some(allow_id) = self.auto_allow_option(&tool, grant_key.as_ref(), &request.options)
        {
            let _ = responder.respond(selected(allow_id));
            return;
        }
        let allow_always_ids = request
            .options
            .iter()
            .filter(|option| option.kind == PermissionOptionKind::AllowAlways)
            .map(|option| option.option_id.to_string())
            .collect();
        let (answer, answered) = async_channel::bounded(1);
        if events
            .send(AcpEvent::Permission {
                tool,
                options,
                answer,
            })
            .await
            .is_err()
        {
            let _ = responder.respond(cancelled());
            return;
        }
        self.queue.push_back(Held {
            answer: answered,
            responder,
            grant_key,
            allow_always_ids,
        });
    }

    fn auto_allow_option(
        &self,
        tool: &kg_domain::ToolCall,
        grant_key: Option<&(Option<ToolKind>, String)>,
        options: &[PermissionOption],
    ) -> Option<String> {
        let is_kagan_mcp = tool
            .name
            .as_deref()
            .is_some_and(|name| name.starts_with(KAGAN_MCP_PREFIX));
        let granted = grant_key.is_some_and(|key| self.grants.contains(key));
        if is_kagan_mcp || granted {
            allow_option(options)
        } else {
            None
        }
    }
}

fn allow_option(options: &[PermissionOption]) -> Option<String> {
    options
        .iter()
        .find(|option| option.kind == PermissionOptionKind::AllowOnce)
        .or_else(|| {
            options
                .iter()
                .find(|option| option.kind == PermissionOptionKind::AllowAlways)
        })
        .map(|option| option.option_id.to_string())
}

fn grant_key(tool: &kg_domain::ToolCall) -> Option<(Option<ToolKind>, String)> {
    let scope = tool
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some((tool.kind, scope.to_owned()))
}

fn selected(option: String) -> RequestPermissionResponse {
    RequestPermissionResponse::new(RequestPermissionOutcome::Selected(
        SelectedPermissionOutcome::new(PermissionOptionId::new(option)),
    ))
}

fn cancelled() -> RequestPermissionResponse {
    RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled)
}

#[cfg(test)]
mod tests {
    use agent_client_protocol::v1::schema::{
        PermissionOption, PermissionOptionId, PermissionOptionKind,
    };
    use kg_domain::{ToolCall, ToolKind};

    use super::{Asking, grant_key};

    fn options() -> Vec<PermissionOption> {
        vec![
            PermissionOption::new(
                PermissionOptionId::new("allow_once"),
                "Allow once",
                PermissionOptionKind::AllowOnce,
            ),
            PermissionOption::new(
                PermissionOptionId::new("allow_always"),
                "Allow for session",
                PermissionOptionKind::AllowAlways,
            ),
        ]
    }

    fn call(name: &str, kind: Option<ToolKind>) -> ToolCall {
        ToolCall {
            id: "call_1".into(),
            name: Some(name.into()),
            kind,
            title: None,
            status: None,
            input: None,
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        }
    }

    #[test]
    fn auto_allows_kagan_mcp_and_caches_session_grants() {
        let mut asking = Asking::default();
        let opts = options();

        let mcp_call = call("mcp__kagan__thread_list", Some(ToolKind::Other));
        assert_eq!(
            asking.auto_allow_option(&mcp_call, grant_key(&mcp_call).as_ref(), &opts),
            Some("allow_once".into())
        );

        let bash_call = call("bash", Some(ToolKind::Execute));
        let key = grant_key(&bash_call).unwrap();
        assert_eq!(
            asking.auto_allow_option(&bash_call, Some(&key), &opts),
            None
        );

        asking.grants.insert(key.clone());
        assert_eq!(
            asking.auto_allow_option(&bash_call, Some(&key), &opts),
            Some("allow_once".into())
        );
    }
}
