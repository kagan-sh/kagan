#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test stops at the first broken step"
)]
// Every test here drives `kg` over a unix socket, so the file is unix-only.
#![cfg(unix)]

#[cfg(unix)]
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Child;
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
#[test]
fn documented_first_run_commands_run() {
    let dir = tempfile::tempdir().unwrap();
    private(dir.path());
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let _ = std::fs::remove_file(&socket);
    let log = dir.path().join("server.log");
    let home = data.parent().unwrap();
    let mut server = Server::start(home, Some(&data), &socket, &log, "--headless");
    server.wait_until_listening();

    for command in first_run_commands() {
        let output = kg(&command, home, Some(&data), &socket);
        assert!(
            output.status.success(),
            "{command:?}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    let listed = kg(
        &["kg".into(), "project".into(), "list".into()],
        home,
        Some(&data),
        &socket,
    );
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains("personal"),
        "{}",
        String::from_utf8_lossy(&listed.stdout),
    );
    let status = kg(
        &["kg".into(), "status".into(), "--json".into()],
        home,
        Some(&data),
        &socket,
    );
    let value: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(
        value["status"]["dataDir"],
        std::fs::canonicalize(&data)
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );
    assert!(data.join("kagan.sqlite3").is_file());
    drop(server);
    let _ = std::fs::remove_file(&socket);
}

