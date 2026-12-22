use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use kg_domain::{Environment, EnvironmentStatus, OpError, PinnedSetup, SetupFile};

use super::Provisioned;
use crate::host::database::Result;

pub(crate) const SCRIPT_LIMIT: Duration = Duration::from_mins(10);

const SETUP: &str = ".kagan/setup";

const SHOWN_LINES: usize = 40;
const SHOWN_CHARS: usize = 2_000;
const SHOWN_LINE: usize = 200;
// The whole script is shown to the person who approves it; a file past this is cut on screen
// only, and the one that runs is the file itself.
const BODY_CHARS: usize = 256 * 1024;

pub(crate) fn pinned_setup(root: &Path, rev: &str) -> Option<PinnedSetup> {
    if rev.starts_with('-') {
        return None;
    }
    let object = format!("{rev}^{{commit}}");
    let commit = crate::host::git::git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &object,
        ],
    )
    .ok()?
    .trim()
    .to_owned();
    if commit.is_empty() {
        return None;
    }
    let file = listed(root, &commit, SETUP).ok().flatten();
    let mode = file.as_ref().and_then(|file| setup_file(&file.mode));
    let (text, truncated, body, body_truncated, hash) = match (mode, file) {
        (Some(SetupFile::Script), Some(file)) => {
            let raw =
                crate::host::git::git(root, &["cat-file", "blob", &file.blob]).unwrap_or_default();
            let (text, truncated) = shown_text(&raw);
            let (body, body_truncated) = whole_text(&raw);
            (text, truncated, body, body_truncated, Some(file.blob))
        }
        _ => (String::new(), false, String::new(), false, None),
    };
    Some(PinnedSetup {
        commit,
        mode,
        text,
        truncated,
        body,
        body_truncated,
        hash,
        consent: None,
    })
}

fn setup_file(mode: &str) -> Option<SetupFile> {
    match mode {
        "120000" => Some(SetupFile::Link),
        "100644" | "100755" => Some(SetupFile::Script),
        _ => None,
    }
}

fn whole_text(raw: &str) -> (String, bool) {
    let cut = raw.chars().count() > BODY_CHARS;
    (raw.chars().take(BODY_CHARS).collect(), cut)
}

pub(crate) fn consent_key(project: &kg_domain::ProjectId) -> String {
    format!("setup-consent:{}", project.0)
}

fn shown_text(raw: &str) -> (String, bool) {
    let mut out = String::new();
    let mut truncated = false;
    for (index, line) in raw.lines().enumerate() {
        if index == SHOWN_LINES {
            truncated = true;
            break;
        }
        let short: String = line.chars().take(SHOWN_LINE).collect();
        if short.chars().count() < line.chars().count() {
            truncated = true;
        }
        let gap = usize::from(index > 0);
        if out.len() + gap + short.len() > SHOWN_CHARS {
            truncated = true;
            break;
        }
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&short);
    }
    (out, truncated)
}
const TEARDOWN: &str = ".kagan/teardown";

pub(crate) enum SetupEnd {
    Ready(Provisioned),
    Failed(Box<(Environment, OpError)>),
    Mismatch(OpError),
}

pub(crate) fn become_ready(
    mut environment: Environment,
    variables: &[(OsString, OsString)],
    consent: Option<&kg_domain::SetupConsent>,
) -> SetupEnd {
    let notices = match confirmed(&environment, variables, consent) {
        Ok(notices) => notices,
        Err(Check::Mismatch) => return SetupEnd::Mismatch(mismatch_message()),
        Err(Check::Unapproved) => {
            environment.status = EnvironmentStatus::Error;
            return SetupEnd::Failed(Box::new((environment, unapproved_message())));
        }
        Err(Check::Failed(error)) => {
            environment.status = EnvironmentStatus::Error;
            return SetupEnd::Failed(Box::new((environment, error)));
        }
    };
    if let Err(error) = make_ready(&mut environment) {
        environment.status = EnvironmentStatus::Error;
        return SetupEnd::Failed(Box::new((
            environment,
            OpError::Failed(format!("{SETUP} could not finish: {error}")),
        )));
    }
    SetupEnd::Ready(Provisioned {
        environment,
        notices,
    })
}

