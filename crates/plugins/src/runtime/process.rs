use std::collections::BTreeMap;
use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use crate::module::{HostArguments, HostError, HostModule};
use crate::runtime::error_kind::UNLOADED;
use async_channel::{Receiver, Sender};
use futures::FutureExt as _;
use futures::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use gpui::{Entity, Task};
use kg_process::Process;
#[cfg(windows)]
use kg_process::pathext;
use serde::Deserialize;
use serde_json::json;

mod env;
pub(crate) use env::{EnvMode, ProgramOrigin, command, env_options};

use crate::area::{from_host, to_host, with_app};
use crate::manifest::{Env, Grant, KG_REFUSAL, Program, ProgramSource, is_kg};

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

pub(crate) fn take_pipe<T>(pipe: Option<T>, name: &str) -> Result<T, HostError> {
    pipe.ok_or_else(|| HostError::new(format!("missing {name}")))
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

async fn bounded(reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, HostError> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_OUTPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(error)?;
    if bytes.len() > MAX_OUTPUT_BYTES {
        return Err(HostError::new("process output is over 8 MiB"));
    }
    Ok(bytes)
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
    let out = bounded(stdout);
    let err = bounded(stderr);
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
    origin: ProgramOrigin,
    args: Vec<String>,
    cwd: PathBuf,
    env: EnvMode,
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
    if is_kg(&entry.name) {
        return Err(HostError::new(KG_REFUSAL));
    }
    let (program, origin) = match entry.from {
        ProgramSource::Path => (PathBuf::from(program), ProgramOrigin::HostSearch),
        ProgramSource::Data => (resolve_data(&entry.name, data_dir)?, ProgramOrigin::DataDir),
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
        origin,
        args,
        cwd,
        env: if matches!(entry.env, Some(Env::Inherit)) {
            EnvMode::Inherit
        } else {
            EnvMode::Isolated
        },
        extra,
        input: options.stdin,
        timeout,
    })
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
            origin,
            args,
            cwd,
            env,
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
                    return Err(HostError::new(UNLOADED));
                }
                let mut process = Process::spawn(
                    command(&program, origin, &args, &cwd, env, extra)?,
                    Stdio::piped(),
                    Stdio::piped(),
                    Stdio::piped(),
                )
                .map_err(error)?;
                let child = process.child();
                let stdin = take_pipe(child.stdin.take(), "stdin")?;
                let stdout = take_pipe(child.stdout.take(), "stdout")?;
                let stderr = take_pipe(child.stderr.take(), "stderr")?;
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
                    _ = cancelled => Err(HostError::new(UNLOADED)),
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
}
