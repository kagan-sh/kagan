use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(crate) struct PtySize {
    pub(crate) rows: u16,
    pub(crate) cols: u16,
}

pub(crate) struct CommandBuilder {
    program: OsString,
    args: Vec<OsString>,
    cwd: Option<PathBuf>,
    env_remove: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
}

impl CommandBuilder {
    pub(crate) fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_owned(),
            args: Vec::new(),
            cwd: None,
            env_remove: Vec::new(),
            env: Vec::new(),
        }
    }

    pub(crate) fn args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
    }

    pub(crate) fn cwd(&mut self, dir: PathBuf) {
        self.cwd = Some(dir);
    }

    pub(crate) fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) {
        self.env
            .push((key.as_ref().to_owned(), value.as_ref().to_owned()));
    }

    pub(crate) fn env_remove(&mut self, key: impl AsRef<OsStr>) {
        self.env_remove.push(key.as_ref().to_owned());
    }
}

#[cfg(unix)]
pub(crate) use unix::{Child, MasterPty, SlavePty, openpty};

#[cfg(windows)]
pub(crate) use windows::{Child, MasterPty, openpty};

pub(crate) struct PtyPair {
    pub(crate) master: MasterPty,
    #[cfg(unix)]
    pub(crate) slave: SlavePty,
}

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod windows_launch;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pty::windows_launch::{
        check_batch_arguments, command_line, env_value, environment_block, launch_line,
        resolve_application,
    };
    use std::io;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn line_text(line: &[u16]) -> String {
        assert_eq!(line.last(), Some(&0));
        String::from_utf16(&line[..line.len() - 1]).unwrap()
    }

    #[cfg(unix)]
    fn bare_agent(dir: &std::path::Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let program = dir.join("kg-test-agent.cmd");
        std::fs::write(&program, b"echo\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn command_line_quotes_like_the_msvc_runtime() {
        let line = command_line(
            &wide("C:\\Program Files\\kg.exe"),
            &[
                wide("plain"),
                wide("two words"),
                wide(""),
                wide("C:\\my dir\\"),
                wide("say \"hi\""),
                wide("a\\\"b"),
            ],
        )
        .unwrap();
        assert_eq!(
            line_text(&line),
            r#""C:\Program Files\kg.exe" plain "two words" "" "C:\my dir\\" "say \"hi\"" "a\\\"b""#
        );
    }

    #[test]
    fn quoting_refuses_a_null() {
        let error = command_line(&wide("kg.exe"), &[vec![u16::from(b'a'), 0]])
            .expect_err("a null cannot reach the command line");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn environment_block_sorts_skips_drive_keys_and_applies_overrides() {
        let block = environment_block(
            vec![
                (wide("=C:"), wide("C:\\project")),
                (wide("Path"), wide("old")),
                (wide("B"), wide("2")),
                (wide("A"), wide("1")),
            ],
            &[wide("b")],
            &[
                (wide("PATH"), wide("new")),
                (wide("C"), wide("3")),
                (wide("=D:"), wide("D:\\")),
            ],
        )
        .unwrap();
        assert_eq!(block, wide("A=1\0C=3\0PATH=new\0\0"));
    }

    #[test]
    fn environment_block_refuses_nulls_and_embedded_equals() {
        let key = environment_block(vec![(wide("A=B"), wide("1"))], &[], &[])
            .expect_err("a key cannot contain '='");
        assert_eq!(key.kind(), io::ErrorKind::InvalidInput);
        let value = environment_block(vec![(wide("A"), vec![u16::from(b'x'), 0])], &[], &[])
            .expect_err("a value cannot contain a null");
        assert_eq!(value.kind(), io::ErrorKind::InvalidInput);
        let empty = environment_block(Vec::<(Vec<u16>, Vec<u16>)>::new(), &[], &[]).unwrap();
        assert_eq!(empty, vec![0, 0]);
    }

    #[test]
    fn env_value_is_case_insensitive_and_honours_removals_and_overrides() {
        let current = vec![(OsString::from("Path"), OsString::from("old"))];
        assert_eq!(
            env_value("PATH", current.clone(), &[], &[]),
            Some(OsString::from("old"))
        );
        assert_eq!(
            env_value("PATH", current.clone(), &[OsString::from("path")], &[]),
            None
        );
        assert_eq!(
            env_value(
                "PATH",
                current,
                &[],
                &[(OsString::from("PATH"), OsString::from("new"))],
            ),
            Some(OsString::from("new"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_program_resolves_on_the_child_path_with_pathext() {
        let dir = tempfile::tempdir().unwrap();
        let program = bare_agent(dir.path());
        let resolved = resolve_application(
            OsStr::new("kg-test-agent"),
            Some(dir.path().as_os_str()),
            Some(OsStr::new(".CMD")),
        )
        .unwrap();
        assert_eq!(resolved, std::path::absolute(program).unwrap());
    }

    #[test]
    fn launch_line_runs_batch_targets_through_cmd_with_outer_quotes() {
        let line = launch_line(
            &wide(r"C:\Program Files\npm\claude.cmd"),
            &wide(r"C:\Windows\System32\cmd.exe"),
            &[wide("plain"), wide("two words")],
        )
        .unwrap();
        assert_eq!(
            line_text(&line),
            "C:\\Windows\\System32\\cmd.exe /c \"\"C:\\Program Files\\npm\\claude.cmd\" plain \"two words\"\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_batch_name_launches_with_its_resolved_path() {
        let dir = tempfile::tempdir().unwrap();
        bare_agent(dir.path());
        let resolved = resolve_application(
            OsStr::new("kg-test-agent"),
            Some(dir.path().as_os_str()),
            Some(OsStr::new(".CMD")),
        )
        .unwrap();
        assert!(resolved.is_absolute());
        let resolved_units: Vec<u16> = resolved.to_string_lossy().encode_utf16().collect();
        let line = launch_line(
            &resolved_units,
            &wide(r"C:\Windows\System32\cmd.exe"),
            &[wide("arg")],
        )
        .unwrap();
        let expected = format!(
            r#"C:\Windows\System32\cmd.exe /c ""{}" arg""#,
            resolved.display()
        );
        assert_eq!(line_text(&line), expected);
    }

    #[test]
    fn launch_line_uses_the_resolved_program_as_its_first_token() {
        let line = launch_line(&wide(r"C:\bin\agent.exe"), &[], &[wide("arg")]).unwrap();
        assert_eq!(line_text(&line), r"C:\bin\agent.exe arg");
    }

    #[test]
    fn a_missing_program_is_reported_as_not_found() {
        let error = resolve_application(
            OsStr::new("kg-definitely-missing-program"),
            Some(OsStr::new("/nonexistent")),
            None,
        )
        .expect_err("a missing program cannot start");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn batch_programs_refuse_quotes_and_percent_in_arguments() {
        assert!(
            check_batch_arguments(&wide("C:\\bin\\agent.CMD"), &[wide("safe"), wide("a b")])
                .is_ok()
        );
        for program in ["agent.bat", "AGENT.CMD"] {
            for arg in [
                "a\"b",
                "%PATH%",
                "a&calc.exe",
                "a|b",
                "a<b",
                "a>b",
                "a^b",
                "a!b",
                "a\rb",
                "a\nb",
            ] {
                let error = check_batch_arguments(&wide(program), &[wide(arg)])
                    .expect_err("batch arguments re-parse cmd.exe metacharacters");
                assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            }
        }
        assert!(
            check_batch_arguments(&wide("C:\\bin\\agent.exe"), &[wide("%PATH%"), wide("a\"b")])
                .is_ok()
        );
    }

    #[test]
    fn batch_scripts_refuse_cmd_metacharacters_in_the_path() {
        let cmd = wide(r"C:\Windows\System32\cmd.exe");
        for script in [
            r"C:\bin\%PATH%.cmd".to_owned(),
            "C:\\bin\\a\rb.cmd".to_owned(),
            "C:\\bin\\a\nb.cmd".to_owned(),
        ] {
            let error = launch_line(&wide(&script), &cmd, &[])
                .expect_err("batch script path re-parses percent and newlines");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }
}
