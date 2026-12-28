use jiff::tz::TimeZone;
use kg_domain::{
    Automation, AutomationId, AutomationOp, AutomationTime, EnvironmentSpec, Link, OpError,
    OpResult, OptionChoice, ProjectId, TimeFlags, Timestamp,
};

use super::time::{next_run, time_flags};
use crate::Requester;
use crate::common::{id, missing};
use crate::host::database::{Database, Result};
use crate::workspace::WorkspaceHandle;

pub(super) struct New {
    pub(super) name: String,
    pub(super) body: String,
    pub(super) program: String,
    pub(super) when: TimeFlags,
    pub(super) environment: EnvironmentSpec,
    pub(super) link: Link,
    pub(super) options: Vec<OptionChoice>,
}

pub(super) struct Change {
    pub(super) name: Option<String>,
    pub(super) text: Option<String>,
    pub(super) program: Option<String>,
    pub(super) when: TimeFlags,
    pub(super) environment: Option<EnvironmentSpec>,
    pub(super) link: Option<Link>,
    pub(super) options: Option<Vec<OptionChoice>>,
}

pub(crate) fn risky_choices(options: &[OptionChoice]) -> bool {
    options
        .iter()
        .any(|choice| kg_domain::ModeRisk::of(&choice.value, &choice.value))
}

pub(crate) fn risky_options(op: &AutomationOp) -> bool {
    let options: &[OptionChoice] = match op {
        AutomationOp::Add { options, .. } => options,
        AutomationOp::Update { options, .. } => options.as_deref().unwrap_or_default(),
        _ => &[],
    };
    risky_choices(options)
}

async fn approve_risky(
    handle: &WorkspaceHandle,
    requester: Option<Requester>,
    name: &str,
    options: &[OptionChoice],
) -> Result<()> {
    let risky = options
        .iter()
        .find(|choice| kg_domain::ModeRisk::of(&choice.value, &choice.value));
    let (Some(choice), Some(requester)) = (risky, requester) else {
        return Ok(());
    };
    handle
        .approve(
            None,
            Some(requester),
            format!(
                "Allow the automation “{name}” to switch to “{}” when it runs?",
                choice.value
            ),
            "Allow",
        )
        .await
}

pub(super) async fn load(database: &Database, id: &AutomationId) -> Result<Automation> {
    let lookup = id.clone();
    database
        .call(move |store| store.automation(&lookup))
        .await?
        .ok_or_else(|| missing("automation", id))
}

pub(super) async fn delete(
    handle: &WorkspaceHandle,
    database: &Database,
    id: AutomationId,
    confirmed: bool,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let automation = load(database, &id).await?;
    if !confirmed || requester.is_some() {
        handle
            .approve(
                None,
                requester,
                format!("Delete the automation “{}”?", automation.name),
                "Delete",
            )
            .await?;
    }
    let deleted = automation.id;
    database
        .call(move |store| store.delete_automation(&deleted))
        .await?;
    Ok(OpResult::Done)
}

pub(super) async fn add(
    handle: &WorkspaceHandle,
    database: &Database,
    project_id: ProjectId,
    new: New,
    requester: Option<Requester>,
) -> Result<OpResult> {
    database.project(&project_id).await?;
    link_valid(new.link, &new.program, &new.options)
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    approve_risky(handle, requester, new.name.trim(), &new.options).await?;
    let now = handle.time()?;
    let when = time_flags(&new.when, now).map_err(OpError::Invalid)?;
    let automation = Automation {
        id: AutomationId(id("auto")),
        project_id,
        name: new.name.trim().to_owned(),
        body: new.body,
        program: new.program.trim().to_owned(),
        link: new.link,
        options: new.options,
        environment: new.environment,
        next_at: Some(due(&when, now)?),
        time: when,
        paused: false,
        last_error: None,
        runs: Vec::new(),
        failing: false,
    };
    let automation = database
        .call(move |store| {
            store.insert_automation(&automation)?;
            Ok(automation)
        })
        .await?;
    Ok(OpResult::Automation(automation))
}

pub(super) async fn update(
    handle: &WorkspaceHandle,
    database: &Database,
    id: AutomationId,
    change: Change,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let mut automation = load(database, &id).await?;
    let replaces_options = change.options.is_some();
    let touches_run = change.text.is_some()
        || change.program.is_some()
        || change.environment.is_some()
        || change.link.is_some()
        || replaces_options;
    if let Some(name) = change.name {
        name.trim().clone_into(&mut automation.name);
    }
    if let Some(text) = change.text {
        automation.body = text;
    }
    if let Some(program) = change.program {
        program.trim().clone_into(&mut automation.program);
    }
    if let Some(environment) = change.environment {
        automation.environment = environment;
    }
    if let Some(link) = change.link {
        automation.link = link;
    }
    if let Some(options) = change.options {
        automation.options = options;
    }
    if change.when.count() > 0 {
        let now = handle.time()?;
        let when = time_flags(&change.when, now).map_err(OpError::Invalid)?;
        automation.next_at = Some(due(&when, now)?);
        automation.time = when;
    }
    link_valid(automation.link, &automation.program, &automation.options)
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    if touches_run {
        approve_risky(handle, requester, &automation.name, &automation.options).await?;
    }
    let automation = database
        .call(move |store| {
            store.update_automation(&automation)?;
            Ok(automation)
        })
        .await?;
    Ok(OpResult::Automation(automation))
}

fn due(when: &AutomationTime, now: Timestamp) -> Result<Timestamp> {
    next_run(when, now, &TimeZone::system())
        .ok_or_else(|| OpError::Invalid("this time never comes".into()))
}

pub(super) async fn set_paused(
    database: &Database,
    id: AutomationId,
    paused: bool,
    at: Timestamp,
) -> Result<OpResult> {
    let lookup = id.clone();
    database
        .call(move |store| store.set_automation_paused(&lookup, paused, at))
        .await?;
    let automation = load(database, &id).await?;
    Ok(OpResult::Automation(automation))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LinkError {
    #[error("an option is id=value")]
    OptionPair,
    #[error("a chat thread needs an agent that speaks ACP")]
    NeedsAgent,
    #[error("agent options need a chat thread: add --link acp")]
    OptionsNeedChat,
}

/// Whether a link, a program line and its options go together.
///
/// # Errors
///
/// An option is not `id=value`, options are set on a terminal thread, or a chat thread names a
/// program that does not speak ACP.
pub(crate) fn link_valid(
    link: Link,
    program: &str,
    options: &[OptionChoice],
) -> std::result::Result<(), LinkError> {
    for option in options {
        if option.id.trim().is_empty() || option.value.trim().is_empty() {
            return Err(LinkError::OptionPair);
        }
    }
    if link == Link::Acp && kg_domain::chat_command(program.trim()).is_none() {
        return Err(LinkError::NeedsAgent);
    }
    if !options.is_empty() && link == Link::Terminal {
        return Err(LinkError::OptionsNeedChat);
    }
    Ok(())
}
