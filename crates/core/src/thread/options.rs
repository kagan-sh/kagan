use std::time::Duration;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{EventKind, OpError, OptionChoice, ThreadId, ThreadOption, ThreadStatus};

use crate::host::database::Result;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;
use crate::workspace::core::WorkspaceEvent;
use crate::workspace::waiting::Requester;

// The agent names its session, and its options, before the first prompt. A start that never
// answers is already failed by its own 30 s deadline; this is the backstop for everything after it.
const OPTIONS_WAIT: Duration = Duration::from_secs(35);

// An agent may announce its own catalog first and the configured providers' one after it, as
// opencode does, so a value missing from the first list gets this long to arrive.
const OPTION_GRACE: Duration = Duration::from_secs(5);

// Sets the options a run asked for, once the agent has said which it offers, so the first prompt
// cannot race the choice. An option or value the agent does not offer ends the run here, with the
// agent's own list in the error.
pub(crate) async fn choose(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    wanted: &[OptionChoice],
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let mut offered = match offered(this, id, cx).await {
        Ok(offered) => offered,
        Err(error) => return failed(this, id, error, cx).await,
    };
    if !every_wanted(&offered, wanted) {
        offered = match wait_for(
            this,
            id,
            cx,
            |options| every_wanted(options, wanted),
            OPTION_GRACE,
        )
        .await
        {
            Ok(Some(later)) => later,
            Ok(None) => match crate::thread::acp::option::last_options(this, id, cx).await {
                Ok(options) => options,
                Err(error) => return failed(this, id, error, cx).await,
            },
            Err(error) => return failed(this, id, error, cx).await,
        };
    }
    for choice in wanted {
        let Some(option) = offered.iter().find(|option| option.id == choice.id) else {
            let ids = offered
                .iter()
                .map(|option| option.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let error = OpError::Invalid(format!(
                "the agent offers no option {}; it offers {ids}",
                choice.id
            ));
            return failed(this, id, error, cx).await;
        };
        if !option.offers(&choice.value) {
            let values = option
                .values
                .iter()
                .map(|value| value.value.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let error = OpError::Invalid(format!(
                "the agent offers no {} for {}; it offers {values}",
                choice.value, choice.id
            ));
            return failed(this, id, error, cx).await;
        }
    }
    let mut changed = Vec::new();
    for choice in wanted {
        let current = offered
            .iter()
            .any(|option| option.id == choice.id && option.value == choice.value);
        if current {
            continue;
        }
        if let Err(error) = crate::thread::acp::ops::option(
            this,
            id,
            &choice.id,
            &choice.value,
            requester.clone(),
            cx,
        )
        .await
        {
            return failed(this, id, error, cx).await;
        }
        changed.push(choice.clone());
    }
    if changed.is_empty() {
        return Ok(());
    }
    let settled = wait_for(
        this,
        id,
        cx,
        |options: &[ThreadOption]| all_set(options, &changed),
        OPTIONS_WAIT,
    )
    .await?;
    if settled.is_some() {
        return Ok(());
    }
    let choice = &changed[changed.len() - 1];
    let error = OpError::Failed(format!(
        "the agent did not change {} to {}",
        choice.id, choice.value
    ));
    failed(this, id, error, cx).await
}

// A choice is in force only when its own option has the value: two options can share a value, such
// as `default`, and another option's value must not settle the wait.
fn all_set(options: &[ThreadOption], changed: &[OptionChoice]) -> bool {
    changed.iter().all(|choice| {
        options
            .iter()
            .any(|option| option.id == choice.id && option.value == choice.value)
    })
}

fn every_wanted(options: &[ThreadOption], wanted: &[OptionChoice]) -> bool {
    wanted.iter().all(|choice| {
        options
            .iter()
            .any(|option| option.id == choice.id && option.offers(&choice.value))
    })
}

async fn offered(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Vec<ThreadOption>> {
    wait_for(
        this,
        id,
        cx,
        |options: &[ThreadOption]| !options.is_empty(),
        OPTIONS_WAIT,
    )
    .await?
    .ok_or_else(|| OpError::Failed("the agent offered no options".into()))
}

async fn wait_for(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
    wanted: impl Fn(&[ThreadOption]) -> bool,
    within: Duration,
) -> Result<Option<Vec<ThreadOption>>> {
    enum Seen {
        Options(Vec<ThreadOption>),
        Ended(OpError),
    }
    let (sent, received) = async_channel::unbounded();
    let watched = id.clone();
    let _subscription = this
        .update(cx, |_, cx| {
            cx.subscribe_self(move |_, event, _| {
                let WorkspaceEvent::Event { event, .. } = event else {
                    return;
                };
                if event.thread_id != watched {
                    return;
                }
                let seen = match &event.kind {
                    EventKind::Options { options } => Seen::Options(options.clone()),
                    EventKind::Failed { error } => Seen::Ended(OpError::Failed(
                        error.clone().unwrap_or_else(|| "the agent failed".into()),
                    )),
                    EventKind::Exited { .. } => Seen::Ended(OpError::Failed(
                        "the agent ended before it offered its options".into(),
                    )),
                    _ => return,
                };
                let _ = sent.try_send(seen);
            })
        })
        .map_err(closed)?;
    // The event may have landed between the start and this subscription, so the log is read too.
    let logged = crate::thread::acp::option::last_options(this, id, cx).await?;
    if wanted(&logged) {
        return Ok(Some(logged));
    }
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let deadline = runtime.timer(within);
    futures::pin_mut!(deadline);
    loop {
        let next = received.recv();
        futures::pin_mut!(next);
        match futures::future::select(deadline.as_mut(), next).await {
            futures::future::Either::Left(_) | futures::future::Either::Right((Err(_), _)) => {
                return Ok(None);
            }
            futures::future::Either::Right((Ok(Seen::Options(options)), _)) => {
                if wanted(&options) {
                    return Ok(Some(options));
                }
            }
            futures::future::Either::Right((Ok(Seen::Ended(error)), _)) => return Err(error),
        }
    }
}

// Ends a run whose options were refused, the way a start that fails ends: the agent is gone and
// the thread is `failed` with the reason.
async fn failed(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    error: OpError,
    cx: &mut AsyncApp,
) -> Result<()> {
    let _ = this.update(cx, |workspace, _| {
        crate::thread::terminal::request_stop(workspace, id);
    });
    super::finish::ended(
        this,
        id.clone(),
        super::finish::End {
            turn: None,
            events: vec![EventKind::Failed {
                error: Some(error.to_string()),
            }],
            status: ThreadStatus::Error,
        },
        cx,
    )
    .await?;
    Err(error)
}

#[cfg(test)]
mod tests {
    use kg_domain::{OptionChoice, ThreadOption};

    use super::all_set;

    fn option(id: &str, value: &str) -> ThreadOption {
        ThreadOption {
            id: id.into(),
            name: id.into(),
            category: None,
            description: None,
            value: value.into(),
            values: Vec::new(),
        }
    }

    fn choice(id: &str, value: &str) -> OptionChoice {
        OptionChoice {
            id: id.into(),
            value: value.into(),
        }
    }

    #[test]
    fn a_choice_settles_only_when_its_own_option_has_the_value() {
        let options = [option("model", "high"), option("effort", "default")];
        assert!(
            !all_set(&options, &[choice("model", "default")]),
            "another option's `default` is not the model's"
        );
        assert!(all_set(&options, &[choice("effort", "default")]));
    }
}
