use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kg_domain::{
    BrowserOp, ConfigOp, EnvOp, InstructionsOp, Op, OpError, OpResult, PluginId, PluginOp,
    SavedPromptOp, TEXT_MAX, ThreadId, ThreadOp,
};

use crate::socket::Client;
use crate::{folder, out};

pub(crate) mod connect;
pub(crate) mod format;
pub(crate) mod paths;

#[cfg(test)]
pub(crate) fn run(
    op: Op,
    json: bool,
    safe_mode: bool,
    connect: Option<&OsStr>,
) -> Result<(), OpError> {
    run_with_host(op, json, safe_mode, connect, None)
}

pub(crate) fn run_with_host(
    op: Op,
    json: bool,
    safe_mode: bool,
    connect: Option<&OsStr>,
    host_alias: Option<&str>,
) -> Result<(), OpError> {
    if let Op::Thread(ThreadOp::Turn(_)) = &op {
        turn_hook(&op);
        return Ok(());
    }
    let op = take_value(take_file_text(op, std::io::stdin().lock())?)?;
    let next = match &op {
        Op::Plugin(PluginOp::New { name, dir }) => {
            Some((true, dir.clone().unwrap_or_else(|| PathBuf::from(name))))
        }
        Op::Plugin(PluginOp::Check { path }) => Some((false, path.clone())),
        _ => None,
    };
    let notice = match &op {
        Op::Plugin(PluginOp::Install { source, .. }) => {
            Some(format!("Installing {}", kg_plugins::shown(source)))
        }
        Op::Plugin(PluginOp::Remove { id, .. }) => Some(format!("Removing {id}")),
        Op::Project(kg_domain::ProjectOp::Remove { id, .. }) => Some(format!("Removing {id}")),
        _ => None,
    };
    let op = paths::absolute(op)?;
    let mut client = match host_alias {
        Some(alias) => Client::connect_host(alias)?,
        None => Client::connect_cli(safe_mode, connect)?,
    };
    crate::preview::check_start(&mut client, &op)?;
    match op {
        Op::Plugin(PluginOp::Dev { path, thread_id }) => {
            dev(&mut client, path, thread_id.as_ref(), json)
        }
        Op::Plugin(PluginOp::Logs {
            id,
            follow: true,
            after,
        }) => follow_logs(&mut client, &id, after, json),
        op @ Op::Thread(ThreadOp::Ask { .. } | ThreadOp::Wait { .. }) if !json => {
            match client.call(&op)? {
                OpResult::Text(text) => out::line(text)?,
                OpResult::Wait(outcome) => out::line(outcome)?,
                result => print(&result, false)?,
            }
            Ok(())
        }
        op => {
            if let Some(notice) = notice {
                eprintln!("{notice}. kagan may ask for your OK in its window.");
            }
            let result = client.call(&op)?;
            print_result(&result, next, json)
        }
    }
}

fn dev(
    client: &mut Client,
    path: PathBuf,
    thread_id: Option<&ThreadId>,
    json: bool,
) -> Result<(), OpError> {
    let result = client.call(&Op::Plugin(PluginOp::Dev {
        path,
        thread_id: thread_id.cloned(),
    }))?;
    let OpResult::Plugins(mut plugins) = result else {
        return Err(OpError::Failed("plugin dev returned no plugin".into()));
    };
    let plugin = plugins
        .pop()
        .ok_or_else(|| OpError::Failed("plugin dev returned no plugin".into()))?;
    let mut before = folder::hashes(&plugin.root)?;
    // shortcut: dev follows until the person stops it; the CLI has nothing to tear down.
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let after = folder::hashes(&plugin.root)?;
        if after != before {
            before = after;
            let result = client.call(&Op::Plugin(PluginOp::Reload {
                id: plugin.id.clone(),
                thread_id: thread_id.cloned(),
            }));
            match result {
                Ok(result) => print(&result, json)?,
                Err(error) if json => out::line(serde_json::to_string(&error)?)?,
                Err(error) => eprintln!("kg: {error}"),
            }
        }
    }
}

