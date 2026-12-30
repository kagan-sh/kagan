use crate::git::GIT_HOOK_ENV;
use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
}

fn expand_tilde(raw: &str, home: Option<&OsStr>) -> OsString {
    let rest = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"));
    if let (Some(rest), Some(home)) = (rest, home) {
        let mut expanded = Path::new(home).join(rest).into_os_string();
        if expanded.is_empty() {
            expanded = OsString::from(raw);
        }
        return expanded;
    }
    OsString::from(raw)
}

pub(crate) fn cargo_command(
    wrapper: Option<&OsStr>,
    home: Option<&OsStr>,
    cargo_args: &[&str],
) -> CommandSpec {
    let active = wrapper
        .filter(|value| !value.is_empty() && value.to_str().is_none_or(|s| !s.trim().is_empty()));
    if let Some(wrapper) = active {
        let program = match wrapper.to_str() {
            Some(text) => expand_tilde(text.trim(), home),
            None => wrapper.to_os_string(),
        };
        let mut args = Vec::with_capacity(cargo_args.len() + 1);
        args.push(OsString::from("cargo"));
        args.extend(cargo_args.iter().map(OsString::from));
        CommandSpec { program, args }
    } else {
        CommandSpec {
            program: OsString::from("cargo"),
            args: cargo_args.iter().map(OsString::from).collect(),
        }
    }
}

pub(crate) fn parse_extra_command(
    raw: &str,
    home: Option<&OsStr>,
) -> Result<Option<CommandSpec>, String> {
    let words = split_words(raw)?;
    let Some((first, rest)) = words.split_first() else {
        return Ok(None);
    };
    Ok(Some(CommandSpec {
        program: expand_tilde(first, home),
        args: rest.iter().map(OsString::from).collect(),
    }))
}

fn split_words(raw: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = raw.chars();

    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            if in_word {
                words.push(std::mem::take(&mut current));
                in_word = false;
            }
        } else if ch == '\'' {
            in_word = true;
            read_single_quoted(&mut chars, &mut current)?;
        } else if ch == '"' {
            in_word = true;
            read_double_quoted(&mut chars, &mut current)?;
        } else {
            in_word = true;
            current.push(ch);
        }
    }
    if in_word {
        words.push(current);
    }
    Ok(words)
}

fn read_single_quoted(
    chars: &mut impl Iterator<Item = char>,
    out: &mut String,
) -> Result<(), String> {
    for ch in chars.by_ref() {
        if ch == '\'' {
            return Ok(());
        }
        out.push(ch);
    }
    Err("unterminated single quote in KAGAN_VERIFY_EXTRA".to_string())
}

fn read_double_quoted(
    chars: &mut impl Iterator<Item = char>,
    out: &mut String,
) -> Result<(), String> {
    while let Some(ch) = chars.next() {
        if ch == '"' {
            return Ok(());
        }
        if ch == '\\' {
            let escaped = chars
                .next()
                .ok_or_else(|| "unterminated escape in KAGAN_VERIFY_EXTRA".to_string())?;
            if matches!(escaped, '"' | '\\') {
                out.push(escaped);
            } else {
                out.push('\\');
                out.push(escaped);
            }
        } else {
            out.push(ch);
        }
    }
    Err("unterminated double quote in KAGAN_VERIFY_EXTRA".to_string())
}

pub(crate) fn run_command(
    label: &str,
    spec: &CommandSpec,
    cwd: &Path,
    out: &mut impl Write,
    err: &mut impl Write,
) -> bool {
    let _ = writeln!(out, "==> {label}");
    let _ = out.flush();
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).current_dir(cwd);
    for key in GIT_HOOK_ENV {
        cmd.env_remove(key);
    }
    match cmd.status() {
        Ok(status) => status.success(),
        Err(spawn_err) => {
            let _ = writeln!(err, "verify: failed to run {label}: {spawn_err}");
            false
        }
    }
}

pub(crate) fn run_python(
    label: &str,
    script_args: &[&str],
    cwd: &Path,
    out: &mut impl Write,
    err: &mut impl Write,
) -> bool {
    let _ = writeln!(out, "==> {label}");
    let _ = out.flush();
    let candidates: &[&str] = if cfg!(windows) {
        &["python3", "python"]
    } else {
        &["python3"]
    };
    for interpreter in candidates {
        let mut cmd = Command::new(interpreter);
        cmd.arg("-I").args(script_args).current_dir(cwd);
        for key in GIT_HOOK_ENV {
            cmd.env_remove(key);
        }
        match cmd.status() {
            Ok(status) => return status.success(),
            Err(spawn_err) if spawn_err.kind() == ErrorKind::NotFound => {}
            Err(spawn_err) => {
                let _ = writeln!(err, "verify: failed to run {label}: {spawn_err}");
                return false;
            }
        }
    }
    let _ = writeln!(err, "verify: failed to find python3 for {label}");
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_cargo_argv_with_optional_wrapper() {
        let home = OsStr::new("/home/dev");
        let plain = cargo_command(None, Some(home), &["clippy", "--locked"]);
        assert_eq!(plain.program, OsString::from("cargo"));
        assert_eq!(
            plain.args,
            vec![OsString::from("clippy"), OsString::from("--locked")]
        );

        let blank = cargo_command(Some(OsStr::new("   ")), Some(home), &["t"]);
        assert_eq!(blank.program, OsString::from("cargo"));

        let wrapped = cargo_command(
            Some(OsStr::new("~/.bb/ms-build-slot.sh")),
            Some(home),
            &["t"],
        );
        assert_eq!(
            wrapped.program,
            OsString::from("/home/dev/.bb/ms-build-slot.sh")
        );
        assert_eq!(
            wrapped.args,
            vec![OsString::from("cargo"), OsString::from("t")]
        );

        let spaced = cargo_command(
            Some(OsStr::new("/opt/build tools/slot wrapper")),
            Some(home),
            &["check"],
        );
        assert_eq!(
            spaced.program,
            OsString::from("/opt/build tools/slot wrapper")
        );
        assert_eq!(
            spaced.args,
            vec![OsString::from("cargo"), OsString::from("check")]
        );
    }

    #[test]
    fn parses_extra_command_without_shell_expansion() {
        let home = OsStr::new("/home/dev");
        assert_eq!(parse_extra_command("   ", Some(home)), Ok(None));

        let spec = parse_extra_command(
            r#"~/bin/check --msg "hello \"world\"" '$HOME;id'"#,
            Some(home),
        )
        .unwrap()
        .unwrap();
        assert_eq!(spec.program, OsString::from("/home/dev/bin/check"));
        assert_eq!(
            spec.args,
            vec![
                OsString::from("--msg"),
                OsString::from(r#"hello "world""#),
                OsString::from("$HOME;id"),
            ]
        );
        assert!(parse_extra_command("tool 'unterminated", Some(home)).is_err());
        assert!(parse_extra_command(r#"tool "unterminated"#, Some(home)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn run_command_invokes_wrapper_directly_on_unix() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let wrapper = dir.path().join("wrap.sh");
        fs::write(
            &wrapper,
            "#!/bin/sh\n[ \"$1\" = \"cargo\" ] && [ \"$2\" = \"--version\" ]\n",
        )
        .unwrap();
        let mut perms = fs::metadata(&wrapper).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&wrapper, perms).unwrap();

        let spec = cargo_command(Some(wrapper.as_os_str()), None, &["--version"]);
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert!(run_command(
            "wrapped smoke",
            &spec,
            dir.path(),
            &mut out,
            &mut err
        ));
        assert!(err.is_empty());
    }
}
