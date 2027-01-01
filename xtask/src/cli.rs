use std::ffi::OsString;
use std::fmt;
use std::str::FromStr;

pub(crate) const DEFAULT_BASE: &str = "origin/main";
pub(crate) const SKILL: &str = include_str!("../SKILL.md");

pub(crate) const USAGE: &str = "\
Usage:
  cargo verify [hook|fast|review|ci] [--base <ref>] [--keep-going] [--verbose] [--measure] [--fix] [--no-slot]
  cargo verify [review|ci] --check-receipt [--base <ref>]
  cargo verify skill
  cargo slot <cargo-args...>

Modes:
  hook     Run scripts/check.py all --no-jscpd --base <merge-base> (no compiling)
  fast     Default. Run check.py all plus clippy and tests on touched crates
  review   Fast plus reverse-dependent clippy, KAGAN_VERIFY_EXTRA, and receipt
  ci       Run check.py all plus full workspace clippy and tests (and receipt)
  skill    Print the full cargo verify guide (xtask/SKILL.md)

Flags:
  --base <ref>     Base commit/ref for merge-base diffing (default: origin/main)
  --keep-going     Continue running remaining steps after a step fails
  --verbose        Stream output for all steps instead of quiet-on-green buffering
  --measure        Print per-step status and duration table
  --fix            Run `cargo fmt` before checks in fast mode (refused in hook/review/ci or when CI is set)
  --no-slot        Skip native build-slot locking (also skipped when CI or KAGAN_CARGO_WRAPPER is set)
  --check-receipt  Validate verify-receipt.json against clean tree, HEAD, and base
  -h, --help       Show this help text

Environment:
  CI                   Non-empty skips native build-slot locking.
  KAGAN_CARGO_WRAPPER  Optional wrapper prefixed to compiling cargo commands; setting it
                       also skips native build-slot locking. Do not wrap both outer
                       `cargo verify` and inner KAGAN_CARGO_WRAPPER with a non-reentrant
                       lock; invoke `KAGAN_CARGO_WRAPPER=... cargo verify ...` or run
                       target/debug/xtask directly.
  KAGAN_VERIFY_EXTRA   Optional extra command run in review mode without a shell.

Build slots:
  cargo verify and `cargo slot <cargo-args...>` take OS file-lock slots under
  <git-common-dir>/kagan-build-slots/ shared by every worktree of the repo:
    heavy (1):   --workspace, llvm-cov, or test/nextest/t/clippy without -p/--package
    light (3):   -p/--package checks, clippy, tests, and other non-heavy commands
    mutants (1): mutants

