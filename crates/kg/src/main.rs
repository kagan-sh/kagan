#![expect(
    clippy::print_stderr,
    reason = "the CLI prints errors and notices to stderr"
)]

mod app;
mod cli;
mod data_folder;
mod folder;
mod host;
#[cfg(all(target_os = "macos", feature = "desktop"))]
mod icon;
mod local_socket;
mod mcp;
mod out;
#[cfg(windows)]
mod pipe;
mod preview;
mod prompt;
#[cfg(feature = "desktop")]
mod remote_host;
#[cfg(unix)]
mod signal;
mod socket;
#[cfg(test)]
mod tests;
mod update;

use std::{ffi::OsString, io, process::ExitCode};

use crate::cli::op::{OWN_THREAD, Op as CliOp, with_parent_clear, with_self};
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::parser::ValueSource;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use kg_domain::{Op, OpError, PluginOp, ProjectId, ThreadId, invalid_json};

#[derive(Parser)]
#[command(name = "kg", version, about = "kagan")]
struct Cli {
    /// Print compact JSON; failures print the error envelope
    #[arg(long, global = true)]
    json: bool,
    #[arg(
        long,
        global = true,
        value_name = "TARGET",
        help = "Send commands to a socket path or 127.0.0.1:<port>"
    )]
    connect: Option<OsString>,
    #[arg(
        long = "host",
        global = true,
        value_name = "ALIAS",
        conflicts_with = "connect",
        help = "Send commands to a paired host alias"
    )]
    host_alias: Option<String>,
    #[command(flatten)]
    launch: Launch,
    #[arg(
        long,
        global = true,
        help = "Start kagan with plugins paused and built-in views; grants and data are kept"
    )]
    safe_mode: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Args)]
struct Launch {
    #[arg(long, hide = true)]
    headless: bool,
    /// Start with windows that are never shown, for `kg ui` to drive and capture
    #[arg(long, hide = true, conflicts_with = "headless")]
    offscreen: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Serve a thread's agent tools to its agent over stdio MCP
    Mcp {
        #[arg(long)]
        thread: ThreadId,
    },
    #[command(about = "Run and manage the local host service")]
    Host {
        #[command(subcommand)]
        command: host::HostCommand,
    },
    #[command(about = "Pair with a host from its pairing URI, or connect to an address")]
    Connect {
        #[arg(
            value_name = "URI_OR_ADDR",
            help = "A kagan://pair?... URI or host address"
        )]
        target: String,
        #[arg(long, value_name = "NAME", help = "Save this host under an alias")]
        alias: Option<String>,
        #[arg(
            long,
            help = "Open the desktop window against a paired host alias or pairing URI"
        )]
        app: bool,
    },
    #[command(flatten)]
    Op(Box<CliOp>),
    /// A command a plugin declares under `cli`
    #[command(external_subcommand)]
    Plugin(Vec<OsString>),
}

// The built-in command clap would suggest for a mistyped first word.
fn suggestion(arguments: &[OsString]) -> Option<String> {
    let error = CliOp::augment_subcommands(clap::Command::new("kg"))
        .try_get_matches_from(
            std::iter::once(OsString::from("kg")).chain(arguments.iter().cloned()),
        )
        .err()?;
    match error.get(ContextKind::SuggestedSubcommand)? {
        ContextValue::Strings(names) => names.first().cloned(),
        _ => None,
    }
}

