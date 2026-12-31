use kg_domain::{
    APPROVE_ALL_MODE, EventKind, MODE_CATEGORY, NoticeSeverity, ThreadId, ThreadOption,
};

use super::active::Active;
use super::event::AcpEvent;
use super::map;
use super::permission::Asking;
use super::proto::RpcError;
use super::wire::{
    SessionConfigOption, SessionModeState, SetSessionConfigOptionRequest, SetSessionModeRequest,
};
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

pub(super) struct Options {
    pub(super) list: Vec<ThreadOption>,
    // The ids the agent offers in `configOptions`; those change through the config call, and a mode
    // listed there too falls back to the config call when the mode call fails.
    config: Vec<String>,
    native_mode_id: Option<String>,
    approve_all: bool,
}

impl Options {
    pub(super) fn new(
        modes: Option<SessionModeState>,
        config: Option<Vec<SessionConfigOption>>,
    ) -> Self {
        let native_mode_id = modes.as_ref().map(|_| MODE_CATEGORY.to_owned());
        let config = map::config_options(config.unwrap_or_default());
        let config_ids = config.iter().map(|option| option.id.clone()).collect();
        let mut list = map::session_options(modes, config);
        kg_domain::ensure_approve_all_mode(&mut list);
        Self {
            config: config_ids,
            list,
            native_mode_id,
            approve_all: false,
        }
    }

    pub(super) fn is_native_empty(&self) -> bool {
        self.native_mode_id.is_none() && self.config.is_empty()
    }

    // True when this option's value changed, so the snapshot is written again.
    fn chosen(&mut self, id: &str, value: &str) -> bool {
        let Some(option) = self.list.iter_mut().find(|option| option.id == id) else {
            return false;
        };
        if option.value == value || !option.offers(value) {
            return false;
        }
        value.clone_into(&mut option.value);
        true
    }

    // A `current_mode_update` names the mode alone; the rest of the answer stands.
    fn mode(&mut self, id: &str) -> bool {
        if self.approve_all {
            return false;
        }
        let Some(option) = self
            .list
            .iter()
            .find(|option| option.is_mode())
            .map(|option| option.id.clone())
        else {
            return false;
        };
        self.chosen(&option, id)
    }

    // A `config_option_update` carries its own options whole, so each replaces the one it names.
    fn config(&mut self, options: Vec<ThreadOption>) -> bool {
        let before = self.list.clone();
        for option in options {
            if !self.config.contains(&option.id) {
                self.config.push(option.id.clone());
            }
            if option.is_mode()
                && self
                    .list
                    .iter()
                    .any(|known| known.is_mode() && known.id != option.id)
            {
                self.list.retain(|known| !known.is_mode());
            }
            match self.list.iter_mut().find(|known| known.id == option.id) {
                Some(slot) => *slot = option,
                None => self.list.push(option),
            }
        }
        kg_domain::ensure_approve_all_mode(&mut self.list);
        if self.approve_all
            && let Some(mode) = self.list.iter_mut().find(|option| option.is_mode())
        {
            APPROVE_ALL_MODE.clone_into(&mut mode.value);
        }
        self.list != before
    }

    pub(super) fn changed(&mut self, update: map::Update) -> bool {
        match update {
            map::Update::Mode(id) => self.mode(&id),
            map::Update::Config(options) => self.config(options),
            _ => false,
        }
    }
}

fn best_bypass_mode(option: &ThreadOption) -> Option<&str> {
    const PRIORITY: &[&[&str]] = &[
        &[
            "bypassPermissions",
            "bypass_permissions",
            "bypass-permissions",
        ],
        &["danger-full-access", "danger_full_access"],
        &[
            "full-access",
            "full_access",
            "agent-full-access",
            "agent_full_access",
            "yolo",
        ],
        &["dontAsk", "dont_ask", "dont-ask"],
        &["auto"],
        &["acceptEdits", "accept_edits", "accept-edits"],
    ];
    PRIORITY.iter().find_map(|names| {
        option.values.iter().find_map(|value| {
            if kg_domain::is_approve_all_mode(&value.value) {
                return None;
            }
            names
                .iter()
                .any(|name| value.value.eq_ignore_ascii_case(name))
                .then_some(value.value.as_str())
        })
    })
}

