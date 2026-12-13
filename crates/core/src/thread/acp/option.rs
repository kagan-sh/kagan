use agent_client_protocol::Agent;
use agent_client_protocol::v1::ActiveSession;
use agent_client_protocol::v1::schema::{
    SessionConfigOption, SessionConfigOptionValue, SessionModeState, SetSessionConfigOptionRequest,
    SetSessionModeRequest,
};
use gpui_kit::{AsyncApp, WeakEntity};
use kg_domain::{EventKind, MODE_CATEGORY, NoticeSeverity, ThreadId, ThreadOption};

use super::client::AcpEvent;
use super::map;
use crate::Workspace;
use crate::host::database::Result;

pub(super) struct Options {
    pub(super) list: Vec<ThreadOption>,
    // The ids the agent offers in `configOptions`; those change through the config call, and a mode
    // among them too, because the answer's `modes` is the only list the mode call serves.
    config: Vec<String>,
}

impl Options {
    pub(super) fn new(
        modes: Option<&SessionModeState>,
        config: Option<&[SessionConfigOption]>,
    ) -> Self {
        let config = map::config_options(config.unwrap_or_default());
        Self {
            config: config.iter().map(|option| option.id.clone()).collect(),
            list: map::session_options(modes, config),
        }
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
        self.chosen(MODE_CATEGORY, id)
    }

    // A `config_option_update` carries its own options whole, so each replaces the one it names.
    fn config(&mut self, options: &[ThreadOption]) -> bool {
        let before = self.list.clone();
        for option in options {
            if !self.config.contains(&option.id) {
                self.config.push(option.id.clone());
            }
            match self.list.iter_mut().find(|known| known.id == option.id) {
                Some(slot) => option.clone_into(slot),
                None => self.list.push(option.clone()),
            }
        }
        self.list != before
    }

    pub(super) fn changed(&mut self, update: &map::Update) -> bool {
        match update {
            map::Update::Mode(id) => self.mode(id),
            map::Update::Config(options) => self.config(options),
            _ => false,
        }
    }
}

// A mode the answer listed in `modes` has its own call; every option the agent offers in
// `configOptions`, a mode among them, goes through the one set-config call, because the mode call
// serves only the modes the agent advertised. kagan waits for the answer, so a refusal reaches the
// person rather than leaving the chip wrong.
pub(super) async fn choose(
    session: &mut ActiveSession<'_, Agent>,
    events: &async_channel::Sender<AcpEvent>,
    options: &mut Options,
    option: String,
    value: String,
) {
    let Some(known) = options.list.iter().find(|known| known.id == option) else {
        return;
    };
    if known.value == value || !known.offers(&value) {
        return;
    }
    let mode = known.is_mode() && !options.config.contains(&known.id);
    let session_id = session.session_id().clone();
    let sent = if mode {
        session
            .connection()
            .send_request(SetSessionModeRequest::new(session_id, value.clone()))
            .block_task()
            .await
            .map(|_| ())
    } else {
        session
            .connection()
            .send_request(SetSessionConfigOptionRequest::new(
                session_id,
                option.clone(),
                SessionConfigOptionValue::value_id(value.clone()),
            ))
            .block_task()
            .await
            .map(|_| ())
    };
    match sent {
        Ok(()) if options.chosen(&option, &value) => {
            let _ = events
                .send(AcpEvent::Log(EventKind::Options {
                    options: options.list.clone(),
                }))
                .await;
        }
        Ok(()) => {}
        Err(error) => {
            let _ = events
                .send(AcpEvent::Log(EventKind::Notice {
                    severity: NoticeSeverity::Warning,
                    text: format!("the agent did not change {option}: {error}"),
                }))
                .await;
        }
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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Vec<ThreadOption>> {
    let database = crate::workspace::database(this, cx)?;
    let id = id.clone();
    Ok(database
        .call(move |store| store.last_options(&id))
        .await?
        .unwrap_or_default())
}

// What a fresh session takes from the agent's last one: the model, the effort, and any
// non-risky mode (decision 321).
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
    this: &WeakEntity<Workspace>,
    provider: String,
    cx: &mut AsyncApp,
) -> Result<Vec<ThreadOption>> {
    let database = crate::workspace::database(this, cx)?;
    Ok(database
        .call(move |store| store.latest_options(&provider))
        .await?
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use kg_domain::{MODE_CATEGORY, ThreadOption, ThreadOptionValue};

    use super::{carried, default_mode, settled};

    fn mode_option(current: &str) -> ThreadOption {
        ThreadOption {
            id: MODE_CATEGORY.into(),
            name: "Mode".into(),
            description: None,
            category: Some(MODE_CATEGORY.into()),
            value: current.into(),
            values: vec![
                ThreadOptionValue {
                    value: "default".into(),
                    name: "Default".into(),
                    description: None,
                },
                ThreadOptionValue {
                    value: "acceptEdits".into(),
                    name: "Accept Edits".into(),
                    description: None,
                },
                ThreadOptionValue {
                    value: "plan".into(),
                    name: "Plan".into(),
                    description: None,
                },
                ThreadOptionValue {
                    value: "bypassPermissions".into(),
                    name: "Bypass Permissions".into(),
                    description: None,
                },
            ],
        }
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
}
