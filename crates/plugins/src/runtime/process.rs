use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use futures::FutureExt as _;
use futures::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use gpui_kit::{Entity, Task};
use gpui_shell::{HostArguments, HostError, HostModule};
use kg_process::{Process, find_program, pathext};
use serde::Deserialize;
use serde_json::json;

use crate::area::{from_host, to_host, with_app};
use crate::manifest::{Env, Grant};

#[derive(Default)]
pub(crate) struct Processes {
    next: u64,
    running: BTreeMap<String, Running>,
}

struct Running {
    kill: Sender<()>,
    finished: Receiver<()>,
    task: Task<()>,
}

impl Processes {
    // A receiver closes when its worker has finished killing the process tree.
    pub(crate) fn close(&mut self) -> Vec<Receiver<()>> {
        for running in self.running.values() {
            running.kill.close();
        }
        // Keep workers alive to reap their children after they kill the tree.
        std::mem::take(&mut self.running)
            .into_values()
            .map(|running| {
                running.task.detach();
                running.finished
            })
            .collect()
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunOptions {
    cwd: Option<PathBuf>,
    stdin: Option<String>,
    timeout_ms: Option<f64>,
}

fn parse<T: serde::de::DeserializeOwned + Default>(args: &HostArguments) -> Result<T, HostError> {
    args.get(2).map_or_else(
        || Ok(T::default()),
        |value| serde_json::from_value(from_host(value)).map_err(error),
    )
}

fn error(error: impl std::fmt::Display) -> HostError {
    HostError::new(error.to_string())
}

fn env_key(key: &OsStr) -> String {
    let mut key = key.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.make_ascii_uppercase();
    }
    key
}

fn env_allowed(key: &OsStr) -> bool {
    let key = env_key(key);
    matches!(
        key.as_str(),
        "HOME"
            | "USERPROFILE"
            | "APPDATA"
            | "LOCALAPPDATA"
            | "SSH_AUTH_SOCK"
            | "LANG"
            | "TERM"
            | "PATH"
    ) || key.starts_with("XDG_")
        || key.starts_with("GH_")
}

fn filtered_env(
    vars: impl Iterator<Item = (OsString, OsString)>,
    inherit: bool,
) -> Vec<(OsString, OsString)> {
    vars.filter(|(key, _)| inherit || env_allowed(key))
        .collect()
}

fn environment(inherit: bool) -> Vec<(OsString, OsString)> {
    filtered_env(std::env::vars_os(), inherit)
}

fn command(
    program: &Path,
    args: &[String],
    cwd: &Path,
    inherit: bool,
) -> Result<Command, HostError> {
    let path = kg_process::user_path().and_then(|path| absolute_only(&path));
    let env = with_path(environment(inherit), path.as_deref());
    let program = find_program(program, path.as_deref(), pathext().as_deref())
        .ok_or_else(|| HostError::new(format!("program {} not found", program.display())))?;
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(env).current_dir(cwd);
    Ok(command)
}

// Keeps only the absolute folders of `path`. A relative one would search inside the run's folder, which may be a cloned repo.
fn absolute_only(path: &OsStr) -> Option<OsString> {
    let dirs: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .collect();
    std::env::join_paths(dirs).ok()
}

// Sets `PATH` to the login shell's, so the program and the helpers it starts are found as they are in a terminal.
fn with_path(
    mut env: Vec<(OsString, OsString)>,
    path: Option<&OsStr>,
) -> Vec<(OsString, OsString)> {
    let Some(path) = path else {
        return env;
    };
    env.retain(|(key, _)| env_key(key) != "PATH");
    env.push((OsString::from("PATH"), path.to_owned()));
    env
}

async fn pipes(
    mut stdin: impl AsyncWrite + Unpin,
    mut stdout: impl AsyncRead + Unpin,
    mut stderr: impl AsyncRead + Unpin,
    status: impl Future<Output = Result<ExitStatus, HostError>>,
    input: Option<String>,
) -> Result<serde_json::Value, HostError> {
    let input = async {
        if let Some(input) = input {
            stdin.write_all(input.as_bytes()).await.map_err(error)?;
        }
        drop(stdin);
        Ok::<_, HostError>(())
    };
    let out = async {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await.map_err(error)?;
        Ok::<_, HostError>(bytes)
    };
    let err = async {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).await.map_err(error)?;
        Ok::<_, HostError>(bytes)
    };
    let ((), stdout, stderr, status) = futures::try_join!(input, out, err, status)?;
    Ok(json!({
        "exitCode": status.code(),
        "stdout": String::from_utf8_lossy(&stdout),
        "stderr": String::from_utf8_lossy(&stderr)
    }))
}