// macOS only until Linux and Windows offscreen are proven.
#[cfg(target_os = "macos")]
#[test]
fn offscreen_app_answers_ui_commands_and_captures_its_window() {
    let dir = tempfile::tempdir().unwrap();
    private(dir.path());
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let _ = std::fs::remove_file(&socket);
    let log = dir.path().join("server.log");
    let home = data.parent().unwrap();
    let mut server = Server::start(home, Some(&data), &socket, &log, "--offscreen");
    server.wait_until_listening();
    let open = kg(&["kg".into(), "open".into()], home, Some(&data), &socket);
    assert!(
        open.status.success(),
        "{}",
        server.failure("kg open failed")
    );

    // The window builds after `kg open` returns, so poll the snapshot as the smoke script does.
    let deadline = Instant::now() + Duration::from_secs(15);
    let (snapshot, text) = loop {
        let snapshot = kg(
            &["kg".into(), "ui".into(), "snapshot".into(), "--json".into()],
            home,
            Some(&data),
            &socket,
        );
        let text = String::from_utf8_lossy(&snapshot.stdout).into_owned();
        if (snapshot.status.success() && text.contains("sidebar-new-thread"))
            || Instant::now() > deadline
        {
            break (snapshot, text);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(
        snapshot.status.success() && text.contains("sidebar-new-thread"),
        "{}",
        server.failure(&format!(
            "{text}{}",
            String::from_utf8_lossy(&snapshot.stderr)
        ))
    );

    let image = dir.path().join("offscreen.png");
    let shot = kg(
        &[
            "kg".into(),
            "ui".into(),
            "screenshot".into(),
            image.display().to_string(),
            "--json".into(),
        ],
        home,
        Some(&data),
        &socket,
    );
    assert!(
        shot.status.success(),
        "{}",
        server.failure(&String::from_utf8_lossy(&shot.stdout))
    );
    // A blank or nearly blank frame has a handful of colours; the start screen has hundreds.
    let colours = distinct_colours(&image);
    assert!(colours >= 64, "the capture has only {colours} colours");
}

#[cfg(unix)]
#[test]
fn the_app_keeps_its_data_in_home_kagan_without_kg_data_dir() {
    let home = tempfile::tempdir().unwrap();
    private(home.path());
    let socket = home.path().join("kg.sock");
    let _ = std::fs::remove_file(&socket);
    let log = home.path().join("server.log");
    let status = ["kg".to_owned(), "status".into(), "--json".into()];

    let mut server = Server::start(home.path(), None, &socket, &log, "--headless");
    server.wait_until_listening();
    let output = kg(&status, home.path(), None, &socket);
    assert!(
        output.status.success(),
        "{}",
        server.failure("kg status failed")
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let kagan = home.path().join(".kagan");
    assert_eq!(
        value["status"]["dataDir"],
        std::fs::canonicalize(&kagan)
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );
    assert!(kagan.join("kagan.sqlite3").is_file());
    drop(server);
}

#[cfg(unix)]
fn first_run_commands() -> Vec<Vec<String>> {
    let book = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../book/src/start.md");
    let text = std::fs::read_to_string(&book).unwrap();
    let mut commands = Vec::new();
    let mut fence = false;
    let mut take = false;
    for line in text.lines() {
        if line.starts_with("```") {
            fence = !fence;
            take = false;
            continue;
        }
        if fence && line == "# Check that kg works" {
            take = true;
            continue;
        }
        if take {
            let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            assert!(
                words.first().is_some_and(|word| word == "kg"),
                "first-run line is not a kg command: {line}"
            );
            commands.push(words);
        }
    }
    assert!(
        commands.len() >= 2,
        "book/src/start.md has no first-run commands"
    );
    commands
}

#[cfg(target_os = "macos")]
fn distinct_colours(path: &Path) -> usize {
    let image = image::open(path).expect("the capture is a PNG").to_rgba8();
    image
        .pixels()
        .map(|pixel| pixel.0)
        .collect::<std::collections::HashSet<[u8; 4]>>()
        .len()
}

#[cfg(unix)]
fn private(dir: &Path) {
    // A named socket only opens in a folder no other user can enter.
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
fn kg(args: &[String], home: &Path, data: Option<&Path>, socket: &Path) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kg"));
    command.args(args.iter().skip(1));
    environment(&mut command, home, data, socket);
    command.output().unwrap()
}

#[cfg(unix)]
fn environment(command: &mut Command, home: &Path, data: Option<&Path>, socket: &Path) {
    command
        .env("HOME", home)
        .env("KG_SOCKET", socket)
        .env_remove("KG_DATA_DIR")
        .env_remove("KG_THREAD_ID")
        .env_remove("KG_PROJECT_ID")
        .env_remove("KG_ENVIRONMENT_ID");
    if let Some(data) = data {
        command.env("KG_DATA_DIR", data);
    }
}

#[cfg(unix)]
struct Server {
    child: Child,
    socket: PathBuf,
    log: PathBuf,
}

#[cfg(unix)]
impl Server {
    fn start(home: &Path, data: Option<&Path>, socket: &Path, log: &Path, mode: &str) -> Self {
        let err = File::create(log).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_kg"));
        command.arg(mode);
        environment(&mut command, home, data, socket);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(err);
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command.spawn().unwrap();
        Self {
            child,
            socket: socket.to_path_buf(),
            log: log.to_path_buf(),
        }
    }

    fn wait_until_listening(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !self.socket.exists() {
            assert!(
                Instant::now() <= deadline,
                "{}",
                self.failure("headless kg did not open its socket")
            );
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "{}",
                self.failure("headless kg exited")
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn failure(&self, message: &str) -> String {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        format!("{message}\n{log}")
    }
}

#[cfg(unix)]
impl Drop for Server {
    fn drop(&mut self) {
        let pid = self.child.id();
        let _ = Command::new("kill")
            // Without `--`, procps reads -<pid> as an option and keeps one digit; -1 kills every process we own.
            .args(["-9", "--", &format!("-{pid}")])
            .output();
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
    }
}

#[cfg(target_os = "macos")]
const PINK_PAGE: &str = "<!doctype html><title>Pink page</title><style>html,body{margin:0;height:100%;background:#ff0080}</style><h1>Pink page</h1>";

#[cfg(target_os = "macos")]
fn serve_pink_page() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PINK_PAGE}",
            PINK_PAGE.len()
        );
        for stream in listener.incoming().flatten() {
            let response = response.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut request = Vec::new();
                let mut chunk = [0u8; 512];
                loop {
                    let n = std::io::Read::read(&mut stream, &mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&chunk[..n]);
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            });
        }
    });
    port
}

#[cfg(target_os = "macos")]
fn pink_pixels(path: &Path) -> usize {
    let Ok(image) = image::open(path) else {
        return 0;
    };
    image
        .to_rgba8()
        .pixels()
        .filter(|pixel| {
            pixel.0[0].abs_diff(255) <= 24 && pixel.0[1] <= 24 && pixel.0[2].abs_diff(128) <= 24
        })
        .count()
}

#[cfg(target_os = "macos")]
fn kg_ok(server: &Server, args: &[&str], home: &Path, data: &Path, socket: &Path) -> Vec<u8> {
    let mut full = vec!["kg".to_owned()];
    full.extend(args.iter().map(|arg| (*arg).to_owned()));
    let output = kg(&full, home, Some(data), socket);
    assert!(
        output.status.success(),
        "{}",
        server.failure(&format!(
            "kg {} failed:\n{}{}",
            full[1..].join(" "),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        ))
    );
    output.stdout
}

