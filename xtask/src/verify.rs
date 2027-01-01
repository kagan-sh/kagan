use crate::cli::{FixMode, Mode, ReceiptCheckConfig, RunConfig};
use crate::git;
use crate::receipt::{self, Receipt, Status, WorktreeState};
use crate::runner::{self, RunOptions, StepOutcome};
use crate::scope::{self, HookPlatform, Scope, ScriptTest, WorkspaceGraph};
use crate::slot;
use std::collections::BTreeSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    pub mode: Mode,
    pub status: Status,
    pub not_run: Vec<String>,
}

pub(crate) fn validate_fix_mode(
    mode: Mode,
    fix: FixMode,
    ci_env: Option<&OsStr>,
) -> Result<(), String> {
    if fix == FixMode::CheckOnly {
        return Ok(());
    }
    if mode != Mode::Fast {
        return Err(format!("--fix is only allowed in fast mode, not {mode}"));
    }
    if ci_env.is_some_and(|value| !value.is_empty()) {
        return Err("--fix is refused when CI is set".to_string());
    }
    Ok(())
}

pub(crate) fn format_measure_table(steps: &[StepOutcome]) -> String {
    if steps.is_empty() {
        return String::new();
    }
    let width = steps
        .iter()
        .map(|step| step.label.len())
        .max()
        .unwrap_or(0)
        .clamp(16, 48);
    let mut out = String::new();
    let _ = writeln!(out, "{:<width$}  {:6}  {:>8}", "Step", "Status", "Duration");
    let mut total = Duration::ZERO;
    for step in steps {
        total += step.duration;
        let status = if step.passed { "ok" } else { "FAIL" };
        let _ = writeln!(
            out,
            "{:<width$}  {status:6}  {:>7.2}s",
            step.label,
            step.duration.as_secs_f64()
        );
    }
    let _ = writeln!(
        out,
        "{:<width$}  {:6}  {:>7.2}s",
        "total",
        "",
        total.as_secs_f64()
    );
    out
}

pub(crate) fn compute_status(any_failed: bool, has_uncovered_non_doc: bool) -> Status {
    if any_failed {
        Status::Failed
    } else if has_uncovered_non_doc {
        Status::Incomplete
    } else {
        Status::Passed
    }
}

pub(crate) fn build_not_run(
    mode: Mode,
    scope: Option<&Scope>,
    worktree: WorktreeState,
    host_os: &str,
    skipped_after_failure: bool,
) -> Vec<String> {
    let mut items = Vec::new();
    match host_os {
        "macos" => items.push("windows and linux builds/tests (running on macos)".to_string()),
        "linux" => items.push("macos and windows builds/tests (running on linux)".to_string()),
        "windows" => items.push("macos and linux builds/tests (running on windows)".to_string()),
        other => items.push(format!("cross-platform builds/tests (running on {other})")),
    }
    items.push("mutants (CI only)".to_string());
    if mode == Mode::Hook {
        items.push("jscpd (--no-jscpd)".to_string());
        items.push("clippy and tests (hook mode skips compiling)".to_string());
    }
    if let Some(scope) = scope {
        if mode == Mode::Fast && !scope.dependents.is_empty() {
            items.push(format!(
                "dependents' clippy ({})",
                join_set(&scope.dependents)
            ));
            items.push(format!(
                "dependents' tests ({})",
                join_set(&scope.dependents)
            ));
        } else if mode == Mode::Review && !scope.dependents.is_empty() {
            items.push(format!(
                "dependents' tests ({})",
                join_set(&scope.dependents)
            ));
        }
        if mode.writes_receipt() && worktree == WorktreeState::Dirty {
            items.push("verify-receipt.json (working tree is dirty)".to_string());
        }
        if !scope.uncovered_non_doc.is_empty() {
            items.push(format!(
                "uncovered non-doc files ({})",
                join_set(&scope.uncovered_non_doc)
            ));
        }
    }
    if skipped_after_failure {
        items.push("remaining steps after earlier failure (rerun with --keep-going)".to_string());
    }
    items
}

pub(crate) fn format_summary(summary: &Summary) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "verify {}: {}", summary.mode, summary.status.as_str());
    for line in &summary.not_run {
        let _ = writeln!(out, "NOT RUN: {line}");
    }
    out
}