async fn change(
    session: &Active<'_>,
    config: &[String],
    native_mode_id: Option<&str>,
    known: &ThreadOption,
    value: &str,
) -> std::result::Result<(), RpcError> {
    let session_id = session.session_id();
    let mode = known.is_mode() && native_mode_id == Some(known.id.as_str());
    let sent = if mode {
        session
            .connection()
            .request_value(
                "session/set_mode",
                SetSessionModeRequest {
                    session_id,
                    mode_id: value,
                },
            )
            .await
    } else {
        session
            .connection()
            .request_value(
                "session/set_config_option",
                SetSessionConfigOptionRequest {
                    session_id,
                    config_id: &known.id,
                    value,
                },
            )
            .await
    };
    match sent {
        Ok(_) => Ok(()),
        Err(_) if mode && config.contains(&known.id) => session
            .connection()
            .request_value(
                "session/set_config_option",
                SetSessionConfigOptionRequest {
                    session_id,
                    config_id: &known.id,
                    value,
                },
            )
            .await
            .map(|_| ()),
        Err(error) => Err(error),
    }
}

async fn warn(events: &async_channel::Sender<AcpEvent>, option: &str, error: RpcError) {
    let _ = events
        .send(AcpEvent::Log(EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text: format!("the agent did not change {option}: {error}"),
        }))
        .await;
}

async fn publish(events: &async_channel::Sender<AcpEvent>, options: &Options) {
    let _ = events
        .send(AcpEvent::Log(EventKind::Options {
            options: options.list.clone(),
        }))
        .await;
}

// A mode the answer listed in `modes` uses the mode call, falling back to the config call when the
// agent lists the same mode in `configOptions` and refuses the mode call; every other option in
// `configOptions` goes through the config call. kagan waits for the answer, so a refusal reaches
// the person rather than leaving the chip wrong.
pub(super) async fn choose(
    session: &mut Active<'_>,
    events: &async_channel::Sender<AcpEvent>,
    options: &mut Options,
    asking: &mut Asking,
    option: String,
    value: String,
) {
    let Some(known) = options
        .list
        .iter()
        .find(|known| known.id == option)
        .cloned()
    else {
        return;
    };
    if known.value == value || !known.offers(&value) {
        return;
    }
    if known.is_mode() && value == APPROVE_ALL_MODE {
        if asking.set_approve_all(true) {
            let _ = events.send(AcpEvent::PermissionsCleared).await;
        }
        options.approve_all = true;
        let native = options.native_mode_id.as_deref() == Some(known.id.as_str())
            || options.config.contains(&known.id);
        let target = best_bypass_mode(&known)
            .filter(|target| native && known.value.as_str() != *target && known.offers(target));
        if let Some(target) = target
            && let Err(error) = change(
                session,
                &options.config,
                options.native_mode_id.as_deref(),
                &known,
                target,
            )
            .await
        {
            warn(events, &known.id, error).await;
        }
        if options.chosen(&known.id, APPROVE_ALL_MODE) {
            publish(events, options).await;
        }
        return;
    }
    let mode = known.is_mode();
    if mode
        && options.native_mode_id.as_deref() != Some(known.id.as_str())
        && !options.config.contains(&known.id)
    {
        asking.set_approve_all(false);
        options.approve_all = false;
        if options.chosen(&known.id, &value) {
            publish(events, options).await;
        }
        return;
    }
    match change(
        session,
        &options.config,
        options.native_mode_id.as_deref(),
        &known,
        &value,
    )
    .await
    {
        Ok(()) => {
            if mode {
                asking.set_approve_all(false);
                options.approve_all = false;
            }
            if options.chosen(&known.id, &value) {
                publish(events, options).await;
            }
        }
        Err(error) => warn(events, &known.id, error).await,
    }
}

