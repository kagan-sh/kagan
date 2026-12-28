use std::path::PathBuf;

use kg_core::Requester;
use kg_domain::{
    Op, OpError, OpResult, Plugin, PluginId, PluginOp, ProjectId, ProjectOp, ThreadId, ThreadOp,
    UpdateTarget,
};

use crate::ask::ask;
use crate::jobs::Job;
use crate::runtime::host::PluginHostHandle;
use crate::{PluginHost, Result};

use config::config;
use develop::{check, dev, disable, enable, logs, new, reload_enabled, remove, share, types};
use install::install;
use update::{outdated, update, update_all};

mod approve;
mod config;
mod develop;
mod install;
mod rail;
mod update;

pub(crate) async fn run(
    host: &PluginHostHandle,
    op: PluginOp,
    requester: Option<Requester>,
) -> Result<OpResult> {
    match op {
        PluginOp::Start => Err(OpError::Failed(
            "starting a plugin thread needs a window".into(),
        )),
        PluginOp::New { name, dir } => new(host, name, dir).await,
        PluginOp::Check { path } => check(host, path).await,
        PluginOp::Share { path } => share(host, path).await,
        PluginOp::Types { path } => types(host, path).await,
        PluginOp::List => Ok(OpResult::Plugins(list(&host.read(&())))),
        PluginOp::Remove { id, thread_id } => remove(host, id, thread_id, requester).await,
        PluginOp::Reload { id, thread_id } => reload_enabled(host, id, thread_id, requester).await,
        PluginOp::Dev { path, thread_id } => dev(host, path, thread_id, requester).await,
        PluginOp::CancelInstall => {
            if host.read(&()).stop_install() {
                Ok(OpResult::Done)
            } else {
                Err(OpError::Invalid("no git install is running".into()))
            }
        }
        PluginOp::Logs { id, after, .. } => logs(host, id, after).await,
        PluginOp::Cli {
            name,
            command,
            argv,
            cwd,
            thread_id,
            project_id,
        } => {
            let call = CliCall {
                name,
                command,
                argv,
                cwd,
                thread_id,
                project_id,
            };
            cli(host, call).await
        }
        PluginOp::Command {
            id,
            command,
            thread_id,
            project_id,
        } => PluginHost::dispatch_command(host, &id, &command, thread_id, project_id, host).await,
        PluginOp::Install {
            source,
            plugin,
            thread_id,
        } => install(host, source, plugin, thread_id, requester).await,
        PluginOp::Update {
            target: UpdateTarget::One(id),
            thread_id,
        } => update(host, &id, thread_id, requester).await,
        PluginOp::Update {
            target: UpdateTarget::All,
            ..
        } => update_all(host).await,
        PluginOp::Outdated => outdated(host).await,
        PluginOp::Enable { id } => enable(host, id).await,
        PluginOp::Disable { id } => disable(host, id).await,
        PluginOp::Rail { id, action } => rail::rail(host, id, action).await,
        PluginOp::Config { id, op, thread_id } => config(host, &id, op, thread_id, requester).await,
    }
}

fn list(host: &PluginHost) -> Vec<Plugin> {
    let tool_notes = host.tool_notes();
    host.records
        .values()
        .map(|record| Plugin {
            error: host.failure(&record.id),
            note: host.row_note(&record.id, &tool_notes),
            source: crate::source::shown(&record.source),
            ..record.clone()
        })
        .collect()
}

struct CliCall {
    name: String,
    command: String,
    argv: Vec<String>,
    cwd: PathBuf,
    thread_id: Option<ThreadId>,
    project_id: Option<ProjectId>,
}

async fn cli(host: &PluginHostHandle, call: CliCall) -> Result<OpResult> {
    let CliCall {
        name,
        command,
        argv,
        cwd,
        thread_id,
        project_id,
    } = call;
    let mut providers: Vec<PluginId> = host
        .read(&())
        .active
        .iter()
        .filter(|(_, active)| {
            active.manifest.cli.iter().any(|group| {
                group.name == name && group.commands.iter().any(|item| item.name == command)
            })
        })
        .map(|(id, _)| id.clone())
        .collect();
    if providers.len() > 1 {
        let names: Vec<_> = providers.iter().map(|id| id.0.as_str()).collect();
        return Err(OpError::Invalid(format!(
            "kg {name} {command} is provided by more than one plugin: {}",
            names.join(", ")
        )));
    }
    let plugin = providers.pop().ok_or_else(|| {
        OpError::NotFound(format!("no enabled plugin provides kg {name} {command}"))
    })?;
    let project_id = match (project_id, &thread_id) {
        (Some(project), _) => Some(project),
        (None, Some(id)) => {
            let thread = crate::runtime::dispatch_workspace(
                host,
                Op::Thread(ThreadOp::Get { id: id.clone() }),
            )
            .await?;
            let OpResult::Thread(thread) = thread else {
                return Err(OpError::Failed("thread get returned no thread".into()));
            };
            Some(thread.project_id)
        }
        (None, None) => {
            let projects =
                crate::runtime::dispatch_workspace(host, Op::Project(ProjectOp::List)).await?;
            let OpResult::Projects(projects) = projects else {
                return Err(OpError::Failed("project list returned no projects".into()));
            };
            projects
                .into_iter()
                .find(|project| cwd.starts_with(&project.path))
                .map(|project| project.id)
        }
    };
    let job = Job::Cli {
        command: &command,
        argv: &argv,
        cwd: cwd.display().to_string(),
        thread_id: &thread_id,
        project_id: &project_id,
    };
    let value = ask(host, &plugin, &job, host)
        .await
        .map_err(OpError::from)?
        .map_err(OpError::Failed)?;
    let secrets = host.read(&()).secrets.clone();
    let exit_code = value["exitCode"]
        .as_i64()
        .and_then(|code| i32::try_from(code).ok())
        .ok_or_else(|| {
            OpError::Failed(format!(
                "plugin {plugin} answered {command} without exitCode"
            ))
        })?;
    let text = |key| secrets.redact(&plugin, value[key].as_str().unwrap_or_default());
    Ok(OpResult::Cli {
        exit_code,
        stdout: text("stdout"),
        stderr: text("stderr"),
    })
}