pub(super) fn teardown(
    root: &Path,
    base: Option<&str>,
    consent: Option<&kg_domain::SetupConsent>,
    variables: &[(OsString, OsString)],
) -> Result<Vec<String>> {
    let Ok(expected) = pinned_teardown(root, base) else {
        return Ok(vec![teardown_skip_notice()]);
    };
    let actual = working_object(root, TEARDOWN)?;
    if !match (&expected, &actual) {
        (Some(expected), Some(actual)) => same(expected, actual),
        (None, None) => true,
        _ => false,
    } {
        return Ok(vec![teardown_skip_notice()]);
    }
    match expected {
        None => Ok(Vec::new()),
        Some(object) if object.mode == "120000" => Ok(link_notice(TEARDOWN)),
        Some(_) => match consent {
            Some(consent) if consent.run => {
                run_script(
                    root,
                    &root.join(TEARDOWN),
                    TEARDOWN,
                    SCRIPT_LIMIT,
                    variables,
                )?;
                Ok(Vec::new())
            }
            _ => Ok(vec![teardown_skip_notice()]),
        },
    }
}

fn teardown_skip_notice() -> String {
    format!(
        "{TEARDOWN} was skipped: it is new, changed, or not approved. Run it in the worktree when you want it."
    )
}

struct Object {
    mode: String,
    blob: String,
}

fn same(expected: &Object, actual: &Object) -> bool {
    if expected.blob != actual.blob {
        return false;
    }
    #[cfg(unix)]
    {
        expected.mode == actual.mode
    }
    #[cfg(not(unix))]
    {
        (expected.mode == "120000") == (actual.mode == "120000")
    }
}

enum Check {
    Mismatch,
    Unapproved,
    Failed(OpError),
}

impl From<OpError> for Check {
    fn from(error: OpError) -> Self {
        Self::Failed(error)
    }
}

fn confirmed(
    environment: &Environment,
    variables: &[(OsString, OsString)],
    consent: Option<&kg_domain::SetupConsent>,
) -> std::result::Result<Vec<String>, Check> {
    let root = &environment.path;
    let expected = expected_setup(root, environment.base_branch.as_deref())?;
    let actual = working_object(root, SETUP)?;
    if !match (&expected, &actual) {
        (Some(expected), Some(actual)) => same(expected, actual),
        (None, None) => true,
        _ => false,
    } {
        return Err(Check::Mismatch);
    }
    match expected {
        None => Ok(Vec::new()),
        Some(object) if object.mode == "120000" => Ok(link_notice(SETUP)),
        Some(object) => match consent.filter(|consent| consent.hash == object.blob) {
            Some(consent) if consent.run => {
                run_script(root, &root.join(SETUP), SETUP, SCRIPT_LIMIT, variables)?;
                Ok(Vec::new())
            }
            Some(_) => Ok(vec![skip_notice()]),
            None => Err(Check::Unapproved),
        },
    }
}

fn skip_notice() -> String {
    format!("{SETUP} was skipped for this version. Run it in the worktree when you want it.")
}

fn unapproved_message() -> OpError {
    OpError::Failed(format!(
        "{SETUP} has not been approved in kagan. Open the project in the window, start a thread, and choose Run for the script; then retry the setup."
    ))
}

fn expected_setup(root: &Path, base: Option<&str>) -> std::result::Result<Option<Object>, Check> {
    if let Some(base) = base.filter(|base| commit_id(base)) {
        if worktree_head(root)? != base {
            return Err(Check::Mismatch);
        }
        return listed(root, base, SETUP);
    }
    listed(root, "HEAD", SETUP)
}