fn join_set(values: &BTreeSet<String>) -> String {
    values
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn check_receipt(
    config: &ReceiptCheckConfig,
    out: &mut impl Write,
) -> Result<(), String> {
    let cwd = env::current_dir().map_err(|err| format!("cannot determine cwd: {err}"))?;
    let root = git::repo_root(&cwd)?;
    let git_dir = git::git_dir(&root)?;
    let base_sha = git::resolve_merge_base(&root, &config.base)?;
    let head_sha = git::resolve_head(&root)?;
    let worktree = git::worktree_state(&root)?;
    let receipt = receipt::verify_receipt(
        &git_dir,
        worktree,
        &base_sha,
        &head_sha,
        config.expected_mode,
    )?;
    let _ = writeln!(
        out,
        "verify receipt ok: mode={} status={} head={} base={}",
        receipt.mode, receipt.status, receipt.head_sha, receipt.base_sha
    );
    Ok(())
}

fn pick_home(home: Option<OsString>, userprofile: Option<OsString>) -> Option<OsString> {
    home.filter(|value| !value.is_empty())
        .or_else(|| userprofile.filter(|value| !value.is_empty()))
}

fn home_dir() -> Option<OsString> {
    pick_home(env::var_os("HOME"), env::var_os("USERPROFILE"))
}

fn receipt_worktree_state(
    mode: Mode,
    initial: WorktreeState,
    recheck: impl FnOnce() -> Result<WorktreeState, String>,
) -> Result<WorktreeState, String> {
    if mode.writes_receipt() && initial == WorktreeState::Clean {
        recheck()
    } else {
        Ok(initial)
    }
}

fn run_hook_mode(
    opts: &RunOptions<'_>,
    merge_base: &str,
    worktree: WorktreeState,
    measure: bool,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Status {
    let outcome = runner::run_python(
        "check.py all --no-jscpd",
        &[
            "scripts/check.py",
            "all",
            "--no-jscpd",
            "--base",
            merge_base,
        ],
        opts,
        out,
        err,
    );
    let status = compute_status(!outcome.passed, false);
    if measure {
        let _ = write!(out, "{}", format_measure_table(&[outcome]));
    }
    let summary = Summary {
        mode: Mode::Hook,
        status,
        not_run: build_not_run(Mode::Hook, None, worktree, env::consts::OS, false),
    };
    let _ = write!(out, "{}", format_summary(&summary));
    status
}

pub(crate) fn execute(
    config: &RunConfig,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<Status, String> {
    validate_fix_mode(config.mode, config.fix, env::var_os("CI").as_deref())?;
    let cwd = env::current_dir().map_err(|e| format!("cannot determine cwd: {e}"))?;
    let root = git::repo_root(&cwd)?;
    let merge_base = git::resolve_merge_base(&root, &config.base)?;
    let worktree = git::worktree_state(&root)?;
    let opts = RunOptions {
        cwd: &root,
        output: config.output,
    };

    if config.mode == Mode::Hook {
        return Ok(run_hook_mode(
            &opts,
            &merge_base,
            worktree,
            config.measure,
            out,
            err,
        ));
    }

    let head_sha = git::resolve_head(&root)?;
    let changed = git::changed_files(&root, &merge_base)?;
    let graph = scope::load_workspace_graph(&root)?;
    let scope = scope::resolve_scope(&root, &graph, &changed, HookPlatform::current());
    let slots_dir = if slot::should_lock(
        config.no_slot,
        env::var_os("CI").as_deref(),
        env::var_os("KAGAN_CARGO_WRAPPER").as_deref(),
    ) {
        Some(slot::slots_dir(&root)?)
    } else {
        None
    };
    let mut state = RunState::new(config.keep_going);

    if config.fix == FixMode::Format {
        let fmt_spec = runner::CommandSpec {
            program: "cargo".into(),
            args: vec!["fmt".into()],
        };
        state.run(|| runner::run_command("cargo fmt", &fmt_spec, &opts, out, err));
    }
    state.run(|| {
        runner::run_python(
            "check.py all",
            &["scripts/check.py", "all", "--base", &merge_base],
            &opts,
            out,
            err,
        )
    });
    run_script_tests(&scope, &opts, &mut state, out, err);
    let cargo = CargoContext { opts, slots_dir };
    run_cargo_steps(config.mode, &graph, &scope, &cargo, &mut state, out, err);
    if config.mode == Mode::Review {
        run_extra_hook(&opts, &mut state, out, err);
    }

    let status = compute_status(state.any_failed, !scope.uncovered_non_doc.is_empty());
    let receipt_worktree =
        receipt_worktree_state(config.mode, worktree, || git::worktree_state(&root))?;
    if config.mode.writes_receipt() && receipt_worktree == WorktreeState::Clean {
        let git_dir = git::git_dir(&root)?;
        receipt::write_receipt(
            &git_dir,
            &Receipt {
                base_sha: merge_base,
                head_sha,
                mode: config.mode.as_str().to_string(),
                status: status.as_str().to_string(),
            },
        )?;
    }
    if config.measure {
        let _ = write!(out, "{}", format_measure_table(&state.steps));
    }
    let summary = Summary {
        mode: config.mode,
        status,
        not_run: build_not_run(
            config.mode,
            Some(&scope),
            receipt_worktree,
            env::consts::OS,
            state.skipped_after_failure,
        ),
    };
    let _ = write!(out, "{}", format_summary(&summary));
    Ok(status)
}

struct RunState {
    keep_going: bool,
    any_failed: bool,
    skipped_after_failure: bool,
    steps: Vec<StepOutcome>,
}

impl RunState {
    fn new(keep_going: bool) -> Self {
        Self {
            keep_going,
            any_failed: false,
            skipped_after_failure: false,
            steps: Vec::new(),
        }
    }

    fn run(&mut self, step: impl FnOnce() -> StepOutcome) {
        if self.any_failed && !self.keep_going {
            self.skipped_after_failure = true;
            return;
        }
        let outcome = step();
        if !outcome.passed {
            self.any_failed = true;
        }
        self.steps.push(outcome);
    }
}

fn run_script_tests(
    scope: &Scope,
    opts: &RunOptions<'_>,
    state: &mut RunState,
    out: &mut impl Write,
    err: &mut impl Write,
) {
    for test in &scope.script_tests {
        match test {
            ScriptTest::CheckSelftest => state.run(|| {
                runner::run_python(
                    "check.py --selftest",
                    &["scripts/check.py", "--selftest"],
                    opts,
                    out,
                    err,
                )
            }),
            ScriptTest::WincheckSelftest => state.run(|| {
                runner::run_python(
                    "wincheck.py --selftest",
                    &["scripts/wincheck.py", "--selftest"],
                    opts,
                    out,
                    err,
                )
            }),
            ScriptTest::ReleaseNotesTest => state.run(|| {
                runner::run_python(
                    "release-notes.py unittest",
                    &["scripts/release-notes.py", "--selftest"],
                    opts,
                    out,
                    err,
                )
            }),
            ScriptTest::PrePushTest => {
                let spec = runner::CommandSpec {
                    program: "sh".into(),
                    args: vec![".githooks/pre-push-test".into()],
                };
                state.run(|| runner::run_command("pre-push-test", &spec, opts, out, err));
            }
            ScriptTest::CommitMsgTest => {
                let spec = runner::CommandSpec {
                    program: "sh".into(),
                    args: vec![".githooks/commit-msg-test".into()],
                };
                state.run(|| runner::run_command("commit-msg-test", &spec, opts, out, err));
            }
            ScriptTest::SmokeScripts => run_smoke_scripts(opts, state, out, err),
        }
    }
}

fn smoke_scene_files(root: &Path, extension: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root.join("scripts/smoke-scenes")) else {
        return Vec::new();
    };
    let mut files: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .map(|name| format!("scripts/smoke-scenes/{name}"))
        .filter(|path| scope::is_smoke_script(path))
        .collect();
    files.sort();
    files
}

fn run_smoke_scripts(
    opts: &RunOptions<'_>,
    state: &mut RunState,
    out: &mut impl Write,
    err: &mut impl Write,
) {
    let mut shell_files = Vec::new();
    if opts.cwd.join("scripts/smoke.sh").is_file() {
        shell_files.push("scripts/smoke.sh".to_string());
    }
    shell_files.extend(smoke_scene_files(opts.cwd, "sh"));
    for file in shell_files {
        let spec = runner::CommandSpec {
            program: "sh".into(),
            args: vec![OsString::from("-n"), OsString::from(&file)],
        };
        let label = format!("sh -n {file}");
        state.run(|| runner::run_command(&label, &spec, opts, out, err));
    }
    let python_files = smoke_scene_files(opts.cwd, "py");
    if !python_files.is_empty() {
        state.run(|| {
            let mut args: Vec<String> = vec!["-m".to_string(), "py_compile".to_string()];
            args.extend(python_files);
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            runner::run_python("smoke scripts py_compile", &refs, opts, out, err)
        });
    }
}

fn package_args(crates: &BTreeSet<String>) -> Vec<String> {
    let mut args = Vec::with_capacity(crates.len() * 2);
    for name in crates {
        args.push("-p".to_string());
        args.push(name.clone());
    }
    args
}

struct CargoContext<'a> {
    opts: RunOptions<'a>,
    slots_dir: Option<PathBuf>,
}

fn run_cargo_steps(
    mode: Mode,
    graph: &WorkspaceGraph,
    scope: &Scope,
    cargo: &CargoContext<'_>,
    state: &mut RunState,
    out: &mut impl Write,
    err: &mut impl Write,
) {
    let opts = &cargo.opts;
    let slots_dir = cargo.slots_dir.as_deref();
    let wrapper = env::var_os("KAGAN_CARGO_WRAPPER");
    let home = home_dir();

    let (clippy_targets, test_targets, no_tests_pass) = match mode {
        Mode::Ci => (
            vec!["--workspace".to_string()],
            vec!["--workspace".to_string()],
            false,
        ),
        Mode::Fast | Mode::Review => {
            if scope.touched_crates.is_empty() {
                let _ = writeln!(out, "skip clippy and tests (no crates touched)");
                return;
            }
            let test_args = if scope.build_wide {
                vec!["--workspace".to_string()]
            } else {
                package_args(&scope.touched_crates)
            };
            let clippy_args = if mode == Mode::Review {
                let mut all_clippy = scope.touched_crates.clone();
                all_clippy.extend(scope.dependents.iter().cloned());
                if scope.build_wide || all_clippy.len() == graph.crates.len() {
                    vec!["--workspace".to_string()]
                } else {
                    package_args(&all_clippy)
                }
            } else {
                test_args.clone()
            };
            (clippy_args, test_args, true)
        }
        Mode::Hook => return,
    };

    let clippy_all = build_args(
        &["clippy"],
        &clippy_targets,
        &["--all-targets", "--locked", "--", "-D", "warnings"],
    );
    let clippy_default = build_args(
        &["clippy"],
        &clippy_targets,
        &["--locked", "--", "-D", "warnings"],
    );
    let test_tail: &[&str] = if no_tests_pass {
        &["--locked", "--no-fail-fast", "--no-tests=pass"]
    } else {
        &["--locked", "--no-fail-fast"]
    };
    let nextest = build_args(&["t"], &test_targets, test_tail);

    for (label, args) in [
        ("cargo clippy --all-targets", clippy_all),
        ("cargo clippy", clippy_default),
        ("cargo t", nextest),
    ] {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let spec = runner::cargo_command(wrapper.as_deref(), home.as_deref(), &refs);
        state.run(|| run_cargo_step(label, &spec, &args, slots_dir, opts, out, err));
    }
}

fn run_cargo_step(
    label: &str,
    spec: &runner::CommandSpec,
    cargo_args: &[String],
    slots_dir: Option<&Path>,
    opts: &RunOptions<'_>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> StepOutcome {
    let _guard = match slots_dir {
        Some(dir) => {
            let pool = slot::classify(cargo_args);
            match slot::acquire(dir, pool, || {
                let _ = writeln!(err, "build-slot: waiting for {} slot", pool.as_str());
            }) {
                Ok(guard) => Some(guard),
                Err(message) => {
                    let _ = writeln!(err, "FAIL {label}");
                    let _ = writeln!(err, "verify: {message}");
                    return StepOutcome {
                        label: label.to_string(),
                        passed: false,
                        duration: Duration::ZERO,
                    };
                }
            }
        }
        None => None,
    };
    runner::run_command(label, spec, opts, out, err)
}

fn build_args(prefix: &[&str], targets: &[String], suffix: &[&str]) -> Vec<String> {
    let mut args = Vec::with_capacity(prefix.len() + targets.len() + suffix.len());
    args.extend(prefix.iter().map(|s| (*s).to_string()));
    args.extend(targets.iter().cloned());
    args.extend(suffix.iter().map(|s| (*s).to_string()));
    args
}

fn run_extra_hook(
    opts: &RunOptions<'_>,
    state: &mut RunState,
    out: &mut impl Write,
    err: &mut impl Write,
) {
    let Some(raw) = env::var_os("KAGAN_VERIFY_EXTRA") else {
        return;
    };
    let Some(text) = raw.to_str() else {
        state.run(|| {
            let _ = writeln!(err, "FAIL KAGAN_VERIFY_EXTRA");
            let _ = writeln!(err, "verify: KAGAN_VERIFY_EXTRA must be valid UTF-8");
            StepOutcome {
                label: "KAGAN_VERIFY_EXTRA".to_string(),
                passed: false,
                duration: Duration::ZERO,
            }
        });
        return;
    };
    let home = home_dir();
    let parsed = match runner::parse_extra_command(text, home.as_deref()) {
        Ok(Some(spec)) => spec,
        Ok(None) => return,
        Err(message) => {
            state.run(|| {
                let _ = writeln!(err, "FAIL KAGAN_VERIFY_EXTRA");
                let _ = writeln!(err, "verify: {message}");
                StepOutcome {
                    label: "KAGAN_VERIFY_EXTRA".to_string(),
                    passed: false,
                    duration: Duration::ZERO,
                }
            });
            return;
        }
    };
    state.run(|| runner::run_command("KAGAN_VERIFY_EXTRA", &parsed, opts, out, err));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn validates_fix_mode_against_mode_and_ci_env() {
        for mode in [Mode::Hook, Mode::Fast, Mode::Review, Mode::Ci] {
            assert_eq!(
                validate_fix_mode(mode, FixMode::CheckOnly, Some(OsStr::new("1"))),
                Ok(())
            );
        }
        assert_eq!(validate_fix_mode(Mode::Fast, FixMode::Format, None), Ok(()));
        assert_eq!(
            validate_fix_mode(Mode::Fast, FixMode::Format, Some(OsStr::new(""))),
            Ok(())
        );
        for mode in [Mode::Hook, Mode::Review, Mode::Ci] {
            assert!(validate_fix_mode(mode, FixMode::Format, None).is_err());
        }
        for ci in ["1", "true"] {
            assert!(
                validate_fix_mode(Mode::Fast, FixMode::Format, Some(OsStr::new(ci))).is_err(),
                "expected refusal when CI={ci}"
            );
        }
    }

    #[test]
    fn formats_measure_table_with_status_and_total() {
        assert_eq!(format_measure_table(&[]), "");
        let table = format_measure_table(&[
            StepOutcome {
                label: "cargo fmt".to_string(),
                passed: true,
                duration: Duration::from_millis(250),
            },
            StepOutcome {
                label: "check.py all".to_string(),
                passed: false,
                duration: Duration::from_millis(1500),
            },
        ]);
        assert!(table.contains("Step"));
        assert!(table.contains("cargo fmt"));
        assert!(table.contains("ok"));
        assert!(table.contains("0.25s"));
        assert!(table.contains("check.py all"));
        assert!(table.contains("FAIL"));
        assert!(table.contains("1.50s"));
        assert!(table.contains("total"));
        assert!(table.contains("1.75s"));
    }

    #[test]
    fn maps_outcomes_to_statuses_and_exit_codes() {
        assert_eq!(compute_status(false, false), Status::Passed);
        assert_eq!(Status::Passed.exit_code(), 0);
        assert_eq!(compute_status(true, false), Status::Failed);
        assert_eq!(compute_status(true, true), Status::Failed);
        assert_eq!(Status::Failed.exit_code(), 1);
        assert_eq!(compute_status(false, true), Status::Incomplete);
        assert_eq!(Status::Incomplete.exit_code(), 3);
    }

    #[test]
    fn formats_not_run_lines_honestly_per_mode() {
        let scope = Scope {
            dependents: set(&["kg", "kg-ui"]),
            uncovered_non_doc: set(&["scripts/custom.sh"]),
            ..Scope::default()
        };
        let fast = format_summary(&Summary {
            mode: Mode::Fast,
            status: Status::Incomplete,
            not_run: build_not_run(
                Mode::Fast,
                Some(&scope),
                WorktreeState::Clean,
                "macos",
                false,
            ),
        });
        assert!(fast.contains("verify fast: INCOMPLETE"));
        assert!(fast.contains("NOT RUN: windows and linux builds/tests (running on macos)"));
        assert!(fast.contains("NOT RUN: dependents' clippy (kg, kg-ui)"));
        assert!(fast.contains("NOT RUN: dependents' tests (kg, kg-ui)"));
        assert!(fast.contains("NOT RUN: uncovered non-doc files (scripts/custom.sh)"));

        let review = format_summary(&Summary {
            mode: Mode::Review,
            status: Status::Passed,
            not_run: build_not_run(
                Mode::Review,
                Some(&scope),
                WorktreeState::Dirty,
                "linux",
                true,
            ),
        });
        assert!(!review.contains("dependents' clippy"));
        assert!(review.contains("NOT RUN: dependents' tests (kg, kg-ui)"));
        assert!(review.contains("NOT RUN: verify-receipt.json (working tree is dirty)"));
        assert!(review.contains("NOT RUN: remaining steps after earlier failure"));

        let hook = build_not_run(Mode::Hook, None, WorktreeState::Clean, "windows", false);
        assert!(hook.iter().any(|line| line.contains("jscpd")));
        assert!(
            hook.iter()
                .any(|line| line.contains("hook mode skips compiling"))
        );
        assert!(
            hook.iter()
                .any(|line| !line.contains("macos and windows") && line.contains("macos and linux"))
        );
    }

    #[test]
    fn rechecks_worktree_before_writing_receipt() {
        for mode in [Mode::Review, Mode::Ci] {
            let became_dirty =
                receipt_worktree_state(mode, WorktreeState::Clean, || Ok(WorktreeState::Dirty));
            assert_eq!(became_dirty, Ok(WorktreeState::Dirty));
            let not_run = build_not_run(
                mode,
                Some(&Scope::default()),
                WorktreeState::Dirty,
                "macos",
                false,
            );
            assert!(
                not_run
                    .iter()
                    .any(|line| line == "verify-receipt.json (working tree is dirty)")
            );

            let stayed_dirty = receipt_worktree_state(mode, WorktreeState::Dirty, || {
                panic!("recheck must not run when tree started dirty");
            });
            assert_eq!(stayed_dirty, Ok(WorktreeState::Dirty));
        }

        let fast = receipt_worktree_state(Mode::Fast, WorktreeState::Clean, || {
            panic!("recheck must not run in fast mode");
        });
        assert_eq!(fast, Ok(WorktreeState::Clean));
    }

    #[cfg(unix)]
    #[test]
    fn smoke_script_syntax_error_in_scene_fails() {
        use crate::cli::OutputMode;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("scripts/smoke-scenes")).unwrap();
        fs::write(dir.path().join("scripts/smoke.sh"), "#!/bin/sh\necho ok\n").unwrap();
        fs::write(
            dir.path().join("scripts/smoke-scenes/bad.sh"),
            "#!/bin/sh\nif true; then\n",
        )
        .unwrap();
        let opts = RunOptions {
            cwd: dir.path(),
            output: OutputMode::Quiet,
        };
        let mut state = RunState::new(false);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        run_smoke_scripts(&opts, &mut state, &mut out, &mut err);
        assert!(state.any_failed);
        assert!(
            state
                .steps
                .iter()
                .any(|step| !step.passed && step.label.contains("bad.sh"))
        );
        assert!(
            state
                .steps
                .iter()
                .any(|step| step.passed && step.label.contains("smoke.sh"))
        );
    }

    #[test]
    fn filters_empty_home_before_userprofile() {
        assert_eq!(
            pick_home(
                Some(OsString::from("")),
                Some(OsString::from("C:\\Users\\dev"))
            ),
            Some(OsString::from("C:\\Users\\dev"))
        );
        assert_eq!(
            pick_home(Some(OsString::from("")), Some(OsString::from(""))),
            None
        );
        assert_eq!(
            pick_home(
                Some(OsString::from("/home/dev")),
                Some(OsString::from("C:\\Users\\dev"))
            ),
            Some(OsString::from("/home/dev"))
        );
    }
}
