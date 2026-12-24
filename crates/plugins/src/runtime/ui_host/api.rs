use std::future::Future;

use async_channel::Sender;
use kg_domain::{Op, PluginId, ProjectId, ThreadId, ThreadOp};
use serde::Deserialize;
use serde_json::Value;

use super::{HostUi, HostUiEvent, ReviewComment, ToastAction};
use crate::area::{awaited, error, from_host, to_host, with_app};
use crate::authoring::contributions::StatusContribution;
use crate::module::{HostArguments, HostError, HostModule, HostValue};
use crate::runtime::error_kind::UNLOADED;
use crate::runtime::host::PluginHostHandle;

pub(crate) fn extend(
    module: HostModule,
    plugin: &PluginId,
    status: Option<&StatusContribution>,
    secrets: &crate::secret::Store,
) -> HostModule {
    let declarations = format!(
        "{}\n{}",
        module.declared().unwrap_or(""),
        include_str!("../../../assets/host.d.ts")
    );
    let module = context_functions(module.declarations(declarations), plugin);
    let panels = plugin.clone();
    let toasts = plugin.clone();
    let pastes = plugin.clone();
    let comments = plugin.clone();
    let images = plugin.clone();
    let urls = plugin.clone();
    let statuses = plugin.clone();
    let command_states = plugin.clone();
    let command_titles = plugin.clone();
    let status = status.cloned();
    let status_secrets = secrets.clone();
    module
        .async_function("openThread", open_thread)
        .async_function("openNewThread", open_new_thread)
        .async_function("openPanel", move |arguments| open_panel(&panels, arguments))
        .async_function("openUrl", move |arguments| open_url(&urls, arguments))
        .async_function("toast", move |arguments| toast(&toasts, arguments))
        .async_function("addComment", move |arguments| {
            add_comment(&comments, arguments)
        })
        .async_function("pasteIntoThread", move |arguments| {
            paste_into_thread(&pastes, arguments)
        })
        .function("writeClipboardPng", move |arguments| {
            crate::clipboard::write(&images, arguments)
        })
        .function("setStatus", move |arguments| {
            crate::strip::set_status(&statuses, status.as_ref(), &status_secrets, arguments)
        })
        .function("setCommandState", move |arguments| {
            set_command_state(&command_states, arguments)
        })
        .function("setCommandTitle", move |arguments| {
            set_command_title(&command_titles, arguments)
        })
}

fn add_comment(
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let comment: ReviewComment = serde_json::from_value(from_host(arguments.value(0)?))
        .map_err(|error| HostError::new(error.to_string()))?;
    if comment.text.trim().is_empty() || comment.start == 0 || comment.end < comment.start {
        return Err(HostError::new(
            "a comment needs text and lines from start to end, counted from 1",
        ));
    }
    let plugin = plugin.clone();
    let replied = emit_ui(|reply| {
        Ok(HostUiEvent::Comment {
            plugin,
            comment,
            reply,
        })
    })?;
    Ok(accepted(replied))
}