Exit codes:
  0  PASSED
  1  FAILED (or invalid arguments / receipt)
  3  INCOMPLETE (all executed steps passed, uncovered non-doc files remain)
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Hook,
    Fast,
    Review,
    Ci,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputMode {
    Quiet,
    Verbose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FixMode {
    CheckOnly,
    Format,
}

impl Mode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Hook => "hook",
            Self::Fast => "fast",
            Self::Review => "review",
            Self::Ci => "ci",
        }
    }

    pub(crate) fn writes_receipt(self) -> bool {
        matches!(self, Self::Review | Self::Ci)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "hook" => Ok(Self::Hook),
            "fast" => Ok(Self::Fast),
            "review" => Ok(Self::Review),
            "ci" => Ok(Self::Ci),
            _ => Err(format!(
                "unknown mode: {value} (expected hook, fast, review, or ci)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunConfig {
    pub mode: Mode,
    pub base: String,
    pub keep_going: bool,
    pub output: OutputMode,
    pub measure: bool,
    pub fix: FixMode,
    pub no_slot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReceiptCheckConfig {
    pub base: String,
    pub expected_mode: Option<Mode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Help,
    Skill,
    Run(RunConfig),
    CheckReceipt(ReceiptCheckConfig),
    Slot(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SlotLock {
    #[default]
    Enabled,
    Disabled,
}

struct ParsedFlags {
    mode: Option<Mode>,
    base: String,
    keep_going: bool,
    check_receipt: bool,
    output: OutputMode,
    measure: bool,
    fix: FixMode,
    slot_lock: SlotLock,
}

impl Default for ParsedFlags {
    fn default() -> Self {
        Self {
            mode: None,
            base: DEFAULT_BASE.to_string(),
            keep_going: false,
            check_receipt: false,
            output: OutputMode::Quiet,
            measure: false,
            fix: FixMode::CheckOnly,
            slot_lock: SlotLock::default(),
        }
    }
}

fn decode_arg(raw: OsString) -> Result<String, String> {
    raw.into_string()
        .map_err(|_| "arguments must be valid UTF-8".to_string())
}

pub(crate) fn parse_args<I, S>(args: I) -> Result<Action, String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut iter = args.into_iter().map(Into::into);
    let Some(first) = iter.next() else {
        return Ok(Action::Help);
    };
    let first = decode_arg(first)?;
    match first.as_str() {
        "-h" | "--help" => Ok(Action::Help),
        "verify" => parse_verify(iter),
        "slot" => parse_slot(iter),
        _ => Err(format!("unknown command: {first} (try 'verify --help')")),
    }
}

fn parse_slot(iter: impl Iterator<Item = OsString>) -> Result<Action, String> {
    let mut args = Vec::new();
    for raw in iter {
        let arg = decode_arg(raw)?;
        if args.is_empty() && (arg == "-h" || arg == "--help") {
            return Ok(Action::Help);
        }
        args.push(arg);
    }
    if args.is_empty() {
        return Err(
            "slot requires cargo arguments (for example: cargo slot t -p kg-core)".to_string(),
        );
    }
    Ok(Action::Slot(args))
}

fn parse_verify(mut iter: impl Iterator<Item = OsString>) -> Result<Action, String> {
    let mut flags = ParsedFlags::default();

    if let Some(raw) = iter.next() {
        let first = decode_arg(raw)?;
        if first == "-h" || first == "--help" {
            return Ok(Action::Help);
        }
        if first == "skill" {
            return parse_skill(iter);
        }
        apply_verify_arg(&first, &mut iter, &mut flags)?;
    }

    while let Some(raw) = iter.next() {
        let arg = decode_arg(raw)?;
        if arg == "-h" || arg == "--help" {
            return Ok(Action::Help);
        }
        apply_verify_arg(&arg, &mut iter, &mut flags)?;
    }

    finalize_action(flags)
}

fn parse_skill(mut iter: impl Iterator<Item = OsString>) -> Result<Action, String> {
    let Some(raw) = iter.next() else {
        return Ok(Action::Skill);
    };
    let next = decode_arg(raw)?;
    if next == "-h" || next == "--help" {
        if let Some(extra) = iter.next() {
            let extra = decode_arg(extra)?;
            return Err(format!(
                "unexpected argument after 'skill': {extra} (cargo verify skill takes no arguments)"
            ));
        }
        return Ok(Action::Help);
    }
    Err(format!(
        "unexpected argument after 'skill': {next} (cargo verify skill takes no arguments)"
    ))
}

fn apply_verify_arg(
    arg: &str,
    iter: &mut impl Iterator<Item = OsString>,
    flags: &mut ParsedFlags,
) -> Result<(), String> {
    match arg {
        "--keep-going" => flags.keep_going = true,
        "--check-receipt" => flags.check_receipt = true,
        "--verbose" => flags.output = OutputMode::Verbose,
        "--measure" => flags.measure = true,
        "--fix" => flags.fix = FixMode::Format,
        "--no-slot" => flags.slot_lock = SlotLock::Disabled,
        "--base" => {
            let next = iter
                .next()
                .ok_or_else(|| "--base requires a ref argument".to_string())?
                .into_string()
                .map_err(|_| "--base ref must be valid UTF-8".to_string())?;
            if next.is_empty() {
                return Err("--base ref must not be empty".to_string());
            }
            flags.base = next;
        }
        _ => {
            if let Some(value) = arg.strip_prefix("--base=") {
                if value.is_empty() {
                    return Err("--base ref must not be empty".to_string());
                }
                flags.base = value.to_string();
            } else if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            } else {
                let parsed = Mode::from_str(arg)?;
                if flags.mode.replace(parsed).is_some() {
                    return Err(format!("duplicate mode: {arg}"));
                }
            }
        }
    }
    Ok(())
}

fn finalize_action(flags: ParsedFlags) -> Result<Action, String> {
    if flags.check_receipt {
        if flags.keep_going {
            return Err("--check-receipt cannot be combined with --keep-going".to_string());
        }
        if flags.output == OutputMode::Verbose {
            return Err("--check-receipt cannot be combined with --verbose".to_string());
        }
        if flags.fix == FixMode::Format {
            return Err("--check-receipt cannot be combined with --fix".to_string());
        }
        if flags.measure {
            return Err("--check-receipt cannot be combined with --measure".to_string());
        }
        if flags.slot_lock == SlotLock::Disabled {
            return Err("--check-receipt cannot be combined with --no-slot".to_string());
        }
        if let Some(mode) = flags.mode
            && !mode.writes_receipt()
        {
            return Err("--check-receipt only validates review or ci receipts".to_string());
        }
        return Ok(Action::CheckReceipt(ReceiptCheckConfig {
            base: flags.base,
            expected_mode: flags.mode,
        }));
    }

    let mode = flags.mode.unwrap_or(Mode::Fast);
    if flags.fix == FixMode::Format && mode != Mode::Fast {
        return Err(format!("--fix is only allowed in fast mode, not {mode}"));
    }

    Ok(Action::Run(RunConfig {
        mode,
        base: flags.base,
        keep_going: flags.keep_going,
        output: flags.output,
        measure: flags.measure,
        fix: flags.fix,
        no_slot: flags.slot_lock == SlotLock::Disabled,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Action, String> {
        parse_args(args.iter().copied())
    }

    fn run_cfg(mode: Mode, base: &str) -> RunConfig {
        RunConfig {
            mode,
            base: base.to_string(),
            keep_going: false,
            output: OutputMode::Quiet,
            measure: false,
            fix: FixMode::CheckOnly,
            no_slot: false,
        }
    }

    #[test]
    fn parses_defaults_modes_and_flags() {
        assert_eq!(parse(&[]), Ok(Action::Help));
        assert_eq!(parse(&["--help"]), Ok(Action::Help));
        assert_eq!(parse(&["verify", "--help"]), Ok(Action::Help));
        assert_eq!(
            parse(&["verify"]),
            Ok(Action::Run(run_cfg(Mode::Fast, DEFAULT_BASE)))
        );
        for (raw, want) in [
            ("hook", Mode::Hook),
            ("fast", Mode::Fast),
            ("review", Mode::Review),
            ("ci", Mode::Ci),
        ] {
            assert_eq!(
                parse(&["verify", raw]),
                Ok(Action::Run(run_cfg(want, DEFAULT_BASE)))
            );
        }
        assert_eq!(
            parse(&["verify", "--keep-going", "--base", "main", "review"]),
            Ok(Action::Run(RunConfig {
                keep_going: true,
                ..run_cfg(Mode::Review, "main")
            }))
        );
        assert_eq!(
            parse(&["verify", "--verbose", "--measure", "--fix"]),
            Ok(Action::Run(RunConfig {
                output: OutputMode::Verbose,
                measure: true,
                fix: FixMode::Format,
                ..run_cfg(Mode::Fast, DEFAULT_BASE)
            }))
        );
        assert_eq!(
            parse(&["verify", "fast", "--fix", "--base=HEAD~1"]),
            Ok(Action::Run(RunConfig {
                fix: FixMode::Format,
                ..run_cfg(Mode::Fast, "HEAD~1")
            }))
        );
        assert_eq!(
            parse(&["verify", "review", "--no-slot"]),
            Ok(Action::Run(RunConfig {
                no_slot: true,
                ..run_cfg(Mode::Review, DEFAULT_BASE)
            }))
        );
    }

    #[test]
    fn parses_slot_cargo_args_and_rejects_missing_args() {
        assert_eq!(
            parse(&["slot", "t", "-p", "kg-core"]),
            Ok(Action::Slot(vec![
                "t".to_string(),
                "-p".to_string(),
                "kg-core".to_string(),
            ]))
        );
        assert_eq!(parse(&["slot", "--help"]), Ok(Action::Help));
        assert_eq!(parse(&["slot", "-h"]), Ok(Action::Help));
        assert_eq!(
            parse(&["slot", "clippy", "--all-targets", "--", "-D", "warnings"]),
            Ok(Action::Slot(vec![
                "clippy".to_string(),
                "--all-targets".to_string(),
                "--".to_string(),
                "-D".to_string(),
                "warnings".to_string(),
            ]))
        );
        assert_eq!(
            parse(&["slot"]),
            Err("slot requires cargo arguments (for example: cargo slot t -p kg-core)".to_string())
        );
    }

    #[test]
    fn parses_receipt_check_and_rejects_invalid_combinations() {
        assert_eq!(
            parse(&["verify", "--check-receipt"]),
            Ok(Action::CheckReceipt(ReceiptCheckConfig {
                base: DEFAULT_BASE.to_string(),
                expected_mode: None,
            }))
        );
        assert_eq!(
            parse(&["verify", "review", "--check-receipt", "--base", "main"]),
            Ok(Action::CheckReceipt(ReceiptCheckConfig {
                base: "main".to_string(),
                expected_mode: Some(Mode::Review),
            }))
        );
        for bad in [
            &["other"][..],
            &["verify", "bogus"][..],
            &["verify", "fast", "ci"][..],
            &["verify", "--base"][..],
            &["verify", "--base="][..],
            &["verify", "--unknown"][..],
            &["verify", "hook", "--fix"][..],
            &["verify", "review", "--fix"][..],
            &["verify", "ci", "--fix"][..],
            &["verify", "--check-receipt", "--keep-going"][..],
            &["verify", "--check-receipt", "--verbose"][..],
            &["verify", "--verbose", "--check-receipt"][..],
            &["verify", "--check-receipt", "--fix"][..],
            &["verify", "--check-receipt", "--measure"][..],
            &["verify", "--check-receipt", "--no-slot"][..],
            &["verify", "fast", "--check-receipt"][..],
            &["verify", "hook", "--check-receipt"][..],
        ] {
            assert!(parse(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn parses_skill_and_rejects_trailing_args() {
        assert_eq!(parse(&["verify", "skill"]), Ok(Action::Skill));
        assert_eq!(parse(&["verify", "skill", "--help"]), Ok(Action::Help));
        assert_eq!(parse(&["verify", "skill", "-h"]), Ok(Action::Help));
        for bad in [
            &["verify", "skill", "extra"][..],
            &["verify", "skill", "--fix"][..],
            &["verify", "skill", "fast"][..],
            &["verify", "fast", "skill"][..],
            &["verify", "skill", "--check-receipt"][..],
            &["verify", "skill", "--help", "extra"][..],
        ] {
            assert!(parse(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn skill_doc_covers_modes_flags_exit_codes_and_env() {
        for token in [
            "cargo verify skill",
            "hook",
            "fast",
            "review",
            "ci",
            "--base",
            "--keep-going",
            "--verbose",
            "--measure",
            "--fix",
            "--no-slot",
            "--check-receipt",
            "cargo slot",
            "kagan-build-slots",
            "Exit `0` (`PASSED`)",
            "Exit `1` (`FAILED`)",
            "Exit `3` (`INCOMPLETE`)",
            "NOT RUN",
            "KAGAN_CARGO_WRAPPER",
            "KAGAN_VERIFY_EXTRA",
        ] {
            assert!(SKILL.contains(token), "SKILL.md missing {token:?}");
        }
    }
}
