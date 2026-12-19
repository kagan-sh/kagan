use std::path::Path;

use super::Program;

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
