use crate::cli::OutputMode;
use crate::git::GIT_HOOK_ENV;
use std::ffi::{OsStr, OsString};
use std::fmt;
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

fn active_wrapper(wrapper: Option<&OsStr>) -> Option<&OsStr> {
    wrapper.filter(|value| !value.is_empty() && value.to_str().is_none_or(|s| !s.trim().is_empty()))
}

pub(crate) fn wrapper_active(wrapper: Option<&OsStr>) -> bool {
    active_wrapper(wrapper).is_some()
}

pub(crate) fn cargo_command(
    wrapper: Option<&OsStr>,
    home: Option<&OsStr>,
    cargo_args: &[&str],
) -> CommandSpec {
    if let Some(wrapper) = active_wrapper(wrapper) {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TestSummary {
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
}

impl fmt::Display for TestSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} passed, {} failed, {} skipped",
            self.passed, self.failed, self.skipped
        )
    }
}

fn strip_ansi(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            output.push(ch);
        }
    }
    output
}

fn count_phrase(tokens: &[&str], phrase: &[&str]) -> u32 {
    tokens
        .windows(phrase.len() + 1)
        .filter(|window| {
            window[0].parse::<u32>().is_ok()
                && window[1..]
                    .iter()
                    .zip(phrase.iter())
                    .all(|(actual, wanted)| actual == wanted)
        })
        .filter_map(|window| window[0].parse::<u32>().ok())
        .sum()
}

fn has_numbered_phrase(tokens: &[&str], phrase: &[&str]) -> bool {
    tokens.windows(phrase.len() + 1).any(|window| {
        window[0].parse::<u32>().is_ok()
            && window[1..]
                .iter()
                .zip(phrase.iter())
                .all(|(actual, wanted)| actual == wanted)
    })
}

fn parse_summary_line(line: &str) -> Option<TestSummary> {
    let line = line.trim();
    if !line.starts_with("Summary [") || !line.contains(':') {
        return None;
    }
    let tokens: Vec<&str> = line
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    let run_phrase = tokens
        .windows(2)
        .any(|window| matches!(window, ["tests" | "test", "run"]));
    if !run_phrase || !has_numbered_phrase(&tokens, &["passed"]) {
        return None;
    }
    let passed = count_phrase(&tokens, &["passed"]);
    let failed = count_phrase(&tokens, &["failed"])
        + count_phrase(&tokens, &["exec", "failed"])
        + count_phrase(&tokens, &["timed", "out"]);
    let skipped = count_phrase(&tokens, &["skipped"]);
    Some(TestSummary {
        passed,
        failed,
        skipped,
    })
}

pub(crate) fn parse_nextest_summary(output: &str) -> Option<TestSummary> {
    let clean = strip_ansi(output);
    clean.lines().rev().find_map(parse_summary_line)
}