#[cfg(target_os = "macos")]
fn snapshot(server: &Server, home: &Path, data: &Path, socket: &Path) -> String {
    let output = kg_ok(server, &["ui", "snapshot"], home, data, socket);
    String::from_utf8_lossy(&output).into_owned()
}

#[cfg(target_os = "macos")]
fn wait_snapshot(server: &Server, needle: &str, home: &Path, data: &Path, socket: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = snapshot(server, home, data, socket);
        if text.contains(needle) {
            return text;
        }
        assert!(
            Instant::now() <= deadline,
            "{}",
            server.failure(&format!("kg ui snapshot never showed {needle}:\n{text}"))
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(target_os = "macos")]
fn start_terminal_thread(
    server: &Server,
    home: &Path,
    data: &Path,
    socket: &Path,
    dir: &Path,
) -> String {
    let project_dir = dir.join("project");
    std::fs::create_dir(&project_dir).unwrap();
    let added = kg_ok(
        server,
        &["--json", "project", "add", project_dir.to_str().unwrap()],
        home,
        data,
        socket,
    );
    let project: serde_json::Value = serde_json::from_slice(&added).unwrap();
    let project_id = project["project"]["id"].as_str().unwrap().to_owned();
    let ran = kg_ok(
        server,
        &[
            "--json",
            "thread",
            "run",
            "--project-id",
            &project_id,
            "--program",
            "/usr/bin/true",
            "--environment",
            "project-default",
        ],
        home,
        data,
        socket,
    );
    let thread: serde_json::Value = serde_json::from_slice(&ran).unwrap();
    let thread_id = thread["thread"]["id"].as_str().unwrap().to_owned();
    let thread_element = format!("thread-{thread_id}");
    wait_snapshot(server, &thread_element, home, data, socket);
    kg_ok(
        server,
        &["ui", "click", &thread_element],
        home,
        data,
        socket,
    );
    wait_snapshot(server, "thread-place", home, data, socket);
    thread_element
}

#[cfg(target_os = "macos")]
fn open_browser_page(server: &Server, home: &Path, data: &Path, socket: &Path, port: u16) {
    if !snapshot(server, home, data, socket).contains("right-tab-more") {
        kg_ok(
            server,
            &["ui", "click", "right-sidebar-toggle"],
            home,
            data,
            socket,
        );
    }
    wait_snapshot(server, "right-tab-more", home, data, socket);
    kg_ok(
        server,
        &["ui", "click", "right-tab-more"],
        home,
        data,
        socket,
    );
    wait_snapshot(server, "right-tab-add", home, data, socket);
    kg_ok(
        server,
        &["ui", "click", "right-tab-add"],
        home,
        data,
        socket,
    );
    wait_snapshot(server, "right-add-browser", home, data, socket);
    kg_ok(
        server,
        &["ui", "click", "right-add-browser"],
        home,
        data,
        socket,
    );
    wait_snapshot(
        server,
        "Type an address and press Enter.",
        home,
        data,
        socket,
    );
    kg_ok(
        server,
        &["ui", "type", &format!("http://127.0.0.1:{port}/")],
        home,
        data,
        socket,
    );
    kg_ok(server, &["ui", "key", "enter"], home, data, socket);
}

#[cfg(target_os = "macos")]
#[test]
fn offscreen_screenshot_draws_browser_page_pixels() {
    let dir = tempfile::tempdir().unwrap();
    private(dir.path());
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let _ = std::fs::remove_file(&socket);
    let log = dir.path().join("server.log");
    let home = data.parent().unwrap();
    let port = serve_pink_page();
    let mut server = Server::start(home, Some(&data), &socket, &log, "--offscreen");
    server.wait_until_listening();
    kg_ok(&server, &["status"], home, &data, &socket);
    kg_ok(&server, &["open"], home, &data, &socket);
    wait_snapshot(&server, "sidebar-new-thread", home, &data, &socket);
    start_terminal_thread(&server, home, &data, &socket, dir.path());
    open_browser_page(&server, home, &data, &socket, port);

    let shot = dir.path().join("page.png");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let output = kg(
            &[
                "kg".into(),
                "ui".into(),
                "screenshot".into(),
                shot.display().to_string(),
                "--json".into(),
            ],
            home,
            Some(&data),
            &socket,
        );
        let pixels = pink_pixels(&shot);
        if output.status.success() && pixels >= 200 {
            return;
        }
        assert!(
            Instant::now() <= deadline,
            "{}",
            server.failure(&format!(
                "the screenshot has {pixels} pink page pixels: {}",
                String::from_utf8_lossy(&output.stdout)
            ))
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}