fn pinned_teardown(root: &Path, base: Option<&str>) -> std::result::Result<Option<Object>, Check> {
    let base = match base {
        Some(base) if kg_domain::valid_branch(base) => base,
        _ => return Err(Check::Mismatch),
    };
    if std::fs::symlink_metadata(root.join(".kagan"))
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Err(Check::Mismatch);
    }
    let commit = if commit_id(base) {
        base.to_owned()
    } else {
        let object = format!("{base}^{{commit}}");
        match crate::host::git::git(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &object,
            ],
        ) {
            Ok(commit) if !commit.trim().is_empty() => commit.trim().to_owned(),
            _ => return Err(Check::Mismatch),
        }
    };
    listed(root, &commit, TEARDOWN).map_err(|_| Check::Mismatch)
}

fn mismatch_message() -> OpError {
    OpError::SetupChanged(format!(
        "{SETUP} changed. Start will use the version shown on screen now."
    ))
}

fn commit_id(base: &str) -> bool {
    let bytes = base.as_bytes();
    matches!(bytes.len(), 40 | 64) && bytes.iter().all(u8::is_ascii_hexdigit)
}

fn worktree_head(root: &Path) -> Result<String> {
    Ok(crate::host::git::git(root, &["rev-parse", "HEAD"])?
        .trim()
        .to_owned())
}

fn listed(root: &Path, rev: &str, name: &str) -> std::result::Result<Option<Object>, Check> {
    let text = crate::host::git::git(root, &["ls-tree", rev, "--", name])?;
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let mode = parts.next().unwrap_or("");
    let kind = parts.next().unwrap_or("");
    let blob = parts.next().unwrap_or("");
    if kind != "blob" || mode.is_empty() || blob.is_empty() {
        return Err(Check::Mismatch);
    }
    Ok(Some(Object {
        mode: mode.to_owned(),
        blob: blob.to_owned(),
    }))
}

fn working_object(root: &Path, name: &str) -> Result<Option<Object>> {
    let path = root.join(name);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(OpError::Failed(format!(
            "{name} could not be read: {error}"
        ))),
        Ok(meta) if meta.file_type().is_symlink() => Ok(Some(Object {
            mode: "120000".to_owned(),
            blob: hash_bytes(&link_bytes(&path, name)?)?,
        })),
        Ok(meta) if meta.is_file() => Ok(Some(Object {
            mode: file_mode(&meta).to_owned(),
            blob: hash_file(&path)?,
        })),
        Ok(_) => Ok(None),
    }
}

fn hash_file(path: &Path) -> Result<String> {
    let dir = if path.is_absolute() {
        std::env::temp_dir()
    } else {
        path.parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    };
    let text = crate::host::git::git(&dir, &["hash-object", "--", &path.display().to_string()])?;
    Ok(text.trim().to_owned())
}

fn hash_bytes(bytes: &[u8]) -> Result<String> {
    use std::io::Write as _;
    let mut file = tempfile::NamedTempFile::new()
        .map_err(|error| OpError::Failed(format!("a script hash could not be made: {error}")))?;
    file.write_all(bytes)
        .map_err(|error| OpError::Failed(format!("a script hash could not be made: {error}")))?;
    let path = file.path().display().to_string();
    let dir = std::env::temp_dir();
    Ok(crate::host::git::git(&dir, &["hash-object", "--", &path])?
        .trim()
        .to_owned())
}

fn link_bytes(path: &Path, name: &str) -> Result<Vec<u8>> {
    let target = std::fs::read_link(path)
        .map_err(|error| OpError::Failed(format!("{name} could not be read: {error}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Ok(target.as_os_str().as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        Ok(target.to_string_lossy().into_owned().into_bytes())
    }
}

fn file_mode(meta: &std::fs::Metadata) -> &'static str {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o111 != 0 {
            "100755"
        } else {
            "100644"
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        "100644"
    }
}

fn link_notice(name: &str) -> Vec<String> {
    vec![format!("{name} is a link, so kagan did not run it.")]
}