fn follow_logs(
    client: &mut Client,
    id: &PluginId,
    mut after: Option<u64>,
    json: bool,
) -> Result<(), OpError> {
    // shortcut: logs follow until the person stops it; the CLI has nothing to tear down.
    loop {
        let result = client.call(&Op::Plugin(PluginOp::Logs {
            id: id.clone(),
            follow: false,
            after,
        }))?;
        let OpResult::Logs {
            text,
            after: next,
            reset,
        } = &result
        else {
            return Err(OpError::Failed("plugin logs returned no logs".into()));
        };
        if *reset && !json {
            eprintln!("plugin log rotated; restarting at 0");
        }
        if !text.is_empty() || *reset {
            print(&result, json)?;
        }
        after = Some(*next);
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn print_result(
    result: &OpResult,
    next: Option<(bool, PathBuf)>,
    json: bool,
) -> Result<(), OpError> {
    if let OpResult::Usage(view) = result
        && !json
    {
        return Ok(out::line(crate::usage::format(
            view,
            kg_domain::unix_now(),
        ))?);
    }
    if !json && let Some((created, path)) = next {
        if created {
            out::line(format!(
                "Plugin created.\nNext: kg plugin check {}",
                path.display()
            ))?;
        } else {
            if !matches!(result, OpResult::Done) {
                print(result, false)?;
            }
            let install = if path.is_relative() && !path.starts_with(".") {
                PathBuf::from(".").join(&path)
            } else {
                path
            };
            out::line(format!(
                "Plugin check passed.\nNext: kg plugin install {}",
                install.display()
            ))?;
        }
        Ok(())
    } else {
        print(result, json)
    }
}

fn print(result: &OpResult, json: bool) -> Result<(), OpError> {
    if !json {
        match result {
            OpResult::Cli {
                exit_code,
                stdout,
                stderr,
            } => {
                use std::io::Write as _;
                std::io::stdout().lock().write_all(stdout.as_bytes())?;
                std::io::stderr().lock().write_all(stderr.as_bytes())?;
                exit_with(*exit_code);
                return Ok(());
            }
            OpResult::Text(text) => return print_text(text),
            OpResult::Answered { option, text } => {
                let line = if option == kg_domain::InteractionOption::CANCEL {
                    "cancelled".to_owned()
                } else {
                    text.clone()
                };
                out::line(line)?;
                return Ok(());
            }
            OpResult::PluginPreview(preview) => return crate::preview::started(preview),
            OpResult::PluginPreviews(previews) => return crate::preview::listed(previews),
            OpResult::Logs { text, .. } => return print_logs(text),
            OpResult::Wait(outcome) => {
                out::line(outcome)?;
                return Ok(());
            }
            OpResult::Shared { entry, install } => {
                out::line(format!(
                    "Add this entry to plugins in your index's .kagan/index.json:\n  {}\nOr send a teammate this line:\n  {install}",
                    serde_json::to_string(entry)?
                ))?;
                return Ok(());
            }
            OpResult::Diagnostics { path } => {
                use std::io::Write as _;
                std::io::stdout()
                    .lock()
                    .write_all(format!("{}\n", path.display()).as_bytes())?;
                return Ok(());
            }
            OpResult::Capture { path, current } => {
                use std::io::Write as _;
                std::io::stdout().lock().write_all(path.as_bytes())?;
                if !current {
                    std::io::stderr().lock().write_all(
                        b"\nkg: the window had not drawn a new frame; the image may show an earlier state\n",
                    )?;
                }
                return Ok(());
            }
            OpResult::Ui(snapshot) => {
                use std::io::Write as _;
                std::io::stdout()
                    .lock()
                    .write_all(format::ui_snapshot(snapshot).as_bytes())?;
                return Ok(());
            }
            OpResult::BrowserSnapshot(snapshot) | OpResult::SurfaceSnapshot(snapshot) => {
                use std::io::Write as _;
                std::io::stdout()
                    .lock()
                    .write_all(format::browser_snapshot(snapshot).as_bytes())?;
                return Ok(());
            }
            OpResult::BrowserConsole(entries) => {
                out::bytes(format::browser_console(entries).as_bytes())?;
                return Ok(());
            }
            OpResult::BrowserEval(value) => {
                out::line(serde_json::to_string_pretty(value)?)?;
                return Ok(());
            }
            OpResult::Preview(file) => return crate::preview::file(file),
            _ => {}
        }
    }
    if !json && let Some(text) = format::diff_result(result) {
        out::bytes(text.as_bytes())?;
        return Ok(());
    }
    let text = if json {
        serde_json::to_string(result)
    } else {
        serde_json::to_string_pretty(result)
    }?;
    out::line(text)?;
    if let OpResult::Cli { exit_code, .. } = result {
        exit_with(*exit_code);
    }
    Ok(())
}

// Logs arrive in chunks while following, so they are written as they are, with no newline added.
fn print_logs(text: &str) -> Result<(), OpError> {
    use std::io::Write as _;
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(())
}

fn print_text(text: &str) -> Result<(), OpError> {
    use std::io::IsTerminal as _;
    let terminal = std::io::stdout().is_terminal();
    write_text(&mut std::io::stdout().lock(), text, terminal)?;
    Ok(())
}

// In a terminal, text ends with a newline so the shell prompt starts on its own line. A pipe or
// a file gets the text exactly as the command made it.
pub(crate) fn write_text(
    out: &mut impl std::io::Write,
    text: &str,
    terminal: bool,
) -> std::io::Result<()> {
    out.write_all(text.as_bytes())?;
    if terminal && !text.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// Reads the `--file` of a paste, a send, a run prompt, or a browser fill (`-` is stdin) and
/// sends its text, so a password stays out of argv and the process list.
pub(crate) fn take_file_text(mut op: Op, stdin: impl std::io::Read) -> Result<Op, OpError> {
    let (text, path, noun) = match &mut op {
        Op::Thread(ThreadOp::Paste { text, file, .. }) => {
            (text, file.take().map(PathBuf::from), "paste")
        }
        Op::Thread(ThreadOp::Run(run)) => (&mut run.prompt, run.prompt_file.take(), "prompt"),
        Op::Thread(ThreadOp::Send { text, file, .. })
        | Op::Browser(BrowserOp::Fill { text, file, .. }) => (text, file.take(), "text"),
        Op::Instructions(InstructionsOp::Set { text, file, .. }) => (text, file.take(), "rules"),
        Op::SavedPrompt(SavedPromptOp::Add { body, file, .. }) => (body, file.take(), "prompt"),
        _ => return Ok(op),
    };
    let Some(path) = path else {
        return Ok(op);
    };
    let bytes = if path == Path::new("-") {
        read_capped(stdin, noun)?
    } else {
        read_file(&path, noun)?
    };
    *text = Some(
        String::from_utf8(bytes).map_err(|_| OpError::Invalid(format!("{noun} must be UTF-8")))?,
    );
    Ok(op)
}

// A setting value left off the command line comes from a prompt that does not show it, or
// from stdin, so a secret stays out of shell history.
fn take_value(op: Op) -> Result<Op, OpError> {
    use std::io::IsTerminal as _;
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        take_value_with(op, |key| {
            Ok(crate::prompt::prompt_password(format!(
                "{key} (not shown): "
            ))?)
        })
    } else {
        take_value_with(op, |_| {
            String::from_utf8(read_capped(stdin.lock(), "value")?)
                .map_err(|_| OpError::Invalid("the value must be UTF-8".into()))
        })
    }
}

pub(crate) fn take_value_with(
    op: Op,
    read: impl FnOnce(&str) -> Result<String, OpError>,
) -> Result<Op, OpError> {
    // A name or a thread the op refuses is refused before anything is read.
    if matches!(op, Op::Env(EnvOp::Set { value: None, .. })) {
        kg_domain::check(&op).map_err(|error| OpError::Invalid(error.to_string()))?;
    }
    match op {
        Op::Plugin(PluginOp::Config {
            id,
            op: ConfigOp::Set { key, value: None },
            thread_id,
        }) => {
            let value = read_line(&key, read)?;
            Ok(Op::Plugin(PluginOp::Config {
                id,
                op: ConfigOp::Set {
                    key,
                    value: Some(value.into()),
                },
                thread_id,
            }))
        }
        Op::Env(EnvOp::Set {
            name,
            project_id,
            value: None,
            thread_id,
        }) => {
            let value = read_line(&name, read)?;
            Ok(Op::Env(EnvOp::Set {
                name,
                project_id,
                value: Some(value),
                thread_id,
            }))
        }
        op => Ok(op),
    }
}

// The first line of what `read` gives, without its line ending. An empty line is no value.
fn read_line(
    key: &str,
    read: impl FnOnce(&str) -> Result<String, OpError>,
) -> Result<String, OpError> {
    let text = read(key)?;
    let line = text.strip_suffix('\n').unwrap_or(&text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() {
        return Err(OpError::Invalid(format!(
            "no value for {key}: type it at the prompt, or pipe it on stdin"
        )));
    }
    Ok(line.into())
}

fn read_file(path: &Path, noun: &str) -> Result<Vec<u8>, OpError> {
    let meta = std::fs::metadata(path)
        .map_err(|error| OpError::Invalid(format!("could not read {}: {error}", path.display())))?;
    // A fifo reports length 0, and a file can grow after this check.
    if meta.is_file() && meta.len() > TEXT_MAX as u64 {
        return Err(OpError::Invalid(format!(
            "{noun} is {} bytes; the cap is {} MiB",
            meta.len(),
            TEXT_MAX >> 20
        )));
    }
    let file = std::fs::File::open(path)
        .map_err(|error| OpError::Invalid(format!("could not read {}: {error}", path.display())))?;
    match read_capped(file, noun) {
        Ok(bytes) => Ok(bytes),
        Err(OpError::Failed(message)) => Err(OpError::Failed(format!(
            "could not read {}: {message}",
            path.display()
        ))),
        Err(error) => Err(error),
    }
}

fn read_capped(mut reader: impl std::io::Read, noun: &str) -> Result<Vec<u8>, OpError> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|error| OpError::Failed(error.to_string()))?;
        if read == 0 {
            break;
        }
        let next = bytes.len().saturating_add(read);
        if next > TEXT_MAX {
            return Err(OpError::Invalid(format!(
                "{noun} is {next} bytes; the cap is {} MiB",
                TEXT_MAX >> 20
            )));
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    Ok(bytes)
}

// shortcut: exit skips destructors; the CLI holds no state that needs dropping.
fn exit_with(code: i32) {
    if code != 0 {
        std::process::exit(code);
    }
}

// An agent's hook calls this on every turn. It sends to a running app and otherwise does nothing:
// it never starts an app, and it never fails the agent's turn.
fn turn_hook(op: &Op) {
    if let Ok(location) = crate::socket::location()
        && let Ok(mut client) = Client::open(&location)
    {
        let _ = client.call(op);
    }
}