fn env_id(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn plugin_cli(arguments: Vec<OsString>) -> Result<Op, OpError> {
    let mut words = arguments.into_iter().map(|word| {
        word.into_string()
            .map_err(|_| OpError::Invalid("plugin command arguments need UTF-8".into()))
    });
    let name = words.next().transpose()?.unwrap_or_default();
    let command = words.next().transpose()?.unwrap_or_default();
    Ok(Op::Plugin(PluginOp::Cli {
        name,
        command,
        argv: words.collect::<Result<_, _>>()?,
        cwd: std::env::current_dir()?,
        thread_id: env_id("KG_THREAD_ID").map(ThreadId),
        project_id: env_id("KG_PROJECT_ID").map(ProjectId),
    }))
}

// A refusal says both ways to name the thread, so an empty id never reads as "this thread".
const SELF_HINT: &str = "pass the id, or --self to act on the thread that runs this command";
const NO_CALLER: &str =
    "--self needs KG_THREAD_ID, which a command outside a kagan thread does not have";

// `--self` belongs to those five commands only, and `--clear` to `thread parent` only. Both
// are on the command line, never on the op, because the op the app receives always names a thread.
fn command() -> clap::Command {
    with_parent_clear(with_self(Cli::command()))
}

// An id that only `KG_THREAD_ID` filled is refused, so an empty variable can never name the
// caller; `--self` is how a person says that this thread is the one meant.
fn thread_target(matches: &clap::ArgMatches) -> Result<(), OpError> {
    let Some(thread) = matches.subcommand_matches("thread") else {
        return Ok(());
    };
    let Some((verb, leaf)) = OWN_THREAD
        .into_iter()
        .find_map(|verb| thread.subcommand_matches(verb).map(|leaf| (verb, leaf)))
    else {
        return Ok(());
    };
    let named = leaf.value_source("id") == Some(ValueSource::CommandLine);
    let self_flag = leaf.get_flag("self_thread");
    match (named, self_flag) {
        (true, true) => {
            return Err(OpError::Invalid(format!(
                "kg thread {verb} takes a thread id or --self, not both"
            )));
        }
        (false, false) => {
            return Err(OpError::Invalid(format!(
                "kg thread {verb} needs a thread id; {SELF_HINT}"
            )));
        }
        (false, true) if !leaf.get_one::<ThreadId>("id").is_some_and(ThreadId::plain) => {
            return Err(OpError::Invalid(NO_CALLER.into()));
        }
        _ => {}
    }
    if verb == "archive"
        && named
        && leaf
            .get_one::<ThreadId>("id")
            .zip(env_id("KG_THREAD_ID"))
            .is_some_and(|(target, caller)| target.0 == caller)
    {
        return Err(OpError::Invalid(
            "kg thread archive refuses to archive the thread that runs this command; pass --self to archive it"
                .into(),
        ));
    }
    Ok(())
}

fn parent_target(matches: &clap::ArgMatches) -> Result<(), OpError> {
    let Some(thread) = matches.subcommand_matches("thread") else {
        return Ok(());
    };
    let Some(leaf) = thread.subcommand_matches("parent") else {
        return Ok(());
    };
    let named = leaf.value_source("parent_thread_id") == Some(ValueSource::CommandLine);
    match (named, leaf.get_flag("clear")) {
        (true, true) => Err(OpError::Invalid(
            "kg thread parent takes a parent id or --clear, not both".into(),
        )),
        (false, false) => Err(OpError::Invalid(
            "kg thread parent needs a parent id or --clear".into(),
        )),
        _ => Ok(()),
    }
}

fn id_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    if error.kind() != ErrorKind::MissingRequiredArgument {
        return None;
    }
    let ContextValue::Strings(missing) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    let (path, command, _) = walk_subcommands(argv);
    let own_thread = path.first().is_some_and(|&word| word == "thread")
        && path.get(1).is_some_and(|word| OWN_THREAD.contains(word));
    let thread_missing = command
        .get_arguments()
        .find(|arg| arg.get_id() == "id")
        .is_some_and(|id| missing.iter().any(|shown| *shown == id.to_string()));
    if own_thread && thread_missing {
        return Some(if argv.iter().any(|word| word == "--self") {
            NO_CALLER.into()
        } else {
            SELF_HINT.into()
        });
    }
    let mut hints = Vec::new();
    for shown in missing {
        let arg = command
            .get_arguments()
            .find(|arg| arg.to_string() == *shown)?;
        if let Some(variable) = arg.get_env() {
            let variable = variable.to_string_lossy().into_owned();
            let word = arg
                .get_long()
                .map_or_else(|| "the id".to_owned(), |long| format!("--{long}"));
            hints.push(format!("set {variable}, or pass {word}"));
        } else if path.as_slice() == ["mcp"] && arg.get_id() == "thread" {
            hints.push(match env_id("KG_THREAD_ID") {
                Some(id) => format!("run `kg mcp --thread {id}`"),
                None => "pass --thread <ID> (find it via `kg status --json`)".to_owned(),
            });
        } else {
            return None;
        }
    }
    let [hint] = hints.as_slice() else {
        return None;
    };
    Some(hint.clone())
}

