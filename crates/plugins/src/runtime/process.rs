use std::collections::BTreeMap;
use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use crate::module::{HostArguments, HostError, HostModule};
use crate::runtime::error_kind::UNLOADED;
use futures::FutureExt as _;
use futures::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use kg_core::{Runtime, WorkspaceHandle};
use kg_process::Process;
#[cfg(windows)]
use kg_process::pathext;
use serde::Deserialize;
use serde_json::json;

mod env;
pub(crate) use env::{EnvMode, ProgramOrigin, command, env_options};
mod processes;
pub(crate) use processes::Processes;

use crate::area::{from_host, to_host};
use crate::manifest::{Env, Grant, KG_REFUSAL, Program, ProgramSource, is_kg};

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
    folders: &[PathBuf],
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
    let listed = folders
        .iter()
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

struct Request {
    program: String,
    source: ProgramSource,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    env: Option<Env>,
    extra: Vec<(OsString, OsString)>,
    input: Option<String>,
    timeout: Duration,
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
fn call(arguments: &HostArguments, granted: &[Program]) -> Result<Request, HostError> {
    let program = arguments.string(0)?;
    let entry = granted
        .iter()
        .find(|entry| entry.name == program)
        .ok_or_else(|| HostError::new(format!("program {program} is not granted for run")))?;
    if is_kg(&entry.name) {
        return Err(HostError::new(KG_REFUSAL));
    }
    let args: Vec<String> =
        serde_json::from_value(from_host(arguments.value(1)?)).map_err(error)?;
    let options: RunOptions = parse(arguments)?;
    let extra = env_options(&entry.allow_env, options.env.as_ref(), "run")?;
    let timeout = capped_timeout(options.timeout_ms)?;
    Ok(Request {
        program: program.to_owned(),
        source: entry.from,
        args,
        cwd: options.cwd,
        env: entry.env,
        extra,
        input: options.stdin,
        timeout,
    })
}

async fn prepare(
    runtime: &Runtime,
    request: Request,
    root: &Path,
    data_dir: &Path,
    workspace: &WorkspaceHandle,
) -> Result<Call, HostError> {
    let folders = workspace
        .read(|workspace, _| workspace.folders())
        .map_err(error)?;
    let root = root.to_path_buf();
    let data_dir = data_dir.to_path_buf();
    runtime
        .spawn_blocking(move || {
            let Request {
                program,
                source,
                args,
                cwd,
                env,
                extra,
                input,
                timeout,
            } = request;
            let (program, origin) = match source {
                ProgramSource::Path => (PathBuf::from(program), ProgramOrigin::HostSearch),
                ProgramSource::Data => (resolve_data(&program, &data_dir)?, ProgramOrigin::DataDir),
            };
            let wanted = cwd.unwrap_or_else(|| root.clone());
            let cwd =
                allowed_folder(&folders, &wanted, &root, &data_dir).map_err(HostError::new)?;
            Ok(Call {
                program,
                origin,
                args,
                cwd,
                env: if matches!(env, Some(Env::Inherit)) {
                    EnvMode::Inherit
                } else {
                    EnvMode::Isolated
                },
                extra,
                input,
                timeout,
            })
        })
        .await
}

async fn wait_status(process: &mut Process, runtime: &Runtime) -> Result<ExitStatus, HostError> {
    #[cfg(unix)]
    {
        while !process.has_exited().map_err(error)? {
            runtime.timer(Duration::from_millis(5)).await;
        }
        process.kill();
        let status = process.child().status().await.map_err(error)?;
        process.mark_reaped();
        Ok(status)
    }
    #[cfg(not(unix))]
    {
        let _ = runtime;
        let status = process.child().status().await.map_err(error)?;
        process.kill();
        Ok(status)
    }
}

fn run(
    module: HostModule,
    owner: &Arc<Processes>,
    grant: &Grant,
    root: &Path,
    data_dir: &Path,
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
) -> HostModule {
    let run_owner = owner.clone();
    let run = grant.powers.run.clone();
    let run_root = root.to_owned();
    let run_data = data_dir.to_owned();
    let run_workspace = workspace.clone();
    let run_runtime = runtime.clone();
    module.async_function("run", move |arguments| {
        let request = call(arguments, &run)?;
        let root = run_root.clone();
        let data_dir = run_data.clone();
        let workspace = run_workspace.clone();
        let (kill, killed) = async_channel::bounded(1);
        let (finish, exited) = async_channel::bounded::<()>(1);
        let runtime = run_runtime.clone();
        let prepare_runtime = runtime.clone();
        let timer_runtime = runtime.clone();
        let (done, reply) = async_channel::bounded(1);
        let key = run_owner.next_id();
        run_owner.spawn(&runtime, key, kill, exited, async move {
            let _finish = finish;
            let outcome = async move {
                if killed.is_closed() {
                    return Err(HostError::new(UNLOADED));
                }
                let Call {
                    program,
                    origin,
                    args,
                    cwd,
                    env,
                    extra,
                    input,
                    timeout,
                } = prepare(&prepare_runtime, request, &root, &data_dir, &workspace).await?;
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
                    let status = wait_status(&mut process, &prepare_runtime).await?;
                    Ok(status)
                };
                let output =
                    async { Ok(to_host(pipes(stdin, stdout, stderr, status, input).await?)) }
                        .fuse();
                let timer = timer_runtime.timer(timeout).fuse();
                let cancelled = killed.recv().fuse();
                futures::pin_mut!(output, timer, cancelled);
                futures::select_biased! {
                    result = output => result,
                    _ = cancelled => Err(HostError::new(UNLOADED)),
                    () = timer => Err(HostError::new("process timed out")),
                }
            }
            .await;
            // The caller may have stopped waiting.
            let _ = done.send(outcome).await;
        });
        Ok(async move { reply.recv().await.map_err(error)? })
    })
}

pub(crate) const DECLARATIONS: &str = "export function run(program: string, args: string[], options?: { cwd?: string; stdin?: string; timeoutMs?: number; env?: Record<string, string> }): Promise<{ exitCode: number | null; stdout: string; stderr: string }>;";

pub(crate) fn module(
    owner: &Arc<Processes>,
    grant: &Grant,
    root: &Path,
    data_dir: &Path,
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
) -> HostModule {
    run(
        HostModule::new("kagan/process").declarations(DECLARATIONS),
        owner,
        grant,
        root,
        data_dir,
        workspace,
        runtime,
    )
}

#[cfg(test)]
#[path = "process_test.rs"]
mod tests;
