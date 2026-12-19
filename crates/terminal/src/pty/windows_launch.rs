use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;

fn push_quoted(units: &[u16], line: &mut Vec<u16>) -> io::Result<()> {
    if units.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "argument contains a null",
        ));
    }
    if !units.is_empty()
        && !units
            .iter()
            .any(|c| matches!(*c, 0x20 | 0x09 | 0x0a | 0x0b | 0x22))
    {
        line.extend_from_slice(units);
        return Ok(());
    }
    line.push(u16::from(b'"'));
    let mut i = 0;
    while i < units.len() {
        let mut backslashes = 0;
        while i < units.len() && units[i] == u16::from(b'\\') {
            backslashes += 1;
            i += 1;
        }
        if i == units.len() {
            for _ in 0..backslashes * 2 {
                line.push(u16::from(b'\\'));
            }
            break;
        }
        if units[i] == u16::from(b'"') {
            for _ in 0..=backslashes * 2 {
                line.push(u16::from(b'\\'));
            }
        } else {
            for _ in 0..backslashes {
                line.push(u16::from(b'\\'));
            }
        }
        line.push(units[i]);
        i += 1;
    }
    line.push(u16::from(b'"'));
    Ok(())
}

pub(super) fn command_line(program: &[u16], args: &[Vec<u16>]) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    push_quoted(program, &mut line)?;
    for arg in args {
        line.push(u16::from(b' '));
        push_quoted(arg, &mut line)?;
    }
    line.push(0);
    Ok(line)
}

const ARGUMENT_FORBIDDEN: &[u8] = b"\"%&|<>^!\r\n";
const SCRIPT_FORBIDDEN: &[u8] = b"\"%!\r\n\0";

fn contains_forbidden(units: &[u16], forbidden: &[u8]) -> bool {
    units
        .iter()
        .any(|&unit| forbidden.iter().any(|&byte| unit == u16::from(byte)))
}

fn batch_command_line(cmd_exe: &[u16], script: &[u16], args: &[Vec<u16>]) -> io::Result<Vec<u16>> {
    if contains_forbidden(script, SCRIPT_FORBIDDEN) || script.last() == Some(&u16::from(b'\\')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "batch script path cannot contain a quote, percent or newline, or end with a backslash",
        ));
    }
    let mut line = Vec::new();
    line.extend_from_slice(cmd_exe);
    line.extend(" /c \"\"".encode_utf16());
    line.extend_from_slice(script);
    line.push(u16::from(b'"'));
    for arg in args {
        line.push(u16::from(b' '));
        push_quoted(arg, &mut line)?;
    }
    line.push(u16::from(b'"'));
    line.push(0);
    Ok(line)
}

pub(super) fn launch_line(
    resolved: &[u16],
    cmd_exe: &[u16],
    args: &[Vec<u16>],
) -> io::Result<Vec<u16>> {
    if is_batch(resolved) {
        batch_command_line(cmd_exe, resolved, args)
    } else {
        command_line(resolved, args)
    }
}

pub(super) fn environment_block(
    current: impl IntoIterator<Item = (Vec<u16>, Vec<u16>)>,
    env_remove: &[Vec<u16>],
    env: &[(Vec<u16>, Vec<u16>)],
) -> io::Result<Vec<u16>> {
    use std::collections::BTreeMap;

    let mut envs: BTreeMap<String, (Vec<u16>, Vec<u16>)> = current
        .into_iter()
        .map(|(key, value)| (env_key(&key), (key, value)))
        .collect();
    for key in env_remove {
        envs.remove(&env_key(key));
    }
    for (key, value) in env {
        envs.insert(env_key(key), (key.clone(), value.clone()));
    }
    let mut block = Vec::new();
    for (_, (key, value)) in envs {
        // Windows per-drive cwd keys (=C:) are not valid environment names; the child cwd sets them.
        if key.first() == Some(&u16::from(b'=')) {
            continue;
        }
        if key.contains(&0) || key.contains(&u16::from(b'=')) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "environment key contains a null or '='",
            ));
        }
        if value.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "environment value contains a null",
            ));
        }
        block.extend(key);
        block.push(u16::from(b'='));
        block.extend(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

fn env_key(key: &[u16]) -> String {
    String::from_utf16_lossy(key).to_uppercase()
}

fn env_key_os(key: &OsStr) -> String {
    key.to_string_lossy().to_uppercase()
}

pub(super) fn env_value(
    key: &str,
    current: impl IntoIterator<Item = (OsString, OsString)>,
    env_remove: &[OsString],
    env: &[(OsString, OsString)],
) -> Option<OsString> {
    let key = key.to_uppercase();
    let mut found = current
        .into_iter()
        .find_map(|(name, value)| (env_key_os(&name) == key).then_some(value));
    if env_remove.iter().any(|name| env_key_os(name) == key) {
        found = None;
    }
    for (name, value) in env {
        if env_key_os(name) == key {
            found = Some(value.clone());
        }
    }
    found
}

pub(super) fn resolve_application(
    program: &OsStr,
    path: Option<&OsStr>,
    pathext: Option<&OsStr>,
) -> io::Result<PathBuf> {
    let program_path = std::path::Path::new(program);
    let found = if program_path.is_absolute() || program_path.components().count() > 1 {
        program_path.to_path_buf()
    } else {
        kg_process::find_program(program_path, path, pathext).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("program not found: {}", program.to_string_lossy()),
            )
        })?
    };
    std::path::absolute(found)
}

pub(super) fn is_batch(program: &[u16]) -> bool {
    has_ascii_suffix(program, ".bat") || has_ascii_suffix(program, ".cmd")
}

pub(super) fn check_batch_arguments(program: &[u16], args: &[Vec<u16>]) -> io::Result<()> {
    if !is_batch(program) {
        return Ok(());
    }
    for arg in args {
        if contains_forbidden(arg, ARGUMENT_FORBIDDEN) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "batch-file arguments cannot contain cmd.exe metacharacters",
            ));
        }
    }
    Ok(())
}

fn has_ascii_suffix(units: &[u16], suffix: &str) -> bool {
    let suffix: Vec<u16> = suffix.encode_utf16().collect();
    units.len() >= suffix.len()
        && units[units.len() - suffix.len()..]
            .iter()
            .zip(&suffix)
            .all(|(&unit, &expected)| ascii_lower(unit) == expected)
}

fn ascii_lower(unit: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&unit) {
        unit + 32
    } else {
        unit
    }
}