fn positional_words(argv: &[String]) -> impl Iterator<Item = &str> {
    argv.iter()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .map(String::as_str)
}

// Walks the subcommands from the front and skips flags, so `kg --json thread get` names `get`.
fn walk_subcommands(argv: &[String]) -> (Vec<&str>, clap::Command, Option<&str>) {
    let mut command = Cli::command();
    command.build();
    let mut path = Vec::new();
    for word in positional_words(argv) {
        match command.find_subcommand(word).cloned() {
            Some(next) => {
                path.push(word);
                command = next;
            }
            None => return (path, command, Some(word)),
        }
    }
    (path, command, None)
}

// A guessed verb another group spells differently names the command that exists, so `kg thread
// show` points at `kg thread get` instead of only refusing.
fn verb_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    if error.kind() != ErrorKind::InvalidSubcommand {
        return None;
    }
    let (path, command, Some(word)) = walk_subcommands(argv) else {
        return None;
    };
    let has = |name: &str| {
        command
            .get_subcommands()
            .any(|child| child.get_name() == name && !child.is_hide_set())
    };
    let wanted = match word {
        "show" | "info" | "status" | "view" | "describe" => "get",
        "get" => "show",
        "list" | "ls" | "all" if !has("list") => "get",
        _ => return None,
    };
    if !has(wanted) {
        return None;
    }
    let prefix = if path.is_empty() {
        String::from("kg")
    } else {
        format!("kg {}", path.join(" "))
    };
    Some(format!("did you mean `{prefix} {wanted}`?"))
}

// `kg env set NAME` reads the value from stdin, so a value given after the name is explained.
fn value_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    let words: Vec<&str> = positional_words(argv).take(2).collect();
    (words == ["env", "set"])
        .then(|| "the value is read from stdin: echo value | kg env set NAME".into())
}

fn suggestion_hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    match error.kind() {
        ErrorKind::InvalidSubcommand => {
            let ContextValue::Strings(names) = error.get(ContextKind::SuggestedSubcommand)? else {
                return None;
            };
            let wanted = names.first()?;
            let (path, _, _) = walk_subcommands(argv);
            let prefix = if path.is_empty() {
                String::from("kg")
            } else {
                format!("kg {}", path.join(" "))
            };
            Some(format!("did you mean `{prefix} {wanted}`?"))
        }
        ErrorKind::UnknownArgument => {
            let wanted = match error.get(ContextKind::SuggestedArg)? {
                ContextValue::String(name) => name.clone(),
                ContextValue::StyledStr(name) => name.to_string(),
                ContextValue::Strings(names) => names.first()?.clone(),
                ContextValue::StyledStrs(names) => names.first()?.to_string(),
                _ => return None,
            };
            Some(format!("did you mean `{wanted}`?"))
        }
        _ => None,
    }
}

fn hint(error: &clap::Error, argv: &[String]) -> Option<String> {
    id_hint(error, argv)
        .or_else(|| value_hint(error, argv))
        .or_else(|| verb_hint(error, argv))
        .or_else(|| suggestion_hint(error, argv))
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
    let matches = match command().try_get_matches() {
        Ok(matches) => matches,
        Err(error) if is_display(&error) => error.exit(),
        Err(error) => return refuse(&error),
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => return refuse(&error),
    };
    if let Some(code) = app_connect(&cli) {
        return code;
    }
    if let Some(code) = launch(&cli) {
        return code;
    }
    if let Err(error) = thread_target(&matches).and_then(|()| parent_target(&matches)) {
        return report(&error, cli.json);
    }
    let connect = cli.connect.as_deref();
    let host_alias = cli.host_alias.as_deref();
    let reply = match cli.command.unwrap_or(Command::Op(Box::new(CliOp::Open))) {
        Command::Mcp { thread } => {
            let client = match (host_alias, connect) {
                (Some(alias), _) => socket::Client::connect_host(alias),
                (None, Some(target)) => socket::Client::connect_target(target),
                (None, None) => socket::location()
                    .and_then(|location| socket::Client::open(&location))
                    .map_err(OpError::from),
            };
            client.and_then(|mut client| {
                mcp::run(&thread, io::stdin().lock(), io::stdout().lock(), |op| {
                    client.call(&op)
                })
                .map_err(OpError::from)
            })
        }
        Command::Host { command } => {
            if connect.is_some() || host_alias.is_some() {
                Err(OpError::Invalid(
                    "--connect and --host cannot be used with `kg host`".into(),
                ))
            } else {
                host::run(&command, cli.json, cli.safe_mode)
            }
        }
        Command::Connect {
            target,
            alias,
            app: _,
        } => {
            if connect.is_some() || host_alias.is_some() {
                Err(OpError::Invalid(
                    "--connect and --host cannot be used with `kg connect`".into(),
                ))
            } else {
                cli::connect::run(&target, alias.as_deref(), cli.json)
            }
        }
        Command::Op(op) => {
            cli::run_with_host((*op).into(), cli.json, cli.safe_mode, connect, host_alias)
        }
        Command::Plugin(arguments) => {
            let typo = if connect.is_none() && host_alias.is_none() && app::no_app_listening() {
                mistyped_command(&arguments)
            } else {
                None
            };
            if let Some(error) = typo {
                Err(error)
            } else {
                let typed = arguments.clone();
                plugin_cli(arguments)
                    .and_then(|op| {
                        cli::run_with_host(op, cli.json, cli.safe_mode, connect, host_alias)
                    })
                    .map_err(|error| plugin_error(&typed, error))
            }
        }
    };
    match reply {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => report(&error, cli.json),
    }
}

