use crate::cli::OutputMode;
use crate::git::GIT_HOOK_ENV;
use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunOptions<'a> {
    pub cwd: &'a Path,
    pub output: OutputMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepOutcome {
    pub label: String,
    pub passed: bool,
    pub duration: Duration,
}

fn expand_tilde(raw: &str, home: Option<&OsStr>) -> OsString {
    let rest = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"));
    if let (Some(rest), Some(home)) = (rest, home)
        && !home.is_empty()
    {
        return Path::new(home).join(rest).into_os_string();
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

pub(crate) fn format_command(spec: &CommandSpec) -> String {
    std::iter::once(spec.program.as_os_str())
        .chain(spec.args.iter().map(OsString::as_os_str))
        .map(quote_arg)
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_arg(arg: &OsStr) -> String {
    let text = arg.to_string_lossy();
    let is_safe = !text.is_empty()
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'_' | b'.' | b'/' | b':' | b'=' | b'+' | b'-' | b'@' | b'~'
                )
        });
    if is_safe {
        text.into_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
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

fn write_failure_header(label: &str, spec: &CommandSpec, err: &mut impl Write) {
    let _ = writeln!(err, "FAIL {label}");
    let _ = writeln!(err, "  cmd: {}", format_command(spec));
}

fn write_captured_stream(bytes: &[u8], err: &mut impl Write) {
    if bytes.is_empty() {
        return;
    }
    let _ = err.write_all(bytes);
    if !bytes.ends_with(b"\n") {
        let _ = writeln!(err);
    }
}

fn execute_spec(
    label: &str,
    spec: &CommandSpec,
    opts: &RunOptions<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<StepOutcome, std::io::Error> {
    let started = Instant::now();
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).current_dir(opts.cwd);
    for key in GIT_HOOK_ENV {
        cmd.env_remove(key);
    }

    match opts.output {
        OutputMode::Verbose => {
            let _ = writeln!(out, "==> {label}");
            let _ = out.flush();
            let status = cmd.status()?;
            let passed = status.success();
            if !passed {
                write_failure_header(label, spec, err);
            }
            Ok(StepOutcome {
                label: label.to_string(),
                passed,
                duration: started.elapsed(),
            })
        }
        OutputMode::Quiet => {
            let output = cmd.output()?;
            let passed = output.status.success();
            if passed {
                let _ = writeln!(out, "ok   {label}");
                let _ = out.flush();
            } else {
                write_failure_header(label, spec, err);
                write_captured_stream(&output.stdout, err);
                write_captured_stream(&output.stderr, err);
            }
            Ok(StepOutcome {
                label: label.to_string(),
                passed,
                duration: started.elapsed(),
            })
        }
    }
}

pub(crate) fn run_command(
    label: &str,
    spec: &CommandSpec,
    opts: &RunOptions<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> StepOutcome {
    let started = Instant::now();
    match execute_spec(label, spec, opts, out, err) {
        Ok(outcome) => outcome,
        Err(spawn_err) => {
            write_failure_header(label, spec, err);
            let _ = writeln!(err, "verify: failed to run {label}: {spawn_err}");
            StepOutcome {
                label: label.to_string(),
                passed: false,
                duration: started.elapsed(),
            }
        }
    }
}

fn python_candidates(windows: bool) -> &'static [&'static str] {
    if windows {
        &["python", "python3"]
    } else {
        &["python3"]
    }
}

pub(crate) fn run_python(
    label: &str,
    script_args: &[&str],
    opts: &RunOptions<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> StepOutcome {
    let started = Instant::now();
    let candidates = python_candidates(cfg!(windows));
    for interpreter in candidates {
        let mut args = Vec::with_capacity(script_args.len() + 1);
        args.push(OsString::from("-I"));
        args.extend(script_args.iter().map(OsString::from));
        let spec = CommandSpec {
            program: OsString::from(interpreter),
            args,
        };
        match execute_spec(label, &spec, opts, out, err) {
            Ok(outcome) => return outcome,
            Err(spawn_err) if spawn_err.kind() == ErrorKind::NotFound => {}
            Err(spawn_err) => {
                write_failure_header(label, &spec, err);
                let _ = writeln!(err, "verify: failed to run {label}: {spawn_err}");
                return StepOutcome {
                    label: label.to_string(),
                    passed: false,
                    duration: started.elapsed(),
                };
            }
        }
    }
    let _ = writeln!(err, "FAIL {label}");
    let _ = writeln!(
        err,
        "verify: failed to find {} for {label}",
        candidates.join(" or ")
    );
    StepOutcome {
        label: label.to_string(),
        passed: false,
        duration: started.elapsed(),
    }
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
            Path::new(home)
                .join(".bb/ms-build-slot.sh")
                .into_os_string()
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
    fn formats_command_with_safe_shell_quoting() {
        let spec = CommandSpec {
            program: OsString::from("/opt/my tools/run"),
            args: vec![
                OsString::from("--flag=a+b"),
                OsString::from("it's ok"),
                OsString::from(""),
                OsString::from("$HOME;id"),
            ],
        };
        assert_eq!(
            format_command(&spec),
            "'/opt/my tools/run' --flag=a+b 'it'\\''s ok' '' '$HOME;id'"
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
        assert_eq!(
            spec.program,
            Path::new(home).join("bin/check").into_os_string()
        );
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
    fn buffers_passing_output_and_dumps_header_and_logs_on_failure() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let make_script = |name: &str, body: &str| {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            let mut perms = fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&path, perms).unwrap();
            path
        };

        let ok_script = make_script("ok.sh", "echo noisy-out\necho noisy-err >&2");
        let fail_script = make_script("fail.sh", "printf 'boom-out'\necho boom-err >&2\nexit 7");
        let quiet = RunOptions {
            cwd: dir.path(),
            output: OutputMode::Quiet,
        };
        let verbose = RunOptions {
            cwd: dir.path(),
            output: OutputMode::Verbose,
        };

        let ok_spec = cargo_command(Some(ok_script.as_os_str()), None, &["--version"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = run_command("quiet pass", &ok_spec, &quiet, &mut out, &mut err);
        assert!(outcome.passed);
        assert_eq!(String::from_utf8(out).unwrap(), "ok   quiet pass\n");
        assert!(err.is_empty());

        let fail_spec = CommandSpec {
            program: fail_script.into_os_string(),
            args: vec![OsString::from("arg with space")],
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = run_command("quiet fail", &fail_spec, &quiet, &mut out, &mut err);
        assert!(!outcome.passed);
        assert!(out.is_empty());
        let err_text = String::from_utf8(err).unwrap();
        assert!(err_text.contains("FAIL quiet fail\n"));
        assert!(err_text.contains(&format!("  cmd: {}\n", format_command(&fail_spec))));
        assert!(err_text.contains("boom-out\n"));
        assert!(err_text.contains("boom-err\n"));

        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = run_command("verbose fail", &fail_spec, &verbose, &mut out, &mut err);
        assert!(!outcome.passed);
        assert_eq!(String::from_utf8(out).unwrap(), "==> verbose fail\n");
        let err_text = String::from_utf8(err).unwrap();
        assert!(err_text.contains("FAIL verbose fail\n"));
        assert!(err_text.contains(&format!("  cmd: {}\n", format_command(&fail_spec))));
    }

    #[test]
    fn selects_python_candidates_by_platform() {
        assert_eq!(python_candidates(true), &["python", "python3"]);
        assert_eq!(python_candidates(false), &["python3"]);
    }

    #[test]
    fn leaves_tilde_unexpanded_when_home_is_empty() {
        assert_eq!(
            expand_tilde("~/.bb/x", Some(OsStr::new(""))),
            OsString::from("~/.bb/x")
        );
        assert_eq!(expand_tilde("~/.bb/x", None), OsString::from("~/.bb/x"));
    }
}