// A granted program runs in the plugin's own folder or in a folder kagan lists, never in a folder
// the plugin made up: the program has the person's files, so its starting point is kagan's choice.
fn allowed_folder(cx: &gpui_kit::App, cwd: &Path, root: &Path) -> Result<PathBuf, String> {
    let wanted = std::fs::canonicalize(cwd).map_err(|error| {
        format!(
            "cannot use {} as the working folder: {error}",
            cwd.display()
        )
    })?;
    let main = std::fs::canonicalize(root)
        .map_err(|error| format!("cannot read {}: {error}", root.display()))?;
    if wanted == main {
        return Ok(wanted);
    }
    let workspace = kg_core::Workspace::global(cx);
    let listed = workspace
        .read(cx)
        .folders(cx)
        .into_iter()
        .any(|folder| std::fs::canonicalize(folder).is_ok_and(|folder| folder == wanted));
    if listed {
        Ok(wanted)
    } else {
        Err(format!(
            "{} is not the plugin's folder or a project folder, so a granted program may not run there",
            cwd.display()
        ))
    }
}

struct Call {
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    inherit: bool,
    input: Option<String>,
    timeout: Duration,
}

// What the plugin asked to run, checked against its grant: a program it may run, in a folder
// kagan allows, with the environment and time its grant names.
fn call(
    arguments: &HostArguments,
    granted: &[crate::manifest::Program],
    root: &Path,
) -> Result<Call, HostError> {
    let program = arguments.string(0)?;
    let entry = granted
        .iter()
        .find(|entry| entry.program == program)
        .ok_or_else(|| HostError::new(format!("program {program} is not granted for run")))?;
    if entry.program.eq_ignore_ascii_case("kg") || entry.program.eq_ignore_ascii_case("kg.exe") {
        return Err(HostError::new(
            "kg cannot be granted to a plugin: use the host's own calls",
        ));
    }
    let args: Vec<String> =
        serde_json::from_value(from_host(arguments.value(1)?)).map_err(error)?;
    let options: RunOptions = parse(arguments)?;
    let wanted = options.cwd.unwrap_or_else(|| root.to_owned());
    let cwd = with_app(|cx| allowed_folder(cx, &wanted, root))
        .and_then(|folder| folder.map_err(HostError::new))?;
    let timeout = options
        .timeout_ms
        .map_or_else(
            || Ok(Duration::from_mins(1)),
            |ms| Duration::try_from_secs_f64(ms / 1000.0),
        )
        .map_err(error)?;
    Ok(Call {
        program: PathBuf::from(program),
        args,
        cwd,
        inherit: matches!(entry.env, Some(Env::Inherit)),
        input: options.stdin,
        timeout,
    })
}

fn run(module: HostModule, owner: &Entity<Processes>, grant: &Grant, root: &Path) -> HostModule {
    let run_owner = owner.clone();
    let run = grant.powers.run.clone();
    let run_root = root.to_owned();
    module.async_function("run", move |arguments| {
        let Call {
            program,
            args,
            cwd,
            inherit,
            input,
            timeout,
        } = call(arguments, &run, &run_root)?;
        let (kill, killed) = async_channel::bounded(1);
        let (finish, exited) = async_channel::bounded::<()>(1);
        let task = with_app(|cx| {
            let executor = cx.background_executor().clone();
            let timer_executor = executor.clone();
            let task = executor.spawn(async move {
                let _finish = finish;
                if killed.is_closed() {
                    return Err(HostError::new("the plugin was unloaded"));
                }
                let mut process = Process::spawn(
                    command(&program, &args, &cwd, inherit)?,
                    Stdio::piped(),
                    Stdio::piped(),
                    Stdio::piped(),
                )
                .map_err(error)?;
                let child = process.child();
                let stdin = child
                    .stdin
                    .take()
                    .ok_or_else(|| HostError::new("missing stdin"))?;
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| HostError::new("missing stdout"))?;
                let stderr = child
                    .stderr
                    .take()
                    .ok_or_else(|| HostError::new("missing stderr"))?;
                let status = async {
                    let status = process.child().status().await.map_err(error)?;
                    process.kill();
                    Ok(status)
                };
                let output =
                    async { Ok(to_host(pipes(stdin, stdout, stderr, status, input).await?)) }
                        .fuse();
                let timer = timer_executor.timer(timeout).fuse();
                let cancelled = killed.recv().fuse();
                futures::pin_mut!(output, timer, cancelled);
                futures::select_biased! {
                    result = output => result,
                    _ = cancelled => Err(HostError::new("the plugin was unloaded")),
                    () = timer => Err(HostError::new("process timed out")),
                }
            });
            let (done, reply) = async_channel::bounded(1);
            let id = run_owner.update(cx, |owner, _| {
                owner.next += 1;
                owner.next.to_string()
            });
            let finished = id.clone();
            let owner = run_owner.downgrade();
            let task = cx.spawn(async move |cx| {
                // The caller may have stopped waiting, and the owner is gone once the plugin unloads.
                let _ = done.send(task.await).await;
                let _ = owner.update(cx, |owner, _| {
                    owner.running.remove(&finished);
                });
            });
            run_owner.update(cx, |owner, _| {
                owner.running.insert(
                    id,
                    Running {
                        kill,
                        finished: exited,
                        task,
                    },
                );
            });
            reply
        })?;
        Ok(async move { task.recv().await.map_err(error)? })
    })
}

