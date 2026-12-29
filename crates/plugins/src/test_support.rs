use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const FAKE_SSH: &str = "#!/bin/sh\ncmd=\"\"\nfor arg in \"$@\"; do\n  cmd=\"$arg\"\ndone\ncase \"$cmd\" in\n  git-receive-pack*) exec git receive-pack \"$KAGAN_TEST_GIT_REPO\" ;;\n  *) exec git upload-pack \"$KAGAN_TEST_GIT_REPO\" ;;\nesac\n";

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    for folder in std::env::split_paths(&path) {
        for suffix in suffixes {
            let candidate = folder.join(format!("{name}{suffix}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn shell() -> Option<PathBuf> {
    if let Some(sh) = find_in_path("sh") {
        return Some(sh);
    }
    if let Some(sh) = Path::new("/bin/sh")
        .is_file()
        .then(|| PathBuf::from("/bin/sh"))
    {
        return Some(sh);
    }
    let git = find_in_path("git")?;
    let root = git.parent()?.parent()?;
    ["bin/sh.exe", "usr/bin/sh.exe"]
        .into_iter()
        .map(|relative| root.join(relative))
        .find(|candidate| candidate.is_file())
}

fn install_fake_ssh() -> Option<()> {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    let ok = *INSTALLED.get_or_init(|| {
        let Some(sh) = shell() else {
            return false;
        };
        let Ok(dir) = tempfile::Builder::new()
            .prefix("kagan-fake-ssh-")
            .tempdir_in(std::env::temp_dir())
        else {
            return false;
        };
        let script = dir.keep().join("ssh.sh");
        if std::fs::write(&script, FAKE_SSH).is_err() {
            return false;
        }
        let quote = |path: &Path| path.display().to_string().replace('\\', "/");
        let command = format!("\"{}\" \"{}\"", quote(&sh), quote(&script));
        // SAFETY: nextest runs each test in its own process.
        unsafe {
            std::env::set_var("GIT_SSH_COMMAND", command);
        }
        true
    });
    ok.then_some(())
}

#[must_use]
pub fn git_daemon_url(repo: &Path) -> Option<String> {
    let path = dunce::canonicalize(repo).ok()?;
    install_fake_ssh()?;
    // SAFETY: nextest runs each test in its own process.
    unsafe {
        std::env::set_var("KAGAN_TEST_GIT_REPO", &path);
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some(format!("ssh://git@127.0.0.1/{name}"))
}