// The name of the mode a start brings back, when the option it re-sends is the mode.
pub(super) fn mode_name(offered: &[ThreadOption], option: &str, value: &str) -> Option<String> {
    let known = offered.iter().find(|known| known.id == option)?;
    let name = known.values.iter().find(|offered| offered.value == value)?;
    known.is_mode().then(|| name.name.clone())
}

/// The last `options` event's list, which says what the agent offers and what the person chose.
pub(crate) async fn last_options(
    handle: &WorkspaceHandle,
    id: &ThreadId,
) -> Result<Vec<ThreadOption>> {
    let database = handle.database()?;
    let id = id.clone();
    Ok(database
        .call(move |store| store.last_options(&id))
        .await?
        .unwrap_or_default())
}

// What a fresh session takes from the agent's last one: the model, the effort, and any
// non-risky mode.
const CARRIED: [&str; 2] = ["model", "thought_level"];

fn mode_is_risky(options: &[ThreadOption], value: &str) -> bool {
    let name = options
        .iter()
        .find(|option| option.is_mode())
        .and_then(|option| option.values.iter().find(|offered| offered.value == value))
        .map_or("", |offered| offered.name.as_str());
    kg_domain::ModeRisk::of(value, name)
}

pub(super) fn settled(offered: &[ThreadOption], option: &str, value: &str) -> bool {
    offered
        .iter()
        .find(|known| known.id == option)
        .is_none_or(|known| known.value == value)
}

// What a start asks for again: the recorded value of each option the agent still offers, when the
// agent came back with another.
pub(super) fn kept(remembered: &[ThreadOption], offered: &[ThreadOption]) -> Vec<(String, String)> {
    remembered
        .iter()
        .filter_map(|old| {
            let now = offered.iter().find(|option| option.id == old.id)?;
            (now.value != old.value && now.offers(&old.value))
                .then(|| (old.id.clone(), old.value.clone()))
        })
        .collect()
}

// The model, effort, and non-risky mode a fresh session starts with: the same rule as `kept`, for
// the options the parent thread or the person's last thread with this agent recorded.
pub(super) fn carried(
    remembered: &[ThreadOption],
    offered: &[ThreadOption],
) -> Vec<(String, String)> {
    kept(remembered, offered)
        .into_iter()
        .filter(|(id, value)| {
            let is_mode = offered
                .iter()
                .find(|option| &option.id == id)
                .is_some_and(ThreadOption::is_mode);
            if is_mode {
                !mode_is_risky(offered, value) && !mode_is_risky(remembered, value)
            } else {
                CARRIED.contains(&id.as_str())
            }
        })
        .collect()
}

pub(super) fn default_mode(offered: &[ThreadOption], preferred: &str) -> Option<(String, String)> {
    let preferred = preferred.trim();
    if preferred.is_empty() {
        return None;
    }
    let mode = offered.iter().find(|option| option.is_mode())?;
    let chosen = mode
        .values
        .iter()
        .find(|v| v.value == preferred)
        .or_else(|| {
            mode.values.iter().find(|v| {
                v.value.eq_ignore_ascii_case(preferred) || v.name.eq_ignore_ascii_case(preferred)
            })
        })?;
    if kg_domain::ModeRisk::of(&chosen.value, &chosen.name) || mode.value == chosen.value {
        return None;
    }
    Some((mode.id.clone(), chosen.value.clone()))
}

