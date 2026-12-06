mod app;
mod cli;
#[cfg(target_os = "macos")]
mod icon;
mod mcp;
mod out;
#[cfg(windows)]
mod pipe;
mod preview;
mod socket;
#[cfg(test)]
mod tests;
mod usage;

use std::{ffi::OsString, io, process::ExitCode};

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, CommandFactory, Parser, Subcommand};
use kg_domain::{Op, OpError, PluginOp, ProjectId, ThreadId, invalid_json};

use crate::socket::Client;

#[derive(Parser)]
#[command(name = "kg", version, about = "kagan")]
struct Cli {
    /// Print compact JSON; failures print the error envelope
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, hide = true)]
    headless: bool,
    /// Start with windows that are never shown, for `kg ui` to drive and capture
    #[arg(long, hide = true, conflicts_with = "headless")]
    offscreen: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Serve a thread's agent tools to its agent over stdio MCP
    Mcp {
        #[arg(long)]
        thread: ThreadId,
    },
    #[command(flatten)]
    Op(Box<Op>),
    /// A command a plugin declares under `cli`
    #[command(external_subcommand)]
    Plugin(Vec<OsString>),
}

// The built-in command clap would suggest for a mistyped first word.
fn suggestion(arguments: &[OsString]) -> Option<String> {
    let error = Op::augment_subcommands(clap::Command::new("kg"))
        .try_get_matches_from(
            std::iter::once(OsString::from("kg")).chain(arguments.iter().cloned()),
        )
        .err()?;
    match error.get(ContextKind::SuggestedSubcommand)? {
        ContextValue::Strings(names) => names.first().cloned(),
        _ => None,
    }
}

fn plugin_cli(arguments: Vec<OsString>) -> Result<Op, OpError> {
    let mut words = arguments.into_iter().map(|word| {
        word.into_string()
            .map_err(|_| OpError::Invalid("plugin command arguments need UTF-8".into()))
    });
    let name = words.next().transpose()?.unwrap_or_default();
    let command = words.next().transpose()?.ok_or_else(|| {
        OpError::Invalid(format!(
            "kg {name} needs a command after it, or is not a kg command. Run kg --help."
        ))
    })?;
    let id = |key| std::env::var(key).ok().filter(|value| !value.is_empty());
    Ok(Op::Plugin(PluginOp::Cli {
        name,
        command,
        argv: words.collect::<Result<_, _>>()?,
        cwd: std::env::current_dir()?,
        thread_id: id("KG_THREAD_ID").map(ThreadId),
        project_id: id("KG_PROJECT_ID").map(ProjectId),
    }))
}

fn id_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    if error.kind() != ErrorKind::MissingRequiredArgument {
        return None;
    }
    let ContextValue::Strings(missing) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    let command = named_command(argv);
    let variables = missing
        .iter()
        .map(|shown| {
            command
                .get_arguments()
                .find(|arg| arg.to_string() == *shown)
                .and_then(Arg::get_env)
        })
        .collect::<Option<Vec<_>>>()?;
    let [variable] = variables.as_slice() else {
        return None;
    };
    Some(format!(
        "set {}, or pass the id",
        variable.to_string_lossy()
    ))
}

// Walks the subcommands from the front and skips flags, so `kg --json thread get` names `get`.
fn named_command(argv: &[String]) -> clap::Command {
    let mut command = Cli::command();
    command.build();
    for word in argv.iter().skip(1).filter(|word| !word.starts_with('-')) {
        match command.find_subcommand(word).cloned() {
            Some(next) => command = next,
            None => break,
        }
    }
    command
}

// A guessed verb another group spells differently names the command that exists, so `kg thread
// show` points at `kg thread get` instead of only refusing.
fn verb_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    if error.kind() != ErrorKind::InvalidSubcommand {
        return None;
    }
    let mut command = Cli::command();
    command.build();
    let mut path = String::from("kg");
    for word in argv.iter().skip(1).filter(|word| !word.starts_with('-')) {
        let Some(next) = command.find_subcommand(word).cloned() else {
            let has = |name: &str| {
                command
                    .get_subcommands()
                    .any(|child| child.get_name() == name && !child.is_hide_set())
            };
            let wanted = match word.as_str() {
                "show" | "info" | "status" | "view" | "describe" => "get",
                "get" => "show",
                "list" | "ls" | "all" if !has("list") => "get",
                _ => return None,
            };
            return has(wanted).then(|| format!("did you mean `{path} {wanted}`?"));
        };
        path.push(' ');
        path.push_str(word);
        command = next;
    }
    None
}

// `kg env set NAME` reads the value from stdin, so a value given after the name is explained.
fn value_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    let words: Vec<&str> = argv
        .iter()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .map(String::as_str)
        .take(2)
        .collect();
    (words == ["env", "set"])
        .then(|| "the value is read from stdin: echo value | kg env set NAME".into())
}

fn hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    id_hint(error, argv)
        .or_else(|| value_hint(error, argv))
        .or_else(|| verb_hint(error, argv))
}

// Lossy, so a word that is not UTF-8 cannot stop the error from being printed.
fn argv_words(words: impl IntoIterator<Item = OsString>) -> Vec<String> {
    words
        .into_iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect()
}

fn json_error(error: &clap::Error, argv: &[String]) -> String {
    invalid_json(
        &error.to_string(),
        hint(error, argv).as_deref().unwrap_or(""),
    )
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error)
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) =>
        {
            error.exit()
        }
        Err(error) => {
            let argv = argv_words(std::env::args_os());
            if argv.iter().any(|word| word == "--json") {
                let _ = out::line(json_error(&error, &argv));
            } else {
                eprint!("{error}");
                if let Some(note) = hint(&error, &argv) {
                    eprintln!("{note}");
                }
                if error.kind() == ErrorKind::MissingRequiredArgument
                    && argv
                        .iter()
                        .skip(1)
                        .map(String::as_str)
                        .eq(["plugin", "new"])
                {
                    eprintln!("Try: kg plugin new hello");
                }
            }
            return ExitCode::FAILURE;
        }
    };
    if cli.headless || cli.offscreen {
        let presentation = if cli.offscreen {
            kg_ui::Presentation::Offscreen
        } else {
            kg_ui::Presentation::Window
        };
        return match app::run(presentation) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("kg: {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    let reply = match cli.command.unwrap_or(Command::Op(Box::new(Op::Open))) {
        Command::Mcp { thread } => socket::location()
            .and_then(|location| Client::open(&location))
            .and_then(|mut client| {
                mcp::run(&thread, io::stdin().lock(), io::stdout().lock(), |op| {
                    client.call(&op)
                })
            })
            .map_err(OpError::from),
        Command::Op(op) => cli::run(*op, cli.json),
        Command::Plugin(arguments) => {
            let typed = arguments.clone();
            plugin_cli(arguments)
                .and_then(|op| cli::run(op, cli.json))
                .map_err(|error| match error {
                    OpError::NotFound(message) => OpError::NotFound(match suggestion(&typed) {
                        Some(name) => format!("{message}; did you mean {name}?"),
                        None => message,
                    }),
                    other => other,
                })
        }
    };
    match reply {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if cli.json {
                let _ = out::line(serde_json::json!(error));
            } else {
                eprintln!("kg: {error}");
            }
            ExitCode::FAILURE
        }
    }
}