fn mistyped_command(typed: &[OsString]) -> Option<OpError> {
    let nearest = suggestion(typed)?;
    let name = typed.first()?.to_string_lossy();
    Some(match typed.get(1) {
        None => OpError::Invalid(format!(
            "kg {name} needs a command after it, or is not a kg command. Did you mean `kg {nearest}`?"
        )),
        Some(command) => OpError::NotFound(format!(
            "no enabled plugin provides kg {name} {}; did you mean {nearest}?",
            command.to_string_lossy()
        )),
    })
}

fn plugin_error(typed: &[OsString], error: OpError) -> OpError {
    match error {
        OpError::NotFound(_) if typed.len() == 1 => {
            let name = typed[0].to_string_lossy();
            let hint = suggestion(typed).map_or_else(
                || "Run kg --help.".to_owned(),
                |nearest| format!("Did you mean `kg {nearest}`?"),
            );
            OpError::Invalid(format!(
                "kg {name} needs a command after it, or is not a kg command. {hint}"
            ))
        }
        OpError::NotFound(message) => OpError::NotFound(match suggestion(typed) {
            Some(name) => format!("{message}; did you mean {name}?"),
            None => message,
        }),
        other => other,
    }
}

#[cfg(feature = "desktop")]
fn app_connect(cli: &Cli) -> Option<ExitCode> {
    let Command::Connect {
        target,
        alias,
        app: true,
    } = cli.command.as_ref()?
    else {
        return None;
    };
    Some(connect_app(cli, target, alias.as_deref()))
}

#[cfg(not(feature = "desktop"))]
fn app_connect(cli: &Cli) -> Option<ExitCode> {
    matches!(&cli.command, Some(Command::Connect { app: true, .. })).then(|| refuse_headless(cli))
}

#[cfg(feature = "desktop")]
fn launch(cli: &Cli) -> Option<ExitCode> {
    match launch_mode(cli, app::no_app_listening) {
        LaunchMode::Headless => Some(finish(app::run(
            kg_ui::Presentation::Window,
            cli.safe_mode,
            false,
        ))),
        LaunchMode::Offscreen => Some(finish(app::run(
            kg_ui::Presentation::Offscreen,
            cli.safe_mode,
            false,
        ))),
        LaunchMode::Window => Some(finish(app::run(
            kg_ui::Presentation::Window,
            cli.safe_mode,
            true,
        ))),
        LaunchMode::Socket => None,
    }
}

#[cfg(not(feature = "desktop"))]
fn launch(cli: &Cli) -> Option<ExitCode> {
    if cli.launch.headless {
        return Some(finish(app::run_headless(cli.safe_mode, None, None)));
    }
    let bare = cli.command.is_none() && cli.connect.is_none() && cli.host_alias.is_none();
    if bare || cli.launch.offscreen || opens_desktop(cli) {
        return Some(refuse_headless(cli));
    }
    match launch_mode(cli, app::no_app_listening) {
        LaunchMode::Headless | LaunchMode::Offscreen | LaunchMode::Window => {
            Some(refuse_headless(cli))
        }
        LaunchMode::Socket => None,
    }
}