// The last options event among the threads this agent runs.
pub(super) async fn agent_options(
    handle: &WorkspaceHandle,
    provider: String,
) -> Result<Vec<ThreadOption>> {
    let database = handle.database()?;
    Ok(database
        .call(move |store| store.latest_options(&provider))
        .await?
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use futures::StreamExt as _;
    use futures::channel::mpsc;
    use kg_domain::{APPROVE_ALL_MODE, EventKind, MODE_CATEGORY, ThreadOption, ThreadOptionValue};

    use super::super::active::Active;
    use super::super::event::AcpEvent;
    use super::super::permission::Asking;
    use super::super::proto::{self, RpcError};
    use super::super::wire::{
        SessionConfigOption, SessionConfigSelectOption, SessionMode, SessionModeState,
    };
    use super::{Options, best_bypass_mode, carried, change, choose, default_mode, settled};

    fn mode_with(current: &str, values: &[(&str, &str)]) -> ThreadOption {
        let mut list = vec![ThreadOption {
            id: MODE_CATEGORY.into(),
            name: "Mode".into(),
            description: None,
            category: Some(MODE_CATEGORY.into()),
            value: current.into(),
            values: values
                .iter()
                .map(|(value, name)| ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: None,
                })
                .collect(),
        }];
        kg_domain::ensure_approve_all_mode(&mut list);
        list.remove(0)
    }

    fn mode_option(current: &str) -> ThreadOption {
        mode_with(
            current,
            &[
                ("default", "Default"),
                ("acceptEdits", "Accept Edits"),
                ("plan", "Plan"),
                ("bypassPermissions", "Bypass Permissions"),
            ],
        )
    }

    #[test]
    fn carries_non_risky_mode_and_strips_risky_mode() {
        let offered = vec![mode_option("default")];
        let safe = vec![mode_option("acceptEdits")];
        assert_eq!(
            carried(&safe, &offered),
            vec![(MODE_CATEGORY.into(), "acceptEdits".into())]
        );

        let risky = vec![mode_option("bypassPermissions")];
        assert!(carried(&risky, &offered).is_empty());
    }

    #[test]
    fn a_value_the_session_already_holds_sends_no_set_call() {
        let offered = vec![mode_option("default")];
        assert!(settled(&offered, MODE_CATEGORY, "default"));
        assert!(!settled(&offered, MODE_CATEGORY, "acceptEdits"));
        assert!(
            settled(&offered, "unknown", "default"),
            "an option the agent no longer offers is left alone"
        );
    }

    #[test]
    fn default_mode_clamps_risky_modes() {
        let offered = vec![mode_option("default")];
        assert_eq!(
            default_mode(&offered, "acceptEdits"),
            Some((MODE_CATEGORY.into(), "acceptEdits".into()))
        );
        assert_eq!(default_mode(&offered, "bypassPermissions"), None);
        assert_eq!(default_mode(&offered, "full-access"), None);
        assert_eq!(default_mode(&offered, "yolo"), None);
    }

    #[test]
    fn config_option_mode_uses_category_and_returns_option_id() {
        let mut offered = mode_option("default");
        offered.id = "session_mode".into();
        let mut safe = mode_option("acceptEdits");
        safe.id = "session_mode".into();

        assert_eq!(
            carried(&[safe], std::slice::from_ref(&offered)),
            vec![("session_mode".into(), "acceptEdits".into())]
        );
        assert_eq!(
            default_mode(&[offered], "acceptEdits"),
            Some(("session_mode".into(), "acceptEdits".into()))
        );
    }

    #[test]
    fn best_bypass_mode_picks_the_highest_native_mode() {
        let claude = mode_with(
            "default",
            &[
                ("default", "Default"),
                ("acceptEdits", "Accept Edits"),
                ("plan", "Plan"),
                ("bypassPermissions", "Bypass Permissions"),
            ],
        );
        assert_eq!(best_bypass_mode(&claude), Some("bypassPermissions"));
        let codex = mode_with(
            "default",
            &[
                ("default", "Default"),
                ("full-access", "Full access"),
                ("danger-full-access", "Danger full access"),
            ],
        );
        assert_eq!(best_bypass_mode(&codex), Some("danger-full-access"));
        let full_access = mode_with(
            "default",
            &[("default", "Default"), ("full-access", "Full access")],
        );
        assert_eq!(best_bypass_mode(&full_access), Some("full-access"));
        let antigravity = mode_with(
            "default",
            &[
                ("default", "Default"),
                ("acceptEdits", "Accept Edits"),
                ("auto", "Auto"),
            ],
        );
        assert_eq!(best_bypass_mode(&antigravity), Some("auto"));
        let opencode = mode_with("default", &[("default", "Default")]);
        assert_eq!(best_bypass_mode(&opencode), None);
        let pi = Options::new(None, None);
        assert_eq!(best_bypass_mode(&pi.list[0]), None);
        assert!(pi.list[0].offers(APPROVE_ALL_MODE));
        let codex = [
            ("read-only", "Read-only"),
            ("workspace-write", "Workspace-write"),
            ("agent", "Agent"),
            ("agent-full-access", "Full access"),
        ];
        assert_eq!(
            best_bypass_mode(&mode_with("agent", &codex)),
            Some("agent-full-access")
        );
        let underscore = mode_with("agent", &[("agent_full_access", "Full access")]);
        assert_eq!(best_bypass_mode(&underscore), Some("agent_full_access"));
    }

    #[test]
    fn an_empty_native_option_list_reports_empty() {
        assert!(Options::new(None, None).is_native_empty());
        let native = SessionModeState::new("plan", vec![SessionMode::new("plan", "Plan")]);
        assert!(!Options::new(Some(native), None).is_native_empty());
        let value = SessionConfigSelectOption::new("sonnet", "Sonnet");
        let select = SessionConfigOption::select("model", "Model", "sonnet", vec![value]);
        assert!(!Options::new(None, Some(vec![select])).is_native_empty());
    }

    #[test]
    fn a_failed_change_keeps_approve_all_selected() {
        futures::executor::block_on(async {
            let (mut inbound, inbound_rx) = mpsc::channel(8);
            let (outbound, mut outbound_rx) = mpsc::unbounded();
            let (connection, mut updates, driver) = proto::link(inbound_rx, outbound);
            let (events, _received) = async_channel::unbounded();
            let modes = vec![SessionMode::new("default", "Default")];
            let native = SessionModeState::new(APPROVE_ALL_MODE, modes);
            let mut options = Options::new(Some(native), None);
            options.approve_all = true;
            let mut asking = Asking::default();
            let mut session = Active::new("ses_1".into(), &connection, &mut updates);
            let server = async move {
                let proto::Message::Request { id, method, .. } = outbound_rx.next().await.unwrap()
                else {
                    panic!("a request");
                };
                assert_eq!(method, "session/set_mode");
                let reply = proto::Message::Response {
                    id,
                    result: Err(RpcError::internal("refused")),
                };
                inbound.try_send(reply).unwrap();
            };
            let client = choose(
                &mut session,
                &events,
                &mut options,
                &mut asking,
                MODE_CATEGORY.into(),
                "default".into(),
            );
            let ((), (), ()) = futures::join!(driver, server, client);
            assert!(options.approve_all);
            assert_eq!(options.list[0].value, APPROVE_ALL_MODE);
        });
    }

    #[test]
    fn a_refused_mode_call_falls_back_to_the_config_call_and_publishes() {
        futures::executor::block_on(async {
            let (mut inbound, inbound_rx) = mpsc::channel(8);
            let (outbound, mut outbound_rx) = mpsc::unbounded();
            let (connection, mut updates, driver) = proto::link(inbound_rx, outbound);
            let (events, received) = async_channel::unbounded();
            let modes = SessionModeState::new(
                "default",
                vec![
                    SessionMode::new("default", "Default"),
                    SessionMode::new("plan", "Plan"),
                ],
            );
            let select = SessionConfigOption::select(
                "mode",
                "Mode",
                "default",
                vec![
                    SessionConfigSelectOption::new("default", "Default"),
                    SessionConfigSelectOption::new("plan", "Plan"),
                ],
            );
            let mut options = Options::new(Some(modes), Some(vec![select]));
            let mut asking = Asking::default();
            let mut session = Active::new("ses_1".into(), &connection, &mut updates);
            let server = async move {
                let proto::Message::Request { id, method, .. } = outbound_rx.next().await.unwrap()
                else {
                    panic!("a request");
                };
                assert_eq!(method, "session/set_mode");
                inbound
                    .try_send(proto::Message::Response {
                        id,
                        result: Err(RpcError::internal("refused")),
                    })
                    .unwrap();
                let proto::Message::Request { id, method, .. } = outbound_rx.next().await.unwrap()
                else {
                    panic!("a request");
                };
                assert_eq!(method, "session/set_config_option");
                inbound
                    .try_send(proto::Message::Response {
                        id,
                        result: Ok(serde_json::json!({"configOptions": []})),
                    })
                    .unwrap();
            };
            let client = choose(
                &mut session,
                &events,
                &mut options,
                &mut asking,
                MODE_CATEGORY.into(),
                "plan".into(),
            );
            let ((), (), ()) = futures::join!(driver, server, client);
            let AcpEvent::Log(EventKind::Options { options }) = received.recv().await.unwrap()
            else {
                panic!("the chosen option is published");
            };
            assert_eq!(options[0].value, "plan");
        });
    }

    #[test]
    fn a_failed_config_fallback_returns_the_config_error() {
        futures::executor::block_on(async {
            let (mut inbound, inbound_rx) = mpsc::channel(8);
            let (outbound, mut outbound_rx) = mpsc::unbounded();
            let (connection, mut updates, driver) = proto::link(inbound_rx, outbound);
            let modes = SessionModeState::new(
                "default",
                vec![
                    SessionMode::new("default", "Default"),
                    SessionMode::new("plan", "Plan"),
                ],
            );
            let select = SessionConfigOption::select(
                "mode",
                "Mode",
                "default",
                vec![
                    SessionConfigSelectOption::new("default", "Default"),
                    SessionConfigSelectOption::new("plan", "Plan"),
                ],
            );
            let options = Options::new(Some(modes), Some(vec![select]));
            let known = options.list[0].clone();
            let session = Active::new("ses_1".into(), &connection, &mut updates);
            let server = async move {
                for method in ["session/set_mode", "session/set_config_option"] {
                    let proto::Message::Request {
                        id, method: sent, ..
                    } = outbound_rx.next().await.unwrap()
                    else {
                        panic!("a request");
                    };
                    assert_eq!(sent, method);
                    inbound
                        .try_send(proto::Message::Response {
                            id,
                            result: Err(RpcError::internal(format!("{method} refused"))),
                        })
                        .unwrap();
                }
            };
            let client = change(
                &session,
                &options.config,
                options.native_mode_id.as_deref(),
                &known,
                "plan",
            );
            let (error, (), ()) = futures::join!(client, driver, server);
            assert_eq!(
                error,
                Err(RpcError::internal("session/set_config_option refused"))
            );
        });
    }

    #[test]
    fn approve_all_is_never_carried_or_chosen_as_default() {
        let offered = vec![mode_option("default")];
        let remembered = vec![mode_with(APPROVE_ALL_MODE, &[("default", "Default")])];
        assert!(carried(&remembered, &offered).is_empty());
        assert_eq!(default_mode(&offered, APPROVE_ALL_MODE), None);
        assert_eq!(default_mode(&offered, "Approve all"), None);
    }

    #[test]
    fn approve_all_stays_selected_when_the_agent_echoes_its_native_bypass_mode() {
        let native = SessionModeState::new("auto", vec![SessionMode::new("auto", "Auto")]);
        let mut options = Options::new(Some(native), None);
        options.approve_all = true;
        assert!(options.chosen(MODE_CATEGORY, APPROVE_ALL_MODE));
        assert!(!options.mode("auto"));
        assert_eq!(options.list[0].value, APPROVE_ALL_MODE);
        let update = ThreadOption {
            id: MODE_CATEGORY.into(),
            name: "Mode".into(),
            description: None,
            category: Some(MODE_CATEGORY.into()),
            value: "auto".into(),
            values: vec![ThreadOptionValue {
                value: "auto".into(),
                name: "Auto".into(),
                description: None,
            }],
        };
        assert!(!options.config(vec![update]));
        assert_eq!(options.list[0].value, APPROVE_ALL_MODE);
    }
}
