use std::collections::BTreeSet;
use std::path::{Component, Path};

use super::{Error, KG_REFUSAL, Program, ProgramSource, Sidecar, is_forbidden_child_env, is_kg};

pub(super) const MAX_ALLOW_ENV: usize = 16;

const EXEC_PROGRAMS: &[&str] = &[
    "7z",
    "7za",
    "Rscript",
    "ash",
    "awk",
    "bash",
    "bundle",
    "bun",
    "bunx",
    "busybox",
    "cargo",
    "chroot",
    "cmake",
    "cmd",
    "command.com",
    "cpio",
    "csh",
    "dash",
    "deno",
    "docker",
    "dotnet",
    "ed",
    "emacs",
    "env",
    "ex",
    "expect",
    "find",
    "fish",
    "flock",
    "gawk",
    "git",
    "gmake",
    "go",
    "gradle",
    "hg",
    "ionice",
    "java",
    "kubectl",
    "ksh",
    "less",
    "lua",
    "luajit",
    "make",
    "man",
    "mawk",
    "mksh",
    "more",
    "mvn",
    "nawk",
    "ninja",
    "nohup",
    "node",
    "nodejs",
    "npm",
    "npx",
    "nsenter",
    "nvim",
    "osascript",
    "parallel",
    "perl",
    "php",
    "pip",
    "pip3",
    "pipx",
    "pnpm",
    "podman",
    "poetry",
    "powershell",
    "pwsh",
    "py",
    "pypy",
    "pypy3",
    "python",
    "python2",
    "python3",
    "pythonw",
    "pyw",
    "rake",
    "rar",
    "rsync",
    "ruby",
    "rustc",
    "scp",
    "sed",
    "setsid",
    "sftp",
    "sh",
    "socat",
    "ssh",
    "stdbuf",
    "svn",
    "swift",
    "tar",
    "tcsh",
    "tclsh",
    "timeout",
    "unrar",
    "unshare",
    "unzip",
    "uv",
    "uvx",
    "vi",
    "vim",
    "watch",
    "wish",
    "xargs",
    "yarn",
    "zip",
    "zsh",
];

impl Program {
    pub(crate) fn runs_any_command(&self) -> bool {
        is_exec_program(&self.name)
    }
}

fn is_exec_program(name: &str) -> bool {
    let base = Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(name);
    let lower = base.to_ascii_lowercase();
    let lower = lower.strip_suffix(".exe").unwrap_or(&lower);
    EXEC_PROGRAMS
        .iter()
        .any(|program| program.eq_ignore_ascii_case(lower))
        || lower.strip_prefix("python").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.')
        })
}

fn env_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    if !chars.next().is_some_and(|first| first.is_ascii_uppercase()) {
        return false;
    }
    name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

fn check_allow_env(kind: &str, program: &str, allow_env: &BTreeSet<String>) -> Result<(), Error> {
    if allow_env.len() > MAX_ALLOW_ENV {
        return Err(Error::Invalid(format!(
            "{kind} {program} allows at most {MAX_ALLOW_ENV} environment variables"
        )));
    }
    for name in allow_env {
        if !env_name_ok(name) || is_forbidden_child_env(name) {
            return Err(Error::Invalid(format!(
                "{kind} {program} cannot set environment variable {name:?}"
            )));
        }
    }
    Ok(())
}

fn check_not_kg(path: &Path) -> Result<(), Error> {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_kg)
    {
        return Err(Error::Invalid(KG_REFUSAL.into()));
    }
    Ok(())
}

fn check_data_path(name: &str, label: &str) -> Result<(), Error> {
    if Path::new(name)
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(Error::Invalid(format!(
            "{label} must be a relative path inside the plugin's data folder"
        )));
    }
    Ok(())
}

fn check_inside_data(data_dir: &Path, name: &str, kind: &str) -> Result<(), Error> {
    let Ok(data_canon) = dunce::canonicalize(data_dir) else {
        return Ok(());
    };
    let refused = |why: String| Error::Invalid(format!("{kind} {name}: {why}"));
    let mut prefix = data_dir.join(name);
    while !prefix.exists() && !prefix.is_symlink() {
        if !prefix.pop() {
            return Err(refused("cannot read the plugin's data folder".into()));
        }
    }
    let target = dunce::canonicalize(&prefix)
        .map_err(|error| refused(format!("cannot read it: {error}")))?;
    if !target.starts_with(&data_canon) {
        return Err(refused("must stay inside the plugin's data folder".into()));
    }
    #[cfg(unix)]
    if data_dir.join(name).is_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let executable = target
            .metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0);
        if !executable {
            return Err(refused("is not executable".into()));
        }
    }
    Ok(())
}

fn valid_program_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('\0') && !name.contains('\\')
}

pub(crate) fn check_program(program: &Program, data_dir: &Path) -> Result<(), Error> {
    check_allow_env("run", &program.name, &program.allow_env)?;
    if !valid_program_name(&program.name) {
        return Err(Error::Invalid(
            "run program must be a name on PATH, or with from data a relative path in the plugin's data folder".into(),
        ));
    }
    let path = Path::new(&program.name);
    match program.from {
        ProgramSource::Path => {
            if path.components().count() != 1 {
                return Err(Error::Invalid("run program must be a name on PATH".into()));
            }
        }
        ProgramSource::Data => {
            check_data_path(&program.name, "run program with from data")?;
        }
    }
    check_not_kg(path)?;
    if matches!(program.from, ProgramSource::Data) {
        check_inside_data(data_dir, &program.name, "run")?;
    }
    Ok(())
}

pub(crate) fn check_sidecar_program(sidecar: &Sidecar, data_dir: &Path) -> Result<(), Error> {
    check_allow_env("sidecar", &sidecar.program, &sidecar.allow_env)?;
    if !valid_program_name(&sidecar.program) {
        return Err(Error::Invalid(
            "sidecar program must be a relative path inside the plugin's data folder".into(),
        ));
    }
    check_data_path(&sidecar.program, "sidecar program")?;
    check_not_kg(Path::new(&sidecar.program))?;
    check_inside_data(data_dir, &sidecar.program, "sidecar")
}
