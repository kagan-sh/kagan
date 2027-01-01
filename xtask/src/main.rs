#![forbid(unsafe_code)]

mod cli;
mod git;
mod receipt;
mod runner;
mod scope;
mod slot;
mod verify;

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();
    let action = match cli::parse_args(env::args_os().skip(1)) {
        Ok(action) => action,
        Err(message) => {
            let _ = writeln!(err, "xtask: {message}");
            return ExitCode::FAILURE;
        }
    };
    match action {
        cli::Action::Help => {
            let _ = write!(out, "{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        cli::Action::Skill => {
            let _ = write!(out, "{}", cli::SKILL);
            ExitCode::SUCCESS
        }
        cli::Action::CheckReceipt(config) => match verify::check_receipt(&config, &mut out) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                let _ = writeln!(err, "verify: {message}");
                ExitCode::FAILURE
            }
        },
        cli::Action::Run(config) => match verify::execute(&config, &mut out, &mut err) {
            Ok(status) => ExitCode::from(status.exit_code()),
            Err(message) => {
                let _ = writeln!(err, "verify: {message}");
                ExitCode::FAILURE
            }
        },
        cli::Action::Slot(args) => match slot::run_slot(&args, &mut err) {
            Ok(code) => exit_code(code),
            Err(message) => {
                let _ = writeln!(err, "slot: {message}");
                ExitCode::FAILURE
            }
        },
    }
}

fn exit_code(code: i32) -> ExitCode {
    u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from)
}