pub(crate) fn shell_from(path: Option<&std::ffi::OsStr>, name: &str) -> Result<PathBuf> {
    kg_process::find_program(Path::new("sh"), path, kg_process::pathext().as_deref())
        .ok_or_else(|| OpError::Failed(format!("sh is not on PATH, so {name} did not run.")))
}

pub(crate) fn run_script(
    root: &Path,
    script: &Path,
    name: &str,
    limit: Duration,
    variables: &[(OsString, OsString)],
) -> Result<()> {
    let shell = shell_from(kg_process::user_path().as_deref(), name)?;
    let mut log = StderrFile::create()
        .map_err(|error| OpError::Failed(format!("{name} could not start: {error}")))?;
    let stderr = log
        .stdio()
        .map_err(|error| OpError::Failed(format!("{name} could not start: {error}")))?;
    let mut command = std::process::Command::new(shell);
    command
        .current_dir(root)
        .envs(variables.iter().map(|(name, value)| (name, value)))
        .arg(script);
    let mut process = kg_process::Process::spawn(command, Stdio::null(), Stdio::null(), stderr)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                OpError::Failed(format!("sh is not on PATH, so {name} did not run."))
            } else {
                OpError::Failed(format!("{name} could not start: {error}"))
            }
        })?;
    match wait_child(&mut process, limit) {
        Wait::TimedOut => Err(OpError::Failed(timeout_message(name, limit))),
        Wait::Failed(error) => Err(OpError::Failed(format!("{name} could not finish: {error}"))),
        Wait::Exited(status) if status.success() => Ok(()),
        Wait::Exited(status) => Err(script_error(name, status, &log.text())),
    }
}

enum Wait {
    Exited(std::process::ExitStatus),
    TimedOut,
    Failed(String),
}

fn wait_child(process: &mut kg_process::Process, limit: Duration) -> Wait {
    match process.wait_within(limit, || false) {
        Ok(Some(status)) => Wait::Exited(status),
        Ok(None) => {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if process
                    .child()
                    .try_status()
                    .is_ok_and(|status| status.is_some())
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Wait::TimedOut
        }
        Err(error) => Wait::Failed(error.to_string()),
    }
}

fn timeout_message(name: &str, limit: Duration) -> String {
    if limit.as_secs() == SCRIPT_LIMIT.as_secs() {
        format!("{name} ran longer than 10 minutes.")
    } else {
        format!("{name} timed out.")
    }
}

fn script_error(name: &str, status: std::process::ExitStatus, stderr: &str) -> OpError {
    let why = match status.code() {
        Some(code) => format!("{name} failed (exit {code})."),
        None => format!("{name} was stopped by a signal."),
    };
    let message = if stderr.is_empty() {
        why
    } else {
        format!("{why} {stderr}")
    };
    OpError::Failed(message)
}

struct StderrFile {
    file: std::fs::File,
}

impl StderrFile {
    fn create() -> std::io::Result<Self> {
        Ok(Self {
            file: tempfile::tempfile()?,
        })
    }

    fn stdio(&self) -> std::io::Result<Stdio> {
        Ok(Stdio::from(self.file.try_clone()?))
    }

    fn text(&mut self) -> String {
        use std::io::{Read as _, Seek as _};
        if self.file.rewind().is_err() {
            return String::new();
        }
        let mut bytes = [0_u8; 512];
        let read = self.file.read(&mut bytes).unwrap_or(0);
        let text = String::from_utf8_lossy(&bytes[..read]);
        let trimmed = text.trim();
        let mut out: String = trimmed.chars().take(200).collect();
        if trimmed.chars().nth(200).is_some() || read == bytes.len() {
            out.push('…');
        }
        out
    }
}

#[cfg(test)]
#[path = "script_test.rs"]
mod tests;

pub(super) fn make_ready(environment: &mut Environment) -> std::io::Result<()> {
    environment.path = dunce::canonicalize(&environment.path)?;
    environment.status = EnvironmentStatus::Ready;
    environment.retire_at = None;
    environment.error = None;
    Ok(())
}
