use std::path::Path;
use std::process::Command;

pub fn git_daemon_url(repo: &Path) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static URLS: OnceLock<Mutex<HashMap<std::path::PathBuf, String>>> = OnceLock::new();
    let path = dunce::canonicalize(repo).ok()?;
    let urls = URLS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut urls = urls.lock().ok()?;
    if let Some(url) = urls.get(&path) {
        return Some(url.clone());
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    let port = start_git_daemon(&path)?;
    let url = format!("git://127.0.0.1:{port}/{name}");
    urls.insert(path, url.clone());
    Some(url)
}

#[cfg(unix)]
fn start_git_daemon(path: &Path) -> Option<u16> {
    use std::os::fd::OwnedFd;
    use std::process::Stdio;

    let parent = path.parent()?.to_path_buf();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let parent = parent.clone();
            std::thread::spawn(move || {
                let Ok(input) = stream.try_clone() else {
                    return;
                };
                let input: OwnedFd = input.into();
                let output: OwnedFd = stream.into();
                let _ = Command::new("git")
                    .args([
                        "daemon",
                        "--inetd",
                        "--export-all",
                        "--enable=receive-pack",
                        &format!("--base-path={}", parent.display()),
                    ])
                    .stdin(Stdio::from(input))
                    .stdout(Stdio::from(output))
                    .stderr(Stdio::null())
                    .status();
            });
        }
    });
    Some(port)
}

#[cfg(windows)]
fn start_git_daemon(path: &Path) -> Option<u16> {
    use std::process::Stdio;

    let parent = path.parent()?.to_path_buf();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    drop(listener);
    Command::new("git")
        .args([
            "daemon",
            "--reuseaddr",
            "--listen=127.0.0.1",
            &format!("--port={port}"),
            "--export-all",
            "--enable=receive-pack",
            &format!("--base-path={}", parent.display()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    Some(port)
}