#[cfg(not(feature = "desktop"))]
fn refuse_headless(cli: &Cli) -> ExitCode {
    report(
        &OpError::Invalid(
            "this is the headless kagan build without the desktop app; start the host with `kg host run` or install it with `kg host install`, and talk to a paired host with `kg --host <alias>`".into(),
        ),
        cli.json,
    )
}

#[cfg(feature = "desktop")]
fn connect_app(cli: &Cli, target: &str, alias: Option<&str>) -> ExitCode {
    if cli.connect.is_some() || cli.host_alias.is_some() {
        return report(
            &OpError::Invalid("--connect and --host cannot be used with `kg connect`".into()),
            cli.json,
        );
    }
    if cli.launch.headless {
        return report(
            &OpError::Invalid("kg connect --app cannot run headless".into()),
            cli.json,
        );
    }
    let presentation = if cli.launch.offscreen {
        kg_ui::Presentation::Offscreen
    } else {
        kg_ui::Presentation::Window
    };
    match cli::connect::app_config(target, alias) {
        Ok(launch) => {
            app::run_remote(presentation, launch.config, launch.data_dir, launch.alias);
            ExitCode::SUCCESS
        }
        Err(error) => report(&error, cli.json),
    }
}

fn finish(result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kg: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaunchMode {
    Headless,
    Offscreen,
    Window,
    Socket,
}

fn launch_mode(cli: &Cli, no_app_listening: impl FnOnce() -> bool) -> LaunchMode {
    if cli.launch.headless {
        LaunchMode::Headless
    } else if cli.launch.offscreen {
        LaunchMode::Offscreen
    } else if (cli.safe_mode && cli.command.is_none()) || (opens_desktop(cli) && no_app_listening())
    {
        LaunchMode::Window
    } else {
        LaunchMode::Socket
    }
}

fn opens_desktop(cli: &Cli) -> bool {
    cli.connect.is_none()
        && cli.host_alias.is_none()
        && !cli.launch.headless
        && std::env::var_os("KG_NO_START").is_none_or(|value| value.is_empty())
        && match &cli.command {
            None => true,
            Some(Command::Op(op)) => matches!(**op, CliOp::Open),
            Some(_) => false,
        }
}

fn report(error: &OpError, json: bool) -> ExitCode {
    if json {
        let _ = out::line(serde_json::json!(error));
    } else {
        eprintln!("kg: {error}");
    }
    ExitCode::FAILURE
}

fn is_display(error: &clap::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    )
}

fn refuse(error: &clap::Error) -> ExitCode {
    let argv = argv_words(std::env::args_os());
    if argv.iter().any(|word| word == "--json") {
        let _ = out::line(json_error(error, &argv));
    } else {
        eprint!("{error}");
        if let Some(note) = hint(error, &argv) {
            eprintln!("hint: {note}");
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
    ExitCode::FAILURE
}

#[cfg(test)]
mod launch_tests {
    use clap::Parser as _;

    use super::{Cli, LaunchMode, launch_mode};

    fn mode(args: &[&str], no_app_listening: bool) -> LaunchMode {
        let cli = Cli::try_parse_from(args).unwrap_or_else(|error| panic!("{error}"));
        launch_mode(&cli, || no_app_listening)
    }

    #[test]
    fn interactive_launches_open_a_window_when_no_app_is_listening() {
        let _no_start = crate::tests::socket::unset_env("KG_NO_START");
        assert_eq!(mode(&["kg"], true), LaunchMode::Window);
        assert_eq!(mode(&["kg", "open"], true), LaunchMode::Window);
        assert_eq!(mode(&["kg", "--json", "open"], true), LaunchMode::Window);
        assert_eq!(mode(&["kg"], false), LaunchMode::Socket);
        assert_eq!(mode(&["kg", "project", "list"], true), LaunchMode::Socket);
        assert_eq!(mode(&["kg", "--host", "other"], true), LaunchMode::Socket);
        assert_eq!(
            mode(&["kg", "--host", "other", "open"], true),
            LaunchMode::Socket
        );
        assert_eq!(mode(&["kg", "--offscreen"], true), LaunchMode::Offscreen);
        assert_eq!(mode(&["kg", "--headless"], true), LaunchMode::Headless);
    }
}
