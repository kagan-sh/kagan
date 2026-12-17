use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use crate::module::{HostArguments, HostError, HostModule};
use async_channel::{Receiver, Sender};
use futures::FutureExt as _;
use futures::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use gpui::{Entity, Task};
use kg_process::{Process, find_program, pathext};
use serde::Deserialize;
use serde_json::json;

use crate::area::{from_host, to_host, with_app};
use crate::manifest::{Env, Grant, Program, ProgramSource, is_forbidden_child_env};

#[derive(Default)]
pub(crate) struct Processes {
    next: u64,
    running: BTreeMap<String, Running>,
}

pub(crate) struct Running {
    pub(crate) kill: Sender<()>,
    pub(crate) finished: Receiver<()>,
    pub(crate) task: Task<()>,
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

    pub(crate) fn track(&mut self, key: String, running: Running) {
        self.running.insert(key, running);
    }

    pub(crate) fn untrack(&mut self, key: &str) {
        self.running.remove(key);
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunOptions {
    cwd: Option<PathBuf>,
    stdin: Option<String>,
    timeout_ms: Option<f64>,
    env: Option<BTreeMap<String, String>>,
}

const MAX_ENV_VALUE: usize = 4096;
pub(crate) const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_TIMEOUT: Duration = Duration::from_secs(600);

fn parse<T: serde::de::DeserializeOwned + Default>(args: &HostArguments) -> Result<T, HostError> {
    args.get(2).map_or_else(
        || Ok(T::default()),
        |value| serde_json::from_value(from_host(value)).map_err(error),
    )
}

fn error(error: impl std::fmt::Display) -> HostError {
    HostError::new(error.to_string())
}

fn capped_timeout(timeout_ms: Option<f64>) -> Result<Duration, HostError> {
    let timeout = timeout_ms.map_or_else(
        || Ok(Duration::from_mins(1)),
        |ms| Duration::try_from_secs_f64(ms / 1000.0),
    );
    timeout
        .map(|timeout| timeout.min(MAX_TIMEOUT))
        .map_err(error)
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
        "HOME" | "USERPROFILE" | "APPDATA" | "LOCALAPPDATA" | "LANG" | "TERM" | "PATH"
    ) || key.starts_with("XDG_")
}

fn is_kagan_env(key: &OsStr) -> bool {
    let upper = key.to_string_lossy().to_ascii_uppercase();
    upper.starts_with("KG_") || upper.starts_with("KAGAN_")
}

fn leaks_token(key: &OsStr) -> bool {
    let key = env_key(key);
    key == "SSH_AUTH_SOCK" || key.starts_with("GH_")
}

pub(crate) fn filtered_env(
    vars: impl Iterator<Item = (OsString, OsString)>,
    inherit: bool,
    from_data: bool,
) -> Vec<(OsString, OsString)> {
    vars.filter(|(key, _)| {
        !is_kagan_env(key) && (inherit || env_allowed(key)) && (!from_data || !leaks_token(key))
    })
    .collect()
}

pub(crate) fn command(
    program: &Path,
    from_data: bool,
    args: &[String],
    cwd: &Path,
    inherit: bool,
    extra: Vec<(OsString, OsString)>,
) -> Result<Command, HostError> {
    let path = kg_process::user_path().and_then(|path| absolute_only(&path));
    let mut env = with_path(
        filtered_env(std::env::vars_os(), inherit, from_data),
        path.as_deref(),
    );
    env.extend(extra);
    let program = if from_data {
        program.to_owned()
    } else {
        find_program(program, path.as_deref(), pathext().as_deref())
            .ok_or_else(|| HostError::new(format!("program {} not found", program.display())))?
    };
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
    stdout: impl AsyncRead + Unpin,
    stderr: impl AsyncRead + Unpin,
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
        stdout
            .take(MAX_OUTPUT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(error)?;
        if bytes.len() > MAX_OUTPUT_BYTES {
            return Err(HostError::new("process output is over 8 MiB"));
        }
        Ok::<_, HostError>(bytes)
    };
    let err = async {
        let mut bytes = Vec::new();
        stderr
            .take(MAX_OUTPUT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(error)?;
        if bytes.len() > MAX_OUTPUT_BYTES {
            return Err(HostError::new("process output is over 8 MiB"));
        }
        Ok::<_, HostError>(bytes)
    };
    let ((), stdout, stderr, status) = futures::try_join!(input, out, err, status)?;
    Ok(json!({
        "exitCode": status.code(),
        "stdout": String::from_utf8_lossy(&stdout),
        "stderr": String::from_utf8_lossy(&stderr)
    }))
}

// A granted program runs in the plugin's folder or a project folder, never in one the plugin made up.
fn allowed_folder(
    cx: &gpui::App,
    cwd: &Path,
    root: &Path,
    data_dir: &Path,
) -> Result<PathBuf, String> {
    let wanted = dunce::canonicalize(cwd).map_err(|error| {
        format!(
            "cannot use {} as the working folder: {error}",
            cwd.display()
        )
    })?;
    let main = dunce::canonicalize(root)
        .map_err(|error| format!("cannot read {}: {error}", root.display()))?;
    if wanted == main {
        return Ok(wanted);
    }
    if dunce::canonicalize(data_dir).is_ok_and(|data| wanted.starts_with(&data)) {
        return Ok(wanted);
    }
    let workspace = kg_core::Workspace::global(cx);
    let listed = workspace
        .read(cx)
        .folders(cx)
        .into_iter()
        .any(|folder| dunce::canonicalize(folder).is_ok_and(|folder| folder == wanted));
    if listed {
        Ok(wanted)
    } else {
        Err(format!(
            "{} is not the plugin's folder or a project folder, so a granted program may not run there",
            cwd.display()
        ))
    }
}

pub(crate) fn resolve_data(name: &str, data_dir: &Path) -> Result<PathBuf, HostError> {
    let data_canon = dunce::canonicalize(data_dir)
        .map_err(|cause| error(format!("cannot read the plugin's data folder: {cause}")))?;
    let candidate = data_dir.join(name);
    #[cfg(windows)]
    let candidate = probe_pathext(candidate);
    let target = dunce::canonicalize(&candidate)
        .map_err(|cause| error(format!("cannot read {name}: {cause}")))?;
    if !(target.starts_with(&data_canon) && target != data_canon && target.is_file()) {
        return Err(HostError::new(format!(
            "{name} must be a file inside the plugin's data folder"
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let metadata = target
            .metadata()
            .map_err(|cause| error(format!("cannot read {name}: {cause}")))?;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(HostError::new(format!("{name} is not executable")));
        }
    }
    Ok(target)
}

#[cfg(windows)]
fn probe_pathext(candidate: PathBuf) -> PathBuf {
    if candidate.extension().is_some() || candidate.is_file() {
        return candidate;
    }
    let Some(pathext) = pathext() else {
        return candidate;
    };
    for extension in pathext
        .to_string_lossy()
        .split(';')
        .filter(|extension| !extension.is_empty())
    {
        let mut trial = candidate.clone().into_os_string();
        trial.push(extension);
        if Path::new(&trial).is_file() {
            return PathBuf::from(trial);
        }
    }
    candidate
}

struct Call {
    program: PathBuf,
    from_data: bool,
    args: Vec<String>,
    cwd: PathBuf,
    inherit: bool,
    extra: Vec<(OsString, OsString)>,
    input: Option<String>,
    timeout: Duration,
}

// The plugin's run request, checked against its grant.
fn call(
    arguments: &HostArguments,
    granted: &[Program],
    root: &Path,
    data_dir: &Path,
) -> Result<Call, HostError> {
    let program = arguments.string(0)?;
    let entry = granted
        .iter()
        .find(|entry| entry.name == program)
        .ok_or_else(|| HostError::new(format!("program {program} is not granted for run")))?;
    if Path::new(&entry.name)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("kg") || name.eq_ignore_ascii_case("kg.exe"))
    {
        return Err(HostError::new(
            "kg cannot be granted to a plugin: use the host's own calls",
        ));
    }
    let (program, from_data) = match entry.from {
        ProgramSource::Path => (PathBuf::from(program), false),
        ProgramSource::Data => (resolve_data(&entry.name, data_dir)?, true),
    };
    let args: Vec<String> =
        serde_json::from_value(from_host(arguments.value(1)?)).map_err(error)?;
    let options: RunOptions = parse(arguments)?;
    let wanted = options.cwd.unwrap_or_else(|| root.to_owned());
    let cwd = with_app(|cx| allowed_folder(cx, &wanted, root, data_dir))
        .and_then(|folder| folder.map_err(HostError::new))?;
    let extra = env_options(&entry.allow_env, options.env.as_ref(), "run")?;
    let timeout = capped_timeout(options.timeout_ms)?;
    Ok(Call {
        program,
        from_data,
        args,
        cwd,
        inherit: matches!(entry.env, Some(Env::Inherit)),
        extra,
        input: options.stdin,
        timeout,
    })
}

pub(crate) fn env_options(
    allow_env: &BTreeSet<String>,
    env: Option<&BTreeMap<String, String>>,
    kind: &str,
) -> Result<Vec<(OsString, OsString)>, HostError> {
    let mut extra = Vec::new();
    if let Some(env) = env {
        for (key, value) in env {
            if !allow_env.contains(key) {
                return Err(HostError::new(format!(
                    "environment variable {key} is not granted for {kind}"
                ))
                .with_kind("not-granted"));
            }
            if is_forbidden_child_env(key) {
                return Err(HostError::new(format!(
                    "environment variable {key} cannot be set for {kind}"
                ))
                .with_kind("invalid"));
            }
            if value.contains('\0') {
                return Err(HostError::new(format!(
                    "environment variable {key} cannot hold a NUL byte"
                ))
                .with_kind("invalid"));
            }
            if value.len() > MAX_ENV_VALUE {
                return Err(HostError::new(format!(
                    "environment variable {key} is longer than {MAX_ENV_VALUE} bytes"
                ))
                .with_kind("invalid"));
            }
            extra.push((OsString::from(key.as_str()), OsString::from(value.as_str())));
        }
    }
    Ok(extra)
}

fn run(
    module: HostModule,
    owner: &Entity<Processes>,
    grant: &Grant,
    root: &Path,
    data_dir: &Path,
) -> HostModule {
    let run_owner = owner.clone();
    let run = grant.powers.run.clone();
    let run_root = root.to_owned();
    let run_data = data_dir.to_owned();
    module.async_function("run", move |arguments| {
        let Call {
            program,
            from_data,
            args,
            cwd,
            inherit,
            extra,
            input,
            timeout,
        } = call(arguments, &run, &run_root, &run_data)?;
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
                    command(&program, from_data, &args, &cwd, inherit, extra)?,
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

pub(crate) const DECLARATIONS: &str = "export function run(program: string, args: string[], options?: { cwd?: string; stdin?: string; timeoutMs?: number; env?: Record<string, string> }): Promise<{ exitCode: number | null; stdout: string; stderr: string }>;";

pub(crate) fn module(
    owner: &Entity<Processes>,
    grant: &Grant,
    root: &Path,
    data_dir: &Path,
) -> HostModule {
    run(
        HostModule::new("kagan/process").declarations(DECLARATIONS),
        owner,
        grant,
        root,
        data_dir,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_program_gets_no_host_socket_or_data_folder() {
        for name in ["KG_DATA_DIR", "KG_SOCKET", "KAGAN_STATE", "kg_thread_id"] {
            assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
            assert!(is_kagan_env(std::ffi::OsStr::new(name)), "{name}");
        }
        let vars = [
            (OsString::from("KG_DATA_DIR"), OsString::from("/data")),
            (OsString::from("KAGAN_STATE"), OsString::from("state")),
            (OsString::from("HOME"), OsString::from("/home")),
        ];
        assert_eq!(
            filtered_env(vars.iter().cloned(), false, false),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "the allowlist keeps HOME and drops the host's own names"
        );
        assert_eq!(
            filtered_env(vars.iter().cloned(), true, false),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "env inherit still drops the host's own names"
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
        for name in ["SSH_AUTH_SOCK", "GH_TOKEN", "GH_ENTERPRISE_TOKEN"] {
            assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
            assert!(leaks_token(std::ffi::OsStr::new(name)), "{name}");
        }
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
            ("SSH_AUTH_SOCK", "sock"),
            ("SECRET", "no"),
        ]
        .into_iter()
        .map(|(key, value)| {
            (
                std::ffi::OsString::from(key),
                std::ffi::OsString::from(value),
            )
        });
        let kept: Vec<_> = filtered_env(vars, false, false)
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
        ];
        #[cfg(not(windows))]
        let expected = [
            ("HOME", "home"),
            ("PATH", "path"),
            ("XDG_RUNTIME_DIR", "xdg"),
        ];
        assert_eq!(
            kept,
            expected.map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
        // The app's own data folder and socket left the allowlist: a grant names powers,
        // not the host's private files.
        for (key, _) in &kept {
            assert!(
                !key.to_ascii_uppercase().starts_with("KG_"),
                "the allowlist kept {key}"
            );
        }
    }

    #[test]
    fn a_timeout_is_capped_at_ten_minutes() {
        assert_eq!(
            capped_timeout(None).unwrap(),
            Duration::from_secs(60),
            "no timeout still waits a minute"
        );
        assert_eq!(
            capped_timeout(Some(1000.0)).unwrap(),
            Duration::from_secs(1)
        );
        assert_eq!(
            capped_timeout(Some(3_600_000.0)).unwrap(),
            MAX_TIMEOUT,
            "an hour is capped at ten minutes"
        );
        assert!(capped_timeout(Some(f64::NAN)).is_err());
        assert!(capped_timeout(Some(-1.0)).is_err());
    }

    #[test]
    fn output_over_eight_mib_is_refused() {
        use futures::io::Cursor;
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt as _;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt as _;

        let run = |stdout: Vec<u8>, stderr: Vec<u8>| {
            futures::executor::block_on(pipes(
                Cursor::new(Vec::new()),
                Cursor::new(stdout),
                Cursor::new(stderr),
                futures::future::ready(Ok(ExitStatus::from_raw(0))),
                None,
            ))
        };
        run(vec![b'x'; 1024], vec![b'y'; 1024]).unwrap();
        run(vec![b'x'; MAX_OUTPUT_BYTES], vec![b'y'; MAX_OUTPUT_BYTES]).unwrap();
        for (stdout, stderr) in [
            (vec![b'x'; MAX_OUTPUT_BYTES + 1], Vec::new()),
            (Vec::new(), vec![b'y'; MAX_OUTPUT_BYTES + 1]),
        ] {
            let error = run(stdout, stderr).unwrap_err().to_string();
            assert!(error.contains("8 MiB"), "{error}");
        }
    }

    #[test]
    fn a_data_binary_never_sees_host_tokens() {
        let vars = [
            (OsString::from("GH_TOKEN"), OsString::from("secret")),
            (OsString::from("SSH_AUTH_SOCK"), OsString::from("/sock")),
            (OsString::from("KG_SOCKET"), OsString::from("/sock")),
            (OsString::from("HOME"), OsString::from("/home")),
        ];
        let host = filtered_env(vars.iter().cloned(), true, false);
        for token in ["GH_TOKEN", "SSH_AUTH_SOCK"] {
            assert!(
                host.iter().any(|(key, _)| key == OsStr::new(token)),
                "a host program keeps {token}: {host:?}"
            );
        }
        assert_eq!(
            filtered_env(vars.iter().cloned(), true, true),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "a data binary drops tokens and host names"
        );
    }
}