pub(crate) const DECLARATIONS: &str = "export function run(program: string, args: string[], options?: { cwd?: string; stdin?: string; timeoutMs?: number }): Promise<{ exitCode: number | null; stdout: string; stderr: string }>;";

pub(crate) fn module(owner: &Entity<Processes>, grant: &Grant, root: &Path) -> HostModule {
    run(
        HostModule::new("kagan/process").declarations(DECLARATIONS),
        owner,
        grant,
        root,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_program_gets_no_host_socket_or_data_folder() {
        for name in ["KG_DATA_DIR", "KG_SOCKET"] {
            assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
        }
        let vars = [
            (OsString::from("KG_DATA_DIR"), OsString::from("/data")),
            (OsString::from("HOME"), OsString::from("/home")),
        ];
        assert_eq!(
            filtered_env(vars.iter().cloned(), false),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "the allowlist keeps HOME and drops the host's own names"
        );
        assert_eq!(
            filtered_env(vars.iter().cloned(), true).len(),
            2,
            "env: inherit keeps the full environment"
        );
    }

    #[test]
    fn only_absolute_folders_go_on_the_path() {
        let absolute = std::env::temp_dir();
        let tools = absolute.join("tools");
        let input = std::env::join_paths([
            absolute.as_path(),
            Path::new(""),
            Path::new("node_modules/.bin"),
            Path::new("bin"),
            tools.as_path(),
        ])
        .unwrap();
        let kept = absolute_only(&input).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&kept).collect();
        assert_eq!(dirs, [absolute, tools]);
    }

    #[test]
    fn the_login_path_replaces_the_app_path_and_keeps_the_rest() {
        let env = vec![
            (OsString::from("HOME"), OsString::from("home")),
            (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
        ];
        let replaced = with_path(env.clone(), Some(OsStr::new("/opt/homebrew/bin:/usr/bin")));
        let paths: Vec<_> = replaced
            .iter()
            .filter(|(key, _)| env_key(key) == "PATH")
            .map(|(_, value)| value.to_string_lossy().into_owned())
            .collect();
        assert_eq!(paths, ["/opt/homebrew/bin:/usr/bin"]);
        assert!(
            replaced
                .iter()
                .any(|(key, value)| key == "HOME" && value == "home")
        );
        assert_eq!(with_path(env.clone(), None), env);
    }

    #[test]
    fn allowlist_keeps_env_key_case_exact_except_on_windows() {
        let vars = [
            ("HOME", "home"),
            ("Home", "folded"),
            ("PATH", "path"),
            ("Path", "folded-path"),
            ("XDG_RUNTIME_DIR", "xdg"),
            ("xdg_runtime_dir", "folded-xdg"),
            ("KG_DATA_DIR", "data"),
            ("kg_data_dir", "folded-data"),
            ("KG_SOCKET", "socket"),
            ("kg_socket", "folded-socket"),
            ("GH_TOKEN", "gh"),
            ("gh_token", "folded-gh"),
            ("SECRET", "no"),
        ]
        .into_iter()
        .map(|(key, value)| {
            (
                std::ffi::OsString::from(key),
                std::ffi::OsString::from(value),
            )
        });
        let kept: Vec<_> = filtered_env(vars, false)
            .into_iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect();
        #[cfg(windows)]
        let expected = [
            ("HOME", "home"),
            ("Home", "folded"),
            ("PATH", "path"),
            ("Path", "folded-path"),
            ("XDG_RUNTIME_DIR", "xdg"),
            ("xdg_runtime_dir", "folded-xdg"),
            ("GH_TOKEN", "gh"),
            ("gh_token", "folded-gh"),
        ];
        #[cfg(not(windows))]
        let expected = [
            ("HOME", "home"),
            ("PATH", "path"),
            ("XDG_RUNTIME_DIR", "xdg"),
            ("GH_TOKEN", "gh"),
        ];
        assert_eq!(
            kept,
            expected.map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
        // The app's own data folder and socket left the allowlist: a grant names powers,
        // not the host's private files (decision D-plugin-power).
        for (key, _) in &kept {
            assert!(
                !key.to_ascii_uppercase().starts_with("KG_"),
                "the allowlist kept {key}"
            );
        }
    }
}