fn open_thread(
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let id = ThreadId(arguments.string(0)?.to_owned());
    let replied = emit_ui(|reply| {
        let workspace = with_app(PluginHostHandle::workspace)?;
        if workspace
            .read(|workspace, _| workspace.thread(&id).is_none())
            .map_err(error)?
        {
            return Err(HostError::new("thread does not exist"));
        }
        Ok(HostUiEvent::OpenThread { id, reply })
    })?;
    Ok(accepted(replied))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewThreadOptions {
    project_id: Option<ProjectId>,
}

fn open_new_thread(
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let options = match arguments.get(0).map(from_host) {
        None | Some(Value::Null) => NewThreadOptions::default(),
        Some(value) => {
            serde_json::from_value(value).map_err(|error| HostError::new(error.to_string()))?
        }
    };
    let replied = emit_ui(|reply| {
        if let Some(project) = &options.project_id {
            let workspace = with_app(PluginHostHandle::workspace)?;
            if workspace
                .read(|workspace, _| workspace.project(project).is_none())
                .map_err(error)?
            {
                return Err(HostError::new("project does not exist"));
            }
        }
        Ok(HostUiEvent::OpenNewThread {
            project: options.project_id,
            reply,
        })
    })?;
    Ok(accepted(replied))
}

pub(crate) fn draft(
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    prompt(arguments, None)
}

pub(crate) fn set_draft(
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let text = arguments.string(1)?.to_owned();
    if text.len() > kg_domain::TEXT_MAX {
        return Err(HostError::new(format!(
            "text is over {} MiB",
            kg_domain::TEXT_MAX >> 20
        )));
    }
    prompt(arguments, Some(text))
}

// The prompt box is window state, so the window answers: `None` reads it and `Some` writes it.
fn prompt(
    arguments: &HostArguments,
    text: Option<String>,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let thread = ThreadId(arguments.string(0)?.to_owned());
    with_app(|host| crate::threads::chat(&thread, host))??;
    let writing = text.is_some();
    let replied = emit_ui(|reply| {
        Ok(HostUiEvent::ChatDraft {
            thread,
            text,
            reply,
        })
    })?;
    Ok(async move {
        let text = receive_ui(replied).await?;
        Ok(if writing {
            HostValue::Null
        } else {
            HostValue::Str(text)
        })
    })
}

fn paste_into_thread(
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let id = ThreadId(arguments.string(0)?.to_owned());
    let text = arguments.string(1)?.to_owned();
    if text.is_empty() {
        return Err(HostError::new("paste needs text"));
    }
    if text.len() > kg_domain::TEXT_MAX {
        return Err(HostError::new(format!(
            "text is over {} MiB",
            kg_domain::TEXT_MAX >> 20
        )));
    }
    if text.contains(&['\r', '\n'][..]) {
        return Err(HostError::new(
            "paste needs one line of text, without Enter",
        ));
    }
    let plugin = plugin.clone();
    let pasted = with_app(|host| {
        let allowed = host.read(host).allows_threads(&plugin);
        if !allowed {
            return Err(HostError::new("pasteIntoThread needs the threads area"));
        }
        crate::threads::shown_thread(&id, host)?;
        let task = host.workspace().dispatch(Op::Thread(ThreadOp::Paste {
            id,
            text: Some(text),
            file: None,
            terminal: None,
        }));
        Ok(awaited(task, host))
    })??;
    Ok(async move {
        pasted
            .await?
            .map_err(|error| HostError::new(error.to_string()))?;
        Ok(HostValue::Null)
    })
}

fn open_panel(
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let panel = arguments.string(0)?.to_owned();
    let props = arguments.get(1).map_or(Value::Null, from_host);
    let plugin = plugin.clone();
    let replied = emit_ui(|reply| {
        Ok(HostUiEvent::OpenPanel {
            plugin,
            panel,
            props,
            reply,
        })
    })?;
    Ok(accepted(replied))
}

fn open_url(
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let url = arguments.string(0)?;
    http_url(url)?;
    with_app(|host| {
        let allowed = host.read(host).allows_open_url(plugin);
        if !allowed {
            return Err(HostError::new("openUrl needs powers.openUrl"));
        }
        if !host.open_url(url) {
            return Err(HostError::new("no kagan window is open"));
        }
        Ok(())
    })??;
    Ok(async { Ok(HostValue::Null) })
}

fn http_url(url: &str) -> Result<(), HostError> {
    let parsed = url::Url::parse(url).map_err(|error| HostError::new(error.to_string()))?;
    if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() {
        return Err(HostError::new("openUrl needs an http or https URL"));
    }
    Ok(())
}

fn toast(
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let message = arguments.string(0)?.to_owned();
    let action = toast_action(arguments)?;
    let plugin = plugin.clone();
    let replied = emit_ui(|reply| {
        if let Some(action) = &action
            && !declared_command(&plugin, action)
        {
            return Err(HostError::new(
                "toast action needs a declared plugin command",
            ));
        }
        let message =
            with_app(|host| host.read(host).secrets.redact(&plugin, &message)).unwrap_or(message);
        Ok(HostUiEvent::Toast {
            plugin,
            message,
            action,
            reply,
        })
    })?;
    Ok(accepted(replied))
}

fn toast_action(arguments: &HostArguments) -> Result<Option<ToastAction>, HostError> {
    arguments
        .get(1)
        .filter(|value| !value.is_null())
        .map(|value| serde_json::from_value(from_host(value)))
        .transpose()
        .map_err(|error| HostError::new(error.to_string()))
}

fn set_command_state(plugin: &PluginId, arguments: &HostArguments) -> Result<HostValue, HostError> {
    let command = arguments.string(0)?.to_owned();
    let HostValue::Object(fields) = arguments.value(1)? else {
        return Err(HostError::new(
            "setCommandState options must be an object with on and optional threadId",
        ));
    };
    let mut on = None;
    let mut thread = None;
    for (key, value) in fields {
        match key.as_str() {
            "on" => {
                let Some(flag) = value.as_bool() else {
                    return Err(HostError::new("setCommandState on must be true or false"));
                };
                on = Some(flag);
            }
            "threadId" if !value.is_null() => {
                let Some(id) = value.as_str() else {
                    return Err(HostError::new("threadId must be a string"));
                };
                thread = Some(ThreadId(id.to_owned()));
            }
            "threadId" => {}
            _ => {
                return Err(HostError::new(
                    "setCommandState options take only on and threadId",
                ));
            }
        }
    }
    let on = on.ok_or_else(|| HostError::new("setCommandState needs on: true or false"))?;
    mutate_command(move |host| host.set_command_state(plugin, &command, on, thread))
}

fn set_command_title(plugin: &PluginId, arguments: &HostArguments) -> Result<HostValue, HostError> {
    let command = arguments.string(0)?.to_owned();
    let text = arguments.string(1)?.to_owned();
    let mut thread = None;
    if let Some(options) = arguments.get(2).filter(|value| !value.is_null()) {
        let HostValue::Object(fields) = options else {
            return Err(HostError::new(
                "setCommandTitle options must be an object with optional threadId",
            ));
        };
        for (key, value) in fields {
            match key.as_str() {
                "threadId" if !value.is_null() => {
                    let Some(id) = value.as_str() else {
                        return Err(HostError::new("threadId must be a string"));
                    };
                    thread = Some(ThreadId(id.to_owned()));
                }
                "threadId" => {}
                _ => {
                    return Err(HostError::new("setCommandTitle options take only threadId"));
                }
            }
        }
    }
    mutate_command(move |host| host.set_command_title(plugin, &command, &text, thread))
}

fn mutate_command(
    change: impl FnOnce(&mut crate::runtime::host::PluginHost) -> Result<bool, HostError>,
) -> Result<HostValue, HostError> {
    with_app(|host| {
        host.update(&mut (), |state, cx| {
            let outcome = change(state);
            if matches!(outcome, Ok(true)) {
                cx.notify();
            }
            outcome.map(|_| ())
        })
    })??;
    Ok(HostValue::Null)
}

fn declared_command(plugin: &PluginId, action: &ToastAction) -> bool {
    with_app(|host| {
        host.read(host)
            .commands()
            .iter()
            .any(|command| command.plugin == *plugin && command.id == action.command)
    })
    .unwrap_or(false)
}

fn context_functions(module: HostModule, plugin: &PluginId) -> HostModule {
    let waiting = plugin.clone();
    module
        .function("context", {
            let plugin = plugin.clone();
            move |_| {
                let ui = ui()?;
                let context = ui.read(&()).context_for(&plugin);
                Ok(context)
            }
        })
        .function("theme", |_| {
            let ui = ui()?;
            let theme = ui.read(&()).current_theme();
            Ok(to_host(serde_json::to_value(theme).unwrap_or(Value::Null)))
        })
        .function("threadOnScreen", |arguments| {
            let id = arguments.string(0)?;
            let ui = ui()?;
            Ok(ui.read(&()).thread_on_screen(id).into())
        })
        .async_function("onContextChanged", move |_| {
            let (sender, receiver) = async_channel::bounded(1);
            let ui = ui()?;
            ui.update(&mut (), |ui, _| {
                ui.push_waiter(waiting.clone(), sender);
            });
            Ok(async move { receiver.recv().await.map_err(|_| HostError::new(UNLOADED)) })
        })
}

fn ui() -> Result<HostUi, HostError> {
    HostUi::global(&()).ok_or_else(|| HostError::new("the plugin UI host is unavailable"))
}

pub(crate) fn emit(event: HostUiEvent) -> Result<(), HostError> {
    let ui = ui()?;
    ui.emit(event);
    Ok(())
}

fn emit_ui<T>(
    build: impl FnOnce(Sender<Result<T, String>>) -> Result<HostUiEvent, HostError>,
) -> Result<async_channel::Receiver<Result<T, String>>, HostError> {
    let (reply, replied) = async_channel::bounded(1);
    let event = build(reply)?;
    emit(event)?;
    Ok(replied)
}

async fn receive_ui<T>(
    receiver: async_channel::Receiver<Result<T, String>>,
) -> Result<T, HostError> {
    receiver
        .recv()
        .await
        .map_err(|_| HostError::new("no kagan window is open"))?
        .map_err(HostError::new)
}

pub(crate) async fn accepted(
    receiver: async_channel::Receiver<Result<(), String>>,
) -> Result<HostValue, HostError> {
    receive_ui(receiver).await?;
    Ok(HostValue::Null)
}

#[cfg(test)]
mod url_tests {
    use super::http_url;

    #[test]
    fn open_url_accepts_only_an_http_address_with_a_host() {
        assert!(http_url("https://example.com").is_ok());
        assert!(http_url("http://example.com/path").is_ok());
        assert!(http_url("notaurl").is_err());
        assert!(http_url("ftp://example.com").is_err());
    }
}