fn captured_summary(stdout: &[u8], stderr: &[u8]) -> Option<TestSummary> {
    parse_nextest_summary(&String::from_utf8_lossy(stderr))
        .or_else(|| parse_nextest_summary(&String::from_utf8_lossy(stdout)))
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
            let summary = captured_summary(&output.stdout, &output.stderr);
            if passed {
                match summary {
                    Some(summary) => {
                        let _ = writeln!(out, "ok   {label} ({summary})");
                    }
                    None => {
                        let _ = writeln!(out, "ok   {label}");
                    }
                }
                let _ = out.flush();
            } else {
                write_failure_header(label, spec, err);
                if let Some(summary) = summary {
                    let _ = writeln!(err, "  tests: {summary}");
                }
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

        let wrapped = cargo_command(Some(OsStr::new("~/bin/cargo-wrapper")), Some(home), &["t"]);
        assert_eq!(
            wrapped.program,
            Path::new(home).join("bin/cargo-wrapper").into_os_string()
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
    fn make_script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn buffers_passing_output_and_dumps_header_and_logs_on_failure() {
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let ok_script = make_script(dir.path(), "ok.sh", "echo noisy-out\necho noisy-err >&2");
        let fail_script = make_script(
            dir.path(),
            "fail.sh",
            "printf 'boom-out'\necho boom-err >&2\nexit 7",
        );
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
    fn parses_nextest_summary_counts_with_explicit_zeros() {
        let passed = parse_nextest_summary(
            "    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.11s\n\
             \x1b[1m────────────\x1b[0m\n\
             \x1b[1m     Summary\x1b[0m [   0.382s] 95 tests run: 95 passed, 0 skipped\n",
        )
        .unwrap();
        assert_eq!(
            passed,
            TestSummary {
                passed: 95,
                failed: 0,
                skipped: 0,
            }
        );
        assert_eq!(passed.to_string(), "95 passed, 0 failed, 0 skipped");

        let failed = parse_nextest_summary(
            "     Summary [  15.750s] 8/10 tests run: 5 passed (1 slow, 1 flaky, 1 leaky), 2 failed, 1 exec failed, 1 timed out, 2 skipped\n",
        )
        .unwrap();
        assert_eq!(
            failed,
            TestSummary {
                passed: 5,
                failed: 4,
                skipped: 2,
            }
        );

        let empty =
            parse_nextest_summary("     Summary [   0.100s] 0 tests run: 0 passed, 0 skipped\n")
                .unwrap();
        assert_eq!(
            empty,
            TestSummary {
                passed: 0,
                failed: 0,
                skipped: 0,
            }
        );
        assert_eq!(parse_nextest_summary("check.py: ok\n"), None);
    }

    #[test]
    fn nextest_config_prints_summary_without_pass_flood_in_non_tty() {
        let config = include_str!("../../.config/nextest.toml");
        assert!(
            config
                .lines()
                .any(|line| line.trim() == r#"status-level = "none""#),
            "nextest config must keep non-TTY runs to the summary line"
        );
        assert!(
            config
                .lines()
                .any(|line| line.trim() == r#"final-status-level = "slow""#),
            "nextest config must keep slow and failing test details in the final summary"
        );
    }

    #[test]
    fn cargo_t_alias_disables_nextest_progress_bar() {
        let config = include_str!("../../.cargo/config.toml");
        let alias = config
            .lines()
            .find_map(|line| line.trim().strip_prefix("t = "))
            .expect("cargo config must define the t alias");
        assert!(
            alias.contains("--hide-progress-bar") || alias.contains("--show-progress=none"),
            "cargo t must disable the nextest progress bar so PTY stdout pipes keep the summary line: {alias}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn quiet_mode_surfaces_nextest_summary_counts_on_pass_and_fail() {
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let ok_script = make_script(
            dir.path(),
            "nextest-ok.sh",
            "echo '    Summary [   0.382s] 95 tests run: 95 passed, 0 skipped' >&2",
        );
        let fail_script = make_script(
            dir.path(),
            "nextest-fail.sh",
            "echo '     Summary [   1.200s] 10 tests run: 9 passed, 1 failed, 0 skipped' >&2\nexit 1",
        );
        let quiet = RunOptions {
            cwd: dir.path(),
            output: OutputMode::Quiet,
        };

        let ok_spec = cargo_command(Some(ok_script.as_os_str()), None, &["t"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = run_command("cargo t", &ok_spec, &quiet, &mut out, &mut err);
        assert!(outcome.passed);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "ok   cargo t (95 passed, 0 failed, 0 skipped)\n"
        );
        assert!(err.is_empty());

        let fail_spec = cargo_command(Some(fail_script.as_os_str()), None, &["t"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = run_command("cargo t", &fail_spec, &quiet, &mut out, &mut err);
        assert!(!outcome.passed);
        assert!(out.is_empty());
        let err_text = String::from_utf8(err).unwrap();
        assert!(err_text.contains("FAIL cargo t\n"));
        assert!(err_text.contains("  tests: 9 passed, 1 failed, 0 skipped\n"));
        assert!(
            err_text.contains("Summary [   1.200s] 10 tests run: 9 passed, 1 failed, 0 skipped")
        );
    }

    #[test]
    fn selects_python_candidates_by_platform() {
        assert_eq!(python_candidates(true), &["python", "python3"]);
        assert_eq!(python_candidates(false), &["python3"]);
    }

    #[test]
    fn leaves_tilde_unexpanded_when_home_is_empty() {
        assert_eq!(
            expand_tilde("~/bin/tool", Some(OsStr::new(""))),
            OsString::from("~/bin/tool")
        );
        assert_eq!(
            expand_tilde("~/bin/tool", None),
            OsString::from("~/bin/tool")
        );
    }

    #[test]
    fn detects_active_wrapper_values() {
        assert!(!wrapper_active(None));
        assert!(!wrapper_active(Some(OsStr::new(""))));
        assert!(!wrapper_active(Some(OsStr::new("   "))));
        assert!(wrapper_active(Some(OsStr::new("~/bin/cargo-wrapper"))));
    }

    #[test]
    fn cargo_slot_alias_runs_xtask_slot() {
        let config = include_str!("../../.cargo/config.toml");
        let alias = config
            .lines()
            .find_map(|line| line.trim().strip_prefix("slot = "))
            .expect("cargo config must define the slot alias");
        assert_eq!(alias, "\"run --package xtask --locked -- slot\"");
    }

    #[test]
    fn nextest_config_caps_local_threads_and_uses_all_cores_in_ci() {
        let config = include_str!("../../.config/nextest.toml");
        assert!(section_contains(
            config,
            "[profile.default]",
            "test-threads = 8"
        ));
        assert!(section_contains(
            config,
            "[profile.ci]",
            r#"test-threads = "num-cpus""#
        ));
    }

    fn section_contains(config: &str, header: &str, wanted: &str) -> bool {
        let mut inside = false;
        for raw in config.lines() {
            let line = raw.trim();
            if line.starts_with('[') {
                inside = line == header;
            } else if inside && line == wanted {
                return true;
            }
        }
        false
    }
}
