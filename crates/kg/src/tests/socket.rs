use kg_domain::{Op, OpError, OpResult, ThreadId, ThreadOp};

use crate::local_socket::Stream;
use crate::socket::{self, Client};

#[cfg(unix)]
fn open_until_listener(location: &std::ffi::OsStr) -> crate::local_socket::Listener {
    let started = std::time::Instant::now();
    loop {
        if let Some(listener) = socket::open(location).unwrap_or_else(|error| panic!("{error}")) {
            break listener;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "stale socket still answers"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn test_seq() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn test_dir(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("kg-{label}-{}-{}", std::process::id(), test_seq()))
}

fn test_name(label: &str) -> (tempfile::TempDir, std::ffi::OsString) {
    let dir = tempfile::Builder::new()
        .prefix(&format!("kg-{label}-"))
        .tempdir()
        .unwrap();
    #[cfg(unix)]
    let name = socket::name(&socket::location_in(dir.path()).unwrap())
        .unwrap()
        .to_os_string();
    #[cfg(windows)]
    let name = socket::name(&std::ffi::OsString::from(format!(
        "kg-{label}-{}-{}",
        std::process::id(),
        test_seq()
    )))
    .unwrap()
    .to_os_string();
    (dir, name)
}

#[cfg(unix)]
#[test]
fn socket_dir_is_private_and_stale_socket_is_replaced() {
    use std::os::unix::fs::PermissionsExt;

    // Not test_dir: a pid-keyed path can collide with a leftover kg.sock after
    // the OS recycles the pid, and bind then fails with EADDRINUSE.
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let sock = dir.path().join("kg.sock");
    drop(std::os::unix::net::UnixListener::bind(&sock).unwrap());
    let location = socket::location_in(dir.path()).unwrap();
    let name = socket::name(&location).unwrap();
    assert_eq!(
        std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(sock.exists(), "stale socket file is gone");
    // Closing the listener does not make connect fail at once. A live socket is left
    // alone; a dead one is removed only after connect fails.
    let listener = open_until_listener(&location);
    socket::serve(listener, |_, _, _| Ok(OpResult::Done));
    assert_eq!(
        std::fs::symlink_metadata(&sock)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600,
        "only this user may connect"
    );
    assert_eq!(
        Client::connect(name).unwrap().call(&Op::Sidebar),
        Ok(OpResult::Done)
    );
}

#[cfg(unix)]
#[test]
fn a_socket_folder_under_the_data_folder_must_be_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let run = data.join("run");
    std::fs::create_dir(&run).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _data = set_env("KG_DATA_DIR", data.as_os_str());
    let _socket = set_env("KG_SOCKET", run.join("kg.sock").as_os_str());

    let error = socket::open(run.join("kg.sock").as_os_str()).unwrap_err();

    assert!(error.to_string().contains("not private"), "{error}");
}

// A named socket outside the data folder gets the same privacy check: the folder check must
// not depend on the socket sitting under `KG_DATA_DIR`.
#[cfg(unix)]
#[test]
fn a_custom_socket_outside_the_data_folder_must_be_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    std::fs::create_dir(&run).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _data = set_env("KG_DATA_DIR", dir.path().join("elsewhere").as_os_str());
    let _socket = set_env("KG_SOCKET", run.join("kg.sock").as_os_str());

    let error = socket::open(run.join("kg.sock").as_os_str()).unwrap_err();
    assert!(error.to_string().contains("not private"), "{error}");

    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        socket::open(run.join("kg.sock").as_os_str())
            .unwrap()
            .is_some(),
        "a private folder still opens"
    );
}

// A link in place of the socket folder is refused before the mode is tightened.
#[cfg(unix)]
#[test]
fn a_linked_socket_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let error = socket::location_in(&link).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}

// A folder owned by someone else is refused instead of followed and tightened.
#[cfg(unix)]
#[test]
fn a_foreign_socket_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let foreign = dir.path().join("foreign");
    std::fs::create_dir(&foreign).unwrap();
    if chown_away(&foreign) {
        let error = socket::location_in(&foreign).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        let _ = chown_back(&foreign);
    }
}

// The connecting peer runs as this user: the credential the accept loop checks.
#[cfg(unix)]
#[test]
fn a_peer_from_this_user_passes_the_owner_check() {
    let (_dir, name) = test_name("peer-owner");
    let listener = socket::bind(&name).unwrap().unwrap();
    socket::serve(listener, |_, _, _| Ok(OpResult::Done));
    let path = std::path::PathBuf::from(&name);
    let runtime = kg_core::tokio_runtime();
    let peer = futures::executor::block_on(
        runtime.spawn(async move { tokio::net::UnixStream::connect(path).await }),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(peer.peer_cred().unwrap().uid(), socket::effective_uid());
    assert!(socket::peer_is_owner(&peer));
}

// The data folder is kagan's own and its mode is the data folder's job, so the
// default `<data folder>/kg.sock` must start whatever that folder's mode is, even through a link.
#[cfg(unix)]
#[test]
fn a_socket_beside_the_data_folder_is_not_refused_for_the_data_folder() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _socket = unset_env("KG_SOCKET");
    let _data = set_env("KG_DATA_DIR", data.as_os_str());
    let location = socket::location().unwrap_or_else(|error| panic!("{error}"));
    assert!(
        socket::open(&location)
            .unwrap_or_else(|error| panic!("{error}"))
            .is_some(),
        "the data folder's mode refused its own socket"
    );

    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let _linked = set_env("KG_DATA_DIR", link.as_os_str());
    let location = socket::location().unwrap_or_else(|error| panic!("{error}"));
    assert!(
        socket::open(&location)
            .unwrap_or_else(|error| panic!("{error}"))
            .is_some(),
        "a linked data folder refused its own socket"
    );
}

#[cfg(unix)]
#[test]
fn a_bare_socket_name_replaces_a_stale_socket() {
    use std::os::unix::fs::PermissionsExt;

    let _cwd = Cwd::stay();
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let _socket = set_env("KG_SOCKET", std::ffi::OsStr::new("kg.sock"));
    drop(std::os::unix::net::UnixListener::bind("kg.sock").unwrap());
    let location = socket::location().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(location, "kg.sock");
    let listener = open_until_listener(&location);
    socket::serve(listener, |_, _, _| Ok(OpResult::Done));
    assert_eq!(
        Client::connect(socket::name(&location).unwrap())
            .unwrap()
            .call(&Op::Sidebar),
        Ok(OpResult::Done)
    );
}

// A bare `KG_SOCKET=kg.sock` still answers to the working folder's privacy.
#[cfg(unix)]
#[test]
fn a_bare_socket_name_checks_the_working_folder() {
    use std::os::unix::fs::PermissionsExt;

    let _cwd = Cwd::stay();
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let _socket = set_env("KG_SOCKET", std::ffi::OsStr::new("kg.sock"));
    let error = socket::open(std::ffi::OsStr::new("kg.sock")).unwrap_err();
    assert!(error.to_string().contains("not private"), "{error}");

    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        socket::open(std::ffi::OsStr::new("kg.sock"))
            .unwrap()
            .is_some(),
        "a private folder still opens"
    );
}

#[test]
fn socket_round_trip() {
    let (_dir, name) = test_name("round-trip");
    let listener = socket::bind(&name).unwrap().unwrap();
    socket::serve(listener, |op, _, _| match op {
        Op::Sidebar => Ok(OpResult::Done),
        _ => Err(OpError::NotFound("thread thr_9 not found".into())),
    });
    let mut client = Client::connect(&name).unwrap();
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
    assert_eq!(
        client.call(&Op::Thread(ThreadOp::Get {
            id: ThreadId("thr_9".into())
        })),
        Err(OpError::NotFound("thread thr_9 not found".into()))
    );
    assert!(
        socket::bind(&name).unwrap().is_none(),
        "second instance bound"
    );
}

#[test]
fn a_client_that_leaves_closes_its_requester_while_the_op_waits() {
    use std::sync::mpsc;

    let (_dir, name) = test_name("requester-gone");
    let listener = socket::bind(&name).unwrap().unwrap();
    let (started, waiting) = mpsc::channel();
    let (ended, gone) = mpsc::channel();
    socket::serve(listener, move |_, requester, _| {
        started.send(requester.is_closed()).unwrap();
        ended.send(requester.recv_blocking().is_err()).unwrap();
        Ok(OpResult::Done)
    });
    let mut stream = Stream::connect(&name).unwrap();
    write_frame(
        &mut stream,
        &ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: None,
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        },
    );
    write_frame(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 1,
            op: Box::new(Op::Sidebar),
        },
    );
    let timeout = std::time::Duration::from_secs(5);
    assert!(
        !waiting.recv_timeout(timeout).unwrap(),
        "gone before leaving"
    );
    drop(stream);
    assert!(
        gone.recv_timeout(timeout).unwrap(),
        "the requester stayed open"
    );
}

#[cfg(unix)]
#[test]
fn connect_or_start_uses_the_socket_that_is_already_listening() {
    let dir = tempfile::tempdir().unwrap();
    let location = socket::location_in(dir.path()).unwrap();
    let name = socket::name(&location).unwrap();
    let listener = socket::bind(name).unwrap().unwrap();
    socket::serve(listener, |_, _, _| Ok(OpResult::Done));
    let _guard = socket_var(&location);
    let mut client = Client::connect_or_start(false).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
}

#[cfg(unix)]
#[test]
fn a_socket_that_appears_is_accepted_and_a_missed_deadline_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let location = socket::location_in(dir.path()).unwrap();
    let Err(missed) = socket::start::wait_for_socket(&location, std::time::Duration::ZERO) else {
        panic!("a missing socket answered");
    };
    assert!(missed.raw_os_error().is_some() || missed.kind() == std::io::ErrorKind::NotFound);

    let listen_at = location.clone();
    let ready = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        socket::bind(socket::name(&listen_at).unwrap())
            .unwrap()
            .unwrap()
    });
    let client = socket::start::wait_for_socket(&location, std::time::Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("{error}"));
    drop(client);
    drop(ready.join().unwrap());
}

#[cfg(unix)]
fn linked_bundle(root: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let app = root.join("kagan.app");
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::write(macos.join("kg"), "").unwrap();
    let link = root.join("kg");
    std::os::unix::fs::symlink(macos.join("kg"), &link).unwrap();
    (link, app)
}

#[expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
fn envs(
    command: &std::process::Command,
) -> std::collections::BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>> {
    command
        .get_envs()
        .map(|(key, value)| (key.to_os_string(), value.map(std::ffi::OsStr::to_os_string)))
        .collect()
}

// The window lives in the process the CLI starts. Started as a child of an agent's shell it keeps that
// shell's priority ceiling for life, so a bundle is started by launchd instead.
#[cfg(unix)]
#[test]
fn a_linked_kg_starts_its_bundle_outside_the_callers_shell() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (link, app) = linked_bundle(&root);

    let started = socket::start::headless(&link, true);
    assert_eq!(started.command().get_program(), "/usr/bin/open");
    let args: Vec<_> = started.command().get_args().collect();
    assert_eq!(
        args,
        [
            "-g".as_ref(),
            "-n".as_ref(),
            app.as_os_str(),
            "--args".as_ref(),
            "--safe-mode".as_ref(),
            "--headless".as_ref(),
        ]
    );

    let bare = root.join("bare-kg");
    std::fs::write(&bare, "").unwrap();
    let started = socket::start::headless(&bare, false);
    assert_eq!(started.command().get_program(), bare);
    assert_eq!(
        started.command().get_args().collect::<Vec<_>>(),
        ["--headless"]
    );
}

#[cfg(unix)]
#[test]
fn a_bundle_start_gets_absolute_data_and_socket_paths() {
    let _cwd = Cwd::stay();
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let _data = set_env("KG_DATA_DIR", std::ffi::OsStr::new("data"));
    let root = std::env::current_dir().unwrap();
    let (link, _app) = linked_bundle(&root);
    let start = socket::start::start_command(&link, std::ffi::OsStr::new("kg.sock"), false)
        .unwrap_or_else(|error| panic!("{error}"));
    let envs = envs(start.command());
    assert_eq!(
        envs.get(std::ffi::OsStr::new("KG_DATA_DIR"))
            .cloned()
            .flatten(),
        Some(root.join("data").into_os_string())
    );
    assert_eq!(
        envs.get(std::ffi::OsStr::new("KG_SOCKET"))
            .cloned()
            .flatten(),
        Some(root.join("kg.sock").into_os_string())
    );
}

#[test]
fn a_bare_start_keeps_the_socket_name_and_inherits_the_data_folder() {
    let _data = set_env("KG_DATA_DIR", std::ffi::OsStr::new("data"));
    let exe = std::env::current_exe().unwrap_or_else(|error| panic!("{error}"));
    let start = socket::start::start_command(&exe, std::ffi::OsStr::new("kagan-test"), false)
        .unwrap_or_else(|error| panic!("{error}"));
    let envs = envs(start.command());
    assert_eq!(
        envs.get(std::ffi::OsStr::new("KG_SOCKET"))
            .cloned()
            .flatten(),
        Some(std::ffi::OsString::from("kagan-test"))
    );
    assert!(
        !envs.contains_key(std::ffi::OsStr::new("KG_DATA_DIR")),
        "a bare start overrides KG_DATA_DIR instead of inheriting it"
    );
}

#[expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
#[cfg(unix)]
#[test]
fn a_failed_open_reports_its_stderr() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("open");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'the bundle cannot be opened' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = std::process::Command::new(&fake);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    let error = socket::start::wait_open(command).unwrap_err();
    assert_eq!(error.to_string(), "the bundle cannot be opened");
}

#[cfg(unix)]
#[test]
fn no_start_refuses_to_spawn_an_app() {
    let dir = tempfile::tempdir().unwrap();
    let location = socket::location_in(dir.path()).unwrap();
    let _socket = socket_var(&location);
    let _no_start = set_env("KG_NO_START", std::ffi::OsStr::new("1"));
    let started = std::time::Instant::now();
    let Err(error) = Client::connect_or_start(false) else {
        panic!("a missing app answered");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(error.to_string().contains("start it first"), "{error}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "the client waited for an app to start"
    );
    assert!(
        !std::path::Path::new(&location).exists(),
        "a socket appeared; an app was started"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

pub(crate) struct EnvVar {
    key: &'static str,
    previous: Option<std::ffi::OsString>,
}

thread_local! {
    static HELD: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

// Removes the thread, project and environment ids this shell passed in, so a test that did not
// set one with `set_env` parses the same inside a kagan thread as anywhere else.
pub(super) fn drop_inherited_ids() {
    for key in ["KG_THREAD_ID", "KG_PROJECT_ID", "KG_ENVIRONMENT_ID"] {
        if !HELD.with_borrow(|held| held.contains(&key)) {
            // SAFETY: nextest runs each test in its own process, so this test owns its variables.
            unsafe { std::env::remove_var(key) };
        }
    }
}

pub(super) fn set_env(key: &'static str, value: &std::ffi::OsStr) -> EnvVar {
    let previous = std::env::var_os(key);
    // SAFETY: nextest runs each test in its own process, so this test owns these
    // process-global variables while the guard is alive and restores them on drop.
    unsafe { std::env::set_var(key, value) };
    HELD.with_borrow_mut(|held| held.push(key));
    EnvVar { key, previous }
}

pub(crate) fn unset_env(key: &'static str) -> EnvVar {
    let previous = std::env::var_os(key);
    // SAFETY: nextest runs each test in its own process, so this test owns these
    // process-global variables while the guard is alive and restores them on drop.
    unsafe { std::env::remove_var(key) };
    EnvVar { key, previous }
}

impl Drop for EnvVar {
    fn drop(&mut self) {
        HELD.with_borrow_mut(|held| held.retain(|key| *key != self.key));
        // SAFETY: nextest runs each test in its own process, so nothing else reads this
        // variable while the guard restores it.
        unsafe {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }
}

#[test]
fn a_data_dir_without_a_socket_keeps_its_own_socket() {
    let data = test_dir("data-socket");
    let _data = set_env("KG_DATA_DIR", data.as_os_str());
    let _socket = unset_env("KG_SOCKET");
    let located = socket::location().unwrap_or_else(|error| panic!("{error}"));
    #[cfg(unix)]
    {
        assert_eq!(located, data.join("kg.sock").into_os_string());
        assert!(!data.exists());
    }
    #[cfg(windows)]
    {
        let text = located.to_string_lossy();
        assert_eq!(text.len(), "kagan-".len() + 64);
        assert!(text.starts_with("kagan-"));
        let user = std::env::var("USERNAME").unwrap_or_default();
        assert_ne!(located, std::ffi::OsString::from(format!("kagan-{user}")));
    }
}

#[test]
fn an_explicit_socket_wins_over_the_data_dir() {
    let data = test_dir("data-socket-explicit");
    let _data = set_env("KG_DATA_DIR", data.as_os_str());
    let chosen = if cfg!(unix) {
        std::ffi::OsString::from("/tmp/kagan-explicit.sock")
    } else {
        std::ffi::OsString::from("kagan-explicit")
    };
    let _socket = set_env("KG_SOCKET", &chosen);
    let located = socket::location().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(located, chosen);
    #[cfg(unix)]
    assert!(!data.join("kg.sock").exists());
}

#[cfg(unix)]
#[test]
fn a_data_dir_path_that_does_not_fit_uses_a_short_socket() {
    let first = std::path::PathBuf::from(format!("/tmp/{}", "a".repeat(180)));
    let second = std::path::PathBuf::from(format!("/tmp/{}", "b".repeat(180)));
    assert!(first.join("kg.sock").as_os_str().len() > 103);

    let _data = set_env("KG_DATA_DIR", first.as_os_str());
    let _socket = unset_env("KG_SOCKET");
    let located = socket::location().unwrap_or_else(|error| panic!("{error}"));
    let path = std::path::PathBuf::from(&located);
    let text = located.to_string_lossy();
    assert!(text.starts_with("/tmp/kagan-"), "{text}");
    assert!(path.ends_with("kg.sock"));
    assert!(path.as_os_str().len() <= 103);
    assert_ne!(path, first.join("kg.sock"));
    assert!(!text.contains("Application Support"));

    let _other_data = set_env("KG_DATA_DIR", second.as_os_str());
    let other = socket::location().unwrap_or_else(|error| panic!("{error}"));
    assert_ne!(other, located);

    let _ = std::fs::remove_dir_all(path.parent().expect("short socket has a directory"));
    let _ = std::fs::remove_dir_all(
        std::path::Path::new(&other)
            .parent()
            .expect("short socket has a directory"),
    );
}

#[cfg(unix)]
struct Cwd(std::path::PathBuf);

#[cfg(unix)]
impl Cwd {
    fn stay() -> Self {
        Self(std::env::current_dir().unwrap_or_else(|error| panic!("{error}")))
    }
}

#[cfg(unix)]
impl Drop for Cwd {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

#[cfg(unix)]
fn long_data(label: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!(
        "/tmp/{label}-{}-{}",
        std::process::id(),
        "d".repeat(160)
    ))
}

#[cfg(unix)]
fn fallback_socket(label: &str) -> (EnvVar, EnvVar, std::path::PathBuf) {
    let data = long_data(label);
    let data_var = set_env("KG_DATA_DIR", data.as_os_str());
    let socket_var = unset_env("KG_SOCKET");
    let located =
        std::path::PathBuf::from(socket::location().unwrap_or_else(|error| panic!("{error}")));
    (data_var, socket_var, located)
}

#[cfg(unix)]
#[test]
fn a_relative_data_dir_stays_absolute_from_another_folder() {
    let _cwd = Cwd::stay();
    let root = test_dir("rel-root");
    let elsewhere = test_dir("rel-else");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::env::set_current_dir(&root).unwrap();
    let _data = set_env("KG_DATA_DIR", std::ffi::OsStr::new("data"));
    let _socket = unset_env("KG_SOCKET");
    let located = socket::location().unwrap_or_else(|error| panic!("{error}"));
    let path = std::path::PathBuf::from(&located);
    let expected = std::env::current_dir()
        .unwrap_or_else(|error| panic!("{error}"))
        .join("data/kg.sock");
    assert!(path.is_absolute(), "{path:?}");
    assert_eq!(path, expected);

    let listener = socket::open(&located)
        .unwrap_or_else(|error| panic!("{error}"))
        .unwrap_or_else(|| panic!("socket was already open"));
    socket::serve(listener, |_, _, _| Ok(OpResult::Done));
    std::env::set_current_dir(&elsewhere).unwrap();
    let mut client = Client::connect(socket::name(&located).unwrap()).unwrap();
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
    let _ = std::fs::remove_dir_all(root.join("data"));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&elsewhere);
}

#[cfg(unix)]
#[test]
fn a_regular_file_at_the_socket_is_left_in_place() {
    let data = test_dir("plain-sock");
    std::fs::create_dir_all(&data).unwrap();
    let sock = data.join("kg.sock");
    std::fs::write(&sock, b"notes").unwrap();
    let error = socket::open(sock.as_os_str()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&sock).unwrap(), b"notes");
    let _ = std::fs::remove_dir_all(&data);
}

#[cfg(unix)]
#[test]
fn an_untrusted_fallback_directory_is_refused() {
    use std::os::unix::fs::PermissionsExt;

    let (_data, _socket, located) = fallback_socket("writable");
    let dir = located.parent().expect("fallback folder").to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&located).unwrap();
    listener.set_nonblocking(true).unwrap();
    let error = socket::before_connect(located.as_os_str()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    let started = std::time::Instant::now();
    let Err(error) = Client::connect_or_start(false) else {
        panic!("connected through an untrusted folder");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "connect_or_start waited on a refused socket"
    );
    match listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        other => panic!("a client connected to the planted socket: {other:?}"),
    }
    assert_eq!(
        std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o777
    );

    let (_data, _socket, linked) = fallback_socket("linked");
    let link = linked.parent().expect("fallback folder").to_path_buf();
    let real = test_dir("fallback-target");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let error = socket::before_connect(linked.as_os_str()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(!real.join("kg.sock").exists());

    let (_data, _socket, foreign) = fallback_socket("foreign");
    let owned = foreign.parent().expect("fallback folder").to_path_buf();
    std::fs::create_dir_all(&owned).unwrap();
    std::fs::set_permissions(&owned, std::fs::Permissions::from_mode(0o700)).unwrap();
    if chown_away(&owned) {
        let error = socket::before_connect(foreign.as_os_str()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        let _ = chown_back(&owned);
    }

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_dir_all(&real);
    let _ = std::fs::remove_dir_all(&owned);
}

#[cfg(unix)]
#[test]
fn wait_for_socket_stops_at_once_on_a_refused_socket() {
    use std::os::unix::fs::PermissionsExt;

    let (_data, _socket, located) = fallback_socket("wait-refused");
    let dir = located.parent().expect("fallback folder").to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    let started = std::time::Instant::now();
    let Err(error) =
        socket::start::wait_for_socket(located.as_os_str(), std::time::Duration::from_secs(10))
    else {
        panic!("a refused socket answered");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "wait_for_socket kept retrying a refused socket"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn chown_away(dir: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let mut bytes = dir.as_os_str().as_bytes().to_vec();
    bytes.push(0);
    // SAFETY: `bytes` is a NUL-terminated path owned by `dir`, and lchown only reads it.
    unsafe { libc::lchown(bytes.as_ptr().cast(), 65_534, libc::gid_t::MAX) == 0 }
}

#[cfg(unix)]
fn chown_back(dir: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let mut bytes = dir.as_os_str().as_bytes().to_vec();
    bytes.push(0);
    // SAFETY: `bytes` is a NUL-terminated path owned by `dir`, and lchown only reads it.
    unsafe { libc::lchown(bytes.as_ptr().cast(), libc::geteuid(), libc::getegid()) == 0 }
}

#[cfg(unix)]
struct SocketVar(Option<std::ffi::OsString>);

#[cfg(unix)]
fn socket_var(location: &std::ffi::OsStr) -> SocketVar {
    let previous = std::env::var_os("KG_SOCKET");
    // SAFETY: nextest runs each test in its own process, so this test owns the variable while
    // the guard is alive and restores it on drop.
    unsafe { std::env::set_var("KG_SOCKET", location) };
    SocketVar(previous)
}

#[cfg(unix)]
impl Drop for SocketVar {
    fn drop(&mut self) {
        // SAFETY: nextest runs each test in its own process, so nothing else reads this
        // variable while the guard restores it.
        unsafe {
            match self.0.take() {
                Some(value) => std::env::set_var("KG_SOCKET", value),
                None => std::env::remove_var("KG_SOCKET"),
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn a_turn_hook_never_starts_an_app_and_never_fails() {
    let dir = tempfile::tempdir().unwrap();
    let location = socket::location_in(dir.path()).unwrap();
    let _socket = socket_var(&location);
    let started = std::time::Instant::now();
    let op = kg_domain::Op::Thread(kg_domain::ThreadOp::Turn(kg_domain::TurnOp::Start {
        id: kg_domain::ThreadId("thr_hook".into()),
    }));
    crate::cli::run_with_host(op, false, false, None, None)
        .expect("a turn hook must not fail the agent's turn");
    assert!(
        !std::path::Path::new(&location).exists(),
        "a turn hook started an app"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
}

#[cfg(unix)]
#[test]
fn a_socket_path_over_the_limit_says_to_set_a_shorter_one() {
    let long = std::path::PathBuf::from(format!("/tmp/{}/kg.sock", "a".repeat(200)));
    let error = socket::name(long.as_os_str()).expect_err("the path is too long");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(
        error
            .to_string()
            .contains("set KG_SOCKET to a shorter path")
    );
}

#[test]
fn a_request_line_over_the_cap_is_refused_and_the_connection_closes() {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::sync::{Arc, mpsc};

    const CAP: usize = 16 << 20;
    let (_dir, name) = test_name("long-line");
    let listener = socket::bind(&name).unwrap().unwrap();
    socket::serve(listener, |_, _, _| Ok(OpResult::Done));
    let stream = Arc::new(Stream::connect(&name).unwrap());
    let writing = Arc::clone(&stream);
    std::thread::spawn(move || {
        // Past the frame cap plus its newline, with no newline: the server must read all of it.
        let _ = (&*writing).write_all(&vec![b'x'; CAP + 3]);
    });
    let (sent, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(&*stream);
        let mut line = String::new();
        let first = reader.read_line(&mut line).map(|_| line);
        let mut rest = String::new();
        let after = reader.read_line(&mut rest);
        let _ = sent.send((first, after));
    });
    let (first, after) = answer
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the server never answered the long line");
    let reply: serde_json::Value = serde_json::from_str(&first.unwrap()).unwrap();
    assert_eq!(reply["error"]["kind"], "invalid", "{reply}");
    assert!(
        matches!(after, Ok(0))
            || matches!(
                after,
                Err(ref err) if err.kind() == std::io::ErrorKind::ConnectionReset
            ),
        "the connection stayed open: {after:?}"
    );
}

#[test]
fn a_multi_line_question_keeps_words_apart() {
    let (_dir, name) = test_name("multiline");
    let listener = socket::bind(&name).unwrap().unwrap();
    socket::serve(listener, |_, _, waiting| {
        waiting("Approve deleting this file?\nrm\t-rf build");
        Ok(OpResult::Done)
    });
    let mut client = Client::connect(&name).unwrap();
    let mut notices = Vec::new();
    assert_eq!(
        client.call_to(&Op::Sidebar, &mut notices),
        Ok(OpResult::Done)
    );
    let text = String::from_utf8(notices).unwrap();
    assert_eq!(
        text,
        "kg: waiting for the person to answer in kagan: Approve deleting this file? rm -rf build\n\
         kg: the person answered in kagan.\n"
    );
}

#[test]
fn a_question_is_announced_then_the_reply_says_how_it_ended() {
    let (_dir, name) = test_name("waiting");
    let listener = socket::bind(&name).unwrap().unwrap();
    socket::serve(listener, |op, _, waiting| {
        waiting("Delete the automation \u{1b}[31m“Morning”?\u{7}");
        match op {
            Op::Sidebar => Ok(OpResult::Done),
            _ => Err(OpError::Invalid("declined: Delete the automation".into())),
        }
    });
    let mut client = Client::connect(&name).unwrap();
    let mut notices = Vec::new();
    let approved = client.call_to(&Op::Sidebar, &mut notices);
    assert_eq!(approved, Ok(OpResult::Done));
    let text = String::from_utf8(notices).unwrap();
    assert_eq!(
        text,
        "kg: waiting for the person to answer in kagan: Delete the automation [31m“Morning”?\n\
         kg: the person answered in kagan.\n"
    );

    let mut refused_notices = Vec::new();
    let refused = client.call_to(
        &Op::Thread(ThreadOp::Get {
            id: ThreadId("thr_9".into()),
        }),
        &mut refused_notices,
    );
    assert_eq!(
        refused,
        Err(OpError::Invalid("declined: Delete the automation".into()))
    );
    assert!(
        String::from_utf8(refused_notices)
            .unwrap()
            .contains("waiting for the person"),
        "the question is still announced"
    );
}

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader as TestReader, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use kg_core::{CoreEvent, CoreEventBus, CoreEventSubscription, WorkspaceSnapshot};
use kg_domain::{Event, EventKind, PendingInteraction, PendingInteractionId, ProjectId, Timestamp};
use kg_protocol::{
    AnswerTarget, Capabilities, ClientFrame, ClientHello, ClientRole, FrameResult, GridSnapshot,
    HostEvent, HostFrame, NoiseStream, PROTOCOL_VERSION, ServerHello, SigningKeypair, Topic,
    VerifyingPubkey, encode_line,
};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use kg_protocol::{
    FrameReader, MAX_FRAME_BYTES, NoiseHandshake, read_handshake_frame, write_handshake_frame,
};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::socket::v1::transport::Transport;
use crate::socket::v1::{Host, HostSnapshot};
use crate::socket::{
    host_listener::{bind_loopback, serve_loopback},
    host_token::HostToken,
    identity::HostIdentity,
};

pub(crate) fn empty_snapshot(generation: u64) -> Arc<WorkspaceSnapshot> {
    Arc::new(WorkspaceSnapshot {
        generation,
        projects: Vec::new(),
        environments: Vec::new(),
        threads: Vec::new(),
        sections: Vec::new(),
        saved_programs: Vec::new(),
    })
}

pub(crate) fn empty_host_snapshot() -> HostSnapshot {
    HostSnapshot {
        workspace: empty_snapshot(0),
        sections: Vec::new(),
        saved_programs: Vec::new(),
        thread_runtimes: std::collections::BTreeMap::new(),
        queued: std::collections::BTreeMap::new(),
        pending_interactions: Vec::new(),
        standalone_approvals: Vec::new(),
    }
}

struct TestHost {
    bus: CoreEventBus,
    snapshot: Mutex<Arc<WorkspaceSnapshot>>,
    pending: Mutex<Vec<PendingInteraction>>,
    calls: AtomicUsize,
    entered: Mutex<Option<mpsc::Sender<()>>>,
    release: Mutex<Option<mpsc::Sender<()>>>,
    release_rx: Mutex<Option<mpsc::Receiver<()>>>,
}

impl TestHost {
    fn new(generation: u64) -> Self {
        Self {
            bus: CoreEventBus::new(16),
            snapshot: Mutex::new(empty_snapshot(generation)),
            pending: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
            entered: Mutex::new(None),
            release: Mutex::new(None),
            release_rx: Mutex::new(None),
        }
    }

    fn gate(&self) -> mpsc::Receiver<()> {
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        *kg_process::lock(&self.entered) = Some(entered);
        *kg_process::lock(&self.release) = Some(release);
        *kg_process::lock(&self.release_rx) = Some(wait_release);
        wait_entered
    }

    fn release(&self) {
        if let Some(release) = kg_process::lock(&self.release).take() {
            let _ = release.send(());
        }
    }
}

impl Host for TestHost {
    fn hello(&self) -> ServerHello {
        ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: "test-host".into(),
            version: "test-version".into(),
            capabilities: vec!["dispatch".into(), "subscribe".into()],
            scope: None,
        }
    }

    fn snapshot(&self) -> Result<HostSnapshot, OpError> {
        Ok(HostSnapshot {
            workspace: Arc::clone(&*kg_process::lock(&self.snapshot)),
            sections: Vec::new(),
            saved_programs: Vec::new(),
            thread_runtimes: std::collections::BTreeMap::new(),
            queued: std::collections::BTreeMap::new(),
            pending_interactions: kg_process::lock(&self.pending).clone(),
            standalone_approvals: Vec::new(),
        })
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        Ok(self.bus.subscribe())
    }

    fn dispatch(
        &self,
        _op: Op,
        _gone: &async_channel::Receiver<()>,
        _waiting: &mut dyn FnMut(&str),
        _remote: bool,
    ) -> Result<OpResult, OpError> {
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if call == 0 {
            if let Some(entered) = kg_process::lock(&self.entered).take() {
                let _ = entered.send(());
            }
            if let Some(release) = kg_process::lock(&self.release_rx).take() {
                let _ = release.recv_timeout(Duration::from_secs(5));
            }
        }
        Ok(OpResult::Done)
    }

    fn grid(&self, _thread_id: &ThreadId) -> Option<GridSnapshot> {
        Some(GridSnapshot::default())
    }
}

struct WaitingHost {
    asked: Mutex<Option<mpsc::Sender<()>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl WaitingHost {
    fn new() -> (Arc<Self>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (asked, asked_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        (
            Arc::new(Self {
                asked: Mutex::new(Some(asked)),
                release: Mutex::new(Some(release_rx)),
            }),
            asked_rx,
            release,
        )
    }
}

impl Host for WaitingHost {
    fn hello(&self) -> ServerHello {
        ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: "test-host".into(),
            version: "test-version".into(),
            capabilities: Vec::new(),
            scope: None,
        }
    }

    fn snapshot(&self) -> Result<HostSnapshot, OpError> {
        Ok(empty_host_snapshot())
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        Ok(CoreEventBus::new(1).subscribe())
    }

    fn dispatch(
        &self,
        _op: Op,
        _gone: &async_channel::Receiver<()>,
        waiting: &mut dyn FnMut(&str),
        _remote: bool,
    ) -> Result<OpResult, OpError> {
        waiting("Approve deleting the build folder?");
        if let Some(asked) = kg_process::lock(&self.asked).take() {
            let _ = asked.send(());
        }
        if let Some(release) = kg_process::lock(&self.release).take() {
            let _ = release.recv_timeout(Duration::from_secs(5));
        }
        Ok(OpResult::Done)
    }

    fn grid(&self, _thread_id: &ThreadId) -> Option<GridSnapshot> {
        None
    }
}

fn write_frame(writer: &mut impl Write, frame: &impl serde::Serialize) {
    let mut line = encode_line(frame).unwrap();
    line.push('\n');
    writer.write_all(line.as_bytes()).unwrap();
}

fn read_raw(reader: &mut impl BufRead) -> String {
    let mut line = String::new();
    let read = reader.read_line(&mut line).unwrap();
    assert!(read > 0, "connection closed");
    line
}

fn read_host_frame(reader: &mut impl BufRead) -> HostFrame {
    let line = read_raw(reader);
    kg_protocol::decode_line(&line).unwrap_or_else(|error| panic!("bad frame {line:?}: {error}"))
}

fn read_hello(reader: &mut impl BufRead) -> ServerHello {
    let line = read_raw(reader);
    kg_protocol::decode_line(&line).unwrap_or_else(|error| panic!("bad hello {line:?}: {error}"))
}

fn sample_thread_event() -> Event {
    Event {
        thread_id: ThreadId("t1".into()),
        seq: 3,
        at: Timestamp(5),
        kind: EventKind::Created,
    }
}

struct V1Client {
    reader: TestReader<Stream>,
    writer: Stream,
}

impl V1Client {
    fn open(name: &std::ffi::OsStr, role: ClientRole) -> (Self, ServerHello) {
        let writer = Stream::connect(name).unwrap();
        let reader = writer.try_clone().unwrap();
        let mut client = Self {
            reader: TestReader::new(reader),
            writer,
        };
        let hello = client.hello(role, None);
        (client, hello)
    }

    fn hello(&mut self, role: ClientRole, token: Option<String>) -> ServerHello {
        write_frame(
            &mut self.writer,
            &ClientHello {
                protocol: PROTOCOL_VERSION,
                role,
                token,
                client: "kg-test".into(),
                capabilities: Capabilities::default(),
            },
        );
        read_hello(&mut self.reader)
    }

    fn send(&mut self, frame: &ClientFrame) {
        write_frame(&mut self.writer, frame);
    }

    fn frame(&mut self) -> HostFrame {
        read_host_frame(&mut self.reader)
    }
}

fn v1_server(label: &str, host: Arc<dyn Host>) -> (tempfile::TempDir, std::ffi::OsString) {
    let (dir, name) = test_name(label);
    let listener = socket::bind(&name).unwrap().unwrap();
    socket::serve_host(listener, host);
    (dir, name)
}

#[test]
fn a_raw_op_without_hello_is_refused_and_the_connection_closes() {
    let (_dir, name) = v1_server("raw-op", Arc::new(TestHost::new(7)));
    let mut stream = Stream::connect(&name).unwrap();
    let mut line = serde_json::to_string(&Op::Sidebar).unwrap();
    line.push('\n');
    stream.write_all(line.as_bytes()).unwrap();
    let mut reader = TestReader::new(stream);
    let reply: serde_json::Value = serde_json::from_str(&read_raw(&mut reader)).unwrap();
    assert_eq!(reply["error"]["kind"], "invalid", "{reply}");
    assert_eq!(reader.read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn v1_listener_serves_cli_client_and_session() {
    let (_dir, name) = v1_server("v1-handshake", Arc::new(TestHost::new(7)));
    let mut cli = Client::connect(&name).unwrap();
    assert_eq!(cli.call(&Op::Sidebar), Ok(OpResult::Done));
    let (mut client, hello) = V1Client::open(&name, ClientRole::Cli);
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    assert_eq!(hello.host_id, "test-host");
    assert_eq!(hello.version, "test-version");
    assert_eq!(hello.capabilities, vec!["dispatch", "subscribe"]);
    client.send(&ClientFrame::Dispatch {
        id: 1,
        op: Box::new(Op::Sidebar),
    });
    let HostFrame::Reply { id, result } = client.frame() else {
        panic!("expected a reply");
    };
    assert_eq!(id, 1);
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert_eq!(result, Ok(Box::new(OpResult::Done)));
}

#[test]
fn v1_subscribe_sends_snapshot_and_filtered_events() {
    let host = Arc::new(TestHost::new(7));
    let (_dir, name) = v1_server("v1-subscribe", host.clone());
    let (mut client, _) = V1Client::open(&name, ClientRole::Cli);
    assert!(
        host.bus.has_subscribers(),
        "the host subscribed before sending hello"
    );
    let thread_id = ThreadId("t1".into());
    client.send(&ClientFrame::Subscribe {
        topics: vec![
            Topic::Workspace,
            Topic::ThreadEvents {
                thread_id: thread_id.clone(),
            },
            Topic::TerminalScreen {
                thread_id: thread_id.clone(),
            },
        ],
        since_seq: None,
    });
    let HostFrame::Snapshot { generation, .. } = client.frame() else {
        panic!("expected a snapshot");
    };
    assert_eq!(generation, 7);

    let event = sample_thread_event();
    assert!(host.bus.publish(CoreEvent::ThreadEvent {
        project_id: ProjectId("p1".into()),
        event: Box::new(event.clone()),
    }));
    let HostFrame::Event(HostEvent::ThreadEvent {
        thread_id: seen_thread,
        event: seen_event,
    }) = client.frame()
    else {
        panic!("expected a thread event");
    };
    assert_eq!(seen_thread, thread_id);
    assert_eq!(*seen_event, event);

    assert!(host.bus.publish(CoreEvent::ScreenDirty {
        thread_id: thread_id.clone(),
        extra: None,
    }));
    assert!(host.bus.publish(CoreEvent::ScreenDirty {
        thread_id: thread_id.clone(),
        extra: Some(1),
    }));
    for _ in 0..2 {
        let HostFrame::Event(HostEvent::ScreenDirty {
            thread_id: dirty, ..
        }) = client.frame()
        else {
            panic!("expected a screen dirty event");
        };
        assert_eq!(dirty, thread_id);
    }
    let mut next = event;
    next.seq += 1;
    assert!(host.bus.publish(CoreEvent::ThreadEvent {
        project_id: ProjectId("p1".into()),
        event: Box::new(next),
    }));
    let HostFrame::Event(HostEvent::ThreadEvent { .. }) = client.frame() else {
        panic!("expected a thread event");
    };
}

#[test]
fn v1_subscribe_caps_topics_per_session() {
    let (_dir, name) = v1_server("v1-topic-cap", Arc::new(TestHost::new(7)));
    let (mut client, _) = V1Client::open(&name, ClientRole::Cli);
    let topics = (0..1024)
        .map(|index| Topic::TerminalScreen {
            thread_id: ThreadId(format!("t{index}")),
        })
        .collect();
    client.send(&ClientFrame::Subscribe {
        topics,
        since_seq: None,
    });
    client.send(&ClientFrame::Ping { seq: 1 });
    assert_eq!(client.frame(), HostFrame::Pong { seq: 1 });
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Workspace],
        since_seq: None,
    });
    let mut line = String::new();
    assert_eq!(
        client.reader.read_line(&mut line).unwrap(),
        0,
        "the host kept a session past the topic cap open"
    );
}

#[test]
fn v1_multiplexes_dispatch_replies_by_id() {
    let host = Arc::new(TestHost::new(7));
    let entered = host.gate();
    let (_dir, name) = v1_server("v1-multiplex", host.clone());
    let (mut client, _) = V1Client::open(&name, ClientRole::Cli);
    client.send(&ClientFrame::Dispatch {
        id: 1,
        op: Box::new(Op::Sidebar),
    });
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    client.send(&ClientFrame::Dispatch {
        id: 2,
        op: Box::new(Op::Sidebar),
    });
    let HostFrame::Reply { id: first, .. } = client.frame() else {
        panic!("expected the unblocked reply first");
    };
    assert_eq!(first, 2);
    host.release();
    let HostFrame::Reply { id: second, .. } = client.frame() else {
        panic!("expected the blocked reply");
    };
    assert_eq!(second, 1);
}

fn attempt_ui_approval(writer: &mut impl Write, reader: &mut impl BufRead, token: Option<String>) {
    let mut bytes = Vec::new();
    for line in [
        encode_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token,
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap(),
        encode_line(&ClientFrame::PersonAnswer {
            id: 11,
            target: AnswerTarget::Thread {
                thread_id: ThreadId("t1".into()),
                interaction_id: PendingInteractionId("i1".into()),
            },
            option_id: "approve".into(),
            fields: BTreeMap::new(),
            receipt: None,
        })
        .unwrap(),
    ] {
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
    }
    writer.write_all(&bytes).unwrap();
    let line = read_raw(reader);
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["error"]["kind"], "invalid", "{value}");
    assert_eq!(reader.read_line(&mut String::new()).unwrap(), 0);
}

fn wait_for_approval(client: &mut V1Client, asked: &mpsc::Receiver<()>, id: u64) {
    client.send(&ClientFrame::Dispatch {
        id,
        op: Box::new(Op::Sidebar),
    });
    let HostFrame::Waiting { id: seen, .. } = client.frame() else {
        panic!("expected a waiting question");
    };
    assert_eq!(seen, id);
    asked.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn v1_refuses_a_ui_hello_and_leaves_a_waiting_approval_unanswered() {
    let (host, asked, release) = WaitingHost::new();
    let (_dir, name) = v1_server("v1-ui-hello", host);
    let (mut cli, _) = V1Client::open(&name, ClientRole::Cli);
    wait_for_approval(&mut cli, &asked, 1);

    let stream = Stream::connect(&name).unwrap();
    let mut reader = TestReader::new(&stream);
    let mut writer = &stream;
    attempt_ui_approval(&mut writer, &mut reader, None);

    let (frames, waiting) = mpsc::channel();
    let reader_thread = std::thread::spawn(move || {
        let _ = frames.send(cli.frame());
    });
    assert!(
        waiting.recv_timeout(Duration::from_millis(200)).is_err(),
        "the waiting approval was answered"
    );
    let _ = release.send(());
    assert_eq!(
        waiting.recv_timeout(Duration::from_secs(5)).unwrap(),
        HostFrame::Reply {
            id: 1,
            result: FrameResult::Ok(Box::new(OpResult::Done)),
        }
    );
    reader_thread.join().unwrap();
}

#[test]
fn loopback_refuses_a_ui_hello_with_a_valid_token_and_leaves_a_waiting_approval_unanswered() {
    let (host, asked, release) = WaitingHost::new();
    let host: Arc<dyn Host> = host;
    let (dir, token, addr, host_key) = loopback_server(host);
    let _data = set_env("KG_DATA_DIR", dir.path().as_os_str());
    let _token = set_env("KG_HOST_TOKEN", std::ffi::OsStr::new(&token));
    let mut client = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())).unwrap();
    let (done, finished) = mpsc::channel();
    let cli_thread = std::thread::spawn(move || {
        let result = client.call(&Op::Sidebar);
        let _ = done.send(result);
    });
    asked.recv_timeout(Duration::from_secs(5)).unwrap();

    let stream = TcpStream::connect(addr).unwrap();
    let key = SigningKeypair::generate();
    let mut stream = NoiseStream::connect_ik(stream, &key, &host_key).unwrap();
    stream
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token: Some(token),
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["error"]["kind"], "invalid", "{value}");
    assert_eq!(stream.read_frame_line().unwrap(), None);

    assert!(
        finished.recv_timeout(Duration::from_millis(200)).is_err(),
        "the waiting approval was answered"
    );
    let _ = release.send(());
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(OpResult::Done)
    );
    cli_thread.join().unwrap();
}

#[test]
fn v1_refuses_answers_from_a_cli_session() {
    let (host, asked, release) = WaitingHost::new();
    let (_dir, name) = v1_server("v1-cli-answer", host.clone());
    let (mut cli, _) = V1Client::open(&name, ClientRole::Cli);
    wait_for_approval(&mut cli, &asked, 1);

    cli.send(&ClientFrame::PersonAnswer {
        id: 2,
        target: AnswerTarget::Thread {
            thread_id: ThreadId("t1".into()),
            interaction_id: PendingInteractionId("i1".into()),
        },
        option_id: "approve".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    let HostFrame::Reply { id, result } = cli.frame() else {
        panic!("expected a rejection");
    };
    assert_eq!(id, 2);
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(matches!(result, Err(OpError::Invalid(_))));
    cli.send(&ClientFrame::Grid {
        id: 3,
        thread_id: ThreadId("t1".into()),
        terminal: None,
    });
    let HostFrame::Grid { id, grid } = cli.frame() else {
        panic!("expected a grid");
    };
    assert_eq!(id, 3);
    assert!(grid.is_none());

    let _ = release.send(());
    let HostFrame::Reply { id, result } = cli.frame() else {
        panic!("expected the waiting reply");
    };
    assert_eq!(id, 1);
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert_eq!(result, Ok(Box::new(OpResult::Done)));
}

#[test]
fn v1_grid_is_supported_for_cli() {
    let host = Arc::new(TestHost::new(7));
    let (_dir, name) = v1_server("v1-grid", host);
    let (mut cli, _) = V1Client::open(&name, ClientRole::Cli);
    cli.send(&ClientFrame::Grid {
        id: 4,
        thread_id: ThreadId("t1".into()),
        terminal: None,
    });
    let HostFrame::Grid { id, grid } = cli.frame() else {
        panic!("expected a grid");
    };
    assert_eq!(id, 4);
    assert_eq!(grid, Some(GridSnapshot::default()));
}

#[test]
fn host_token_is_private_and_matches_in_constant_time() {
    let dir = tempfile::tempdir().unwrap();
    let token = HostToken::load_or_create(dir.path()).unwrap();
    let path = dir.path().join("host.token");
    let stored = std::fs::read_to_string(&path).unwrap();
    let text = stored.trim();
    assert_eq!(text.len(), 64);
    assert!(text.bytes().all(|byte| byte.is_ascii_hexdigit()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let again = HostToken::load_or_create(dir.path()).unwrap();
    assert_eq!(again, token);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(token.matches(Some(text)));
    assert!(!token.matches(None));
    assert!(!token.matches(Some("short")));
    assert!(!token.matches(Some(&format!("{text}extra"))));
    let mut first = text.to_owned();
    let original = first.remove(0);
    first.insert(0, if original == '0' { '1' } else { '0' });
    assert!(!token.matches(Some(&first)));
    let mut last = text.to_owned();
    let original = last.pop().unwrap();
    last.push(if original == '0' { '1' } else { '0' });
    assert!(!token.matches(Some(&last)));
    assert_eq!(format!("{token:?}"), "HostToken([redacted])");
}

#[cfg(unix)]
#[test]
fn host_token_symlink_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let target = other.path().join("token");
    std::fs::write(&target, "a".repeat(64)).unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("host.token")).unwrap();
    let error = HostToken::load_or_create(dir.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "a".repeat(64));
}

#[test]
fn loopback_listener_binds_127_0_0_1_and_checks_the_token() {
    let dir = tempfile::tempdir().unwrap();
    HostToken::load_or_create(dir.path()).unwrap();
    let stored = std::fs::read_to_string(dir.path().join("host.token")).unwrap();
    let good = stored.trim().to_owned();
    let listener = bind_loopback(0).unwrap();
    let addr = listener.local_addr().unwrap();
    assert_eq!(addr.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_ne!(addr.port(), 0);
    let host: Arc<dyn Host> = Arc::new(TestHost::new(7));
    serve_loopback(listener, Arc::clone(&host), dir.path().to_path_buf());
    let host_key = HostIdentity::load_or_create(dir.path())
        .unwrap()
        .verifying_key();

    let key = SigningKeypair::generate();
    let refused = TcpStream::connect(addr).unwrap();
    let mut refused = NoiseStream::connect_ik(refused, &key, &host_key).unwrap();
    refused
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: Some("0".repeat(64)),
            client: "tcp-wrong".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    let line = refused.read_frame_line().unwrap().unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["error"]["kind"], "invalid", "{value}");
    assert_eq!(refused.read_frame_line().unwrap(), None);

    let accepted = TcpStream::connect(addr).unwrap();
    let mut accepted = NoiseStream::connect_ik(accepted, &key, &host_key).unwrap();
    accepted
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: Some(good),
            client: "tcp-good".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    let hello: ServerHello =
        kg_protocol::decode_line(&accepted.read_frame_line().unwrap().unwrap()).unwrap();
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    accepted
        .write_frame_line(&ClientFrame::Dispatch {
            id: 9,
            op: Box::new(Op::Sidebar),
        })
        .unwrap();
    let HostFrame::Reply { id, .. } =
        kg_protocol::decode_line(&accepted.read_frame_line().unwrap().unwrap()).unwrap()
    else {
        panic!("expected a reply over loopback");
    };
    assert_eq!(id, 9);
}

#[test]
fn host_token_load_requires_an_existing_token() {
    let dir = tempfile::tempdir().unwrap();
    let error = HostToken::load(dir.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn host_token_rotate_replaces_atomically_and_keeps_private_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let first = HostToken::load_or_create(dir.path()).unwrap();
    let second = HostToken::rotate(dir.path()).unwrap();
    assert_ne!(first.as_str(), second.as_str());
    assert_eq!(second.as_str().len(), 64);
    assert!(second.as_str().bytes().all(|byte| byte.is_ascii_hexdigit()));
    let stored = std::fs::read_to_string(dir.path().join("host.token")).unwrap();
    assert_eq!(stored.trim(), second.as_str());
    assert_eq!(HostToken::load(dir.path()).unwrap(), second);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(dir.path().join("host.token"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    std::fs::remove_file(dir.path().join("host.token")).unwrap();
    let third = HostToken::rotate(dir.path()).unwrap();
    assert_ne!(third, second);
    assert_eq!(HostToken::load(dir.path()).unwrap(), third);
    let leftovers = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
        .count();
    assert_eq!(leftovers, 0);
    assert_eq!(format!("{third:?}"), "HostToken([redacted])");
}

#[cfg(unix)]
#[test]
fn host_token_rotate_refuses_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let target = other.path().join("token");
    std::fs::write(&target, "b".repeat(64)).unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("host.token")).unwrap();
    let error = HostToken::rotate(dir.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "b".repeat(64));
}

fn loopback_server(
    host: Arc<dyn Host>,
) -> (
    tempfile::TempDir,
    String,
    std::net::SocketAddr,
    VerifyingPubkey,
) {
    let dir = tempfile::tempdir().unwrap();
    HostToken::load_or_create(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join("host.token"))
        .unwrap()
        .trim()
        .to_owned();
    let host_key = HostIdentity::load_or_create(dir.path())
        .unwrap()
        .verifying_key();
    let listener = bind_loopback(0).unwrap();
    let addr = listener.local_addr().unwrap();
    serve_loopback(listener, host, dir.path().to_path_buf());
    (dir, text, addr, host_key)
}

#[test]
fn connect_target_dials_loopback_v1_with_a_valid_token() {
    let concrete = Arc::new(TestHost::new(7));
    let host: Arc<dyn Host> = Arc::clone(&concrete) as Arc<dyn Host>;
    let (dir, token, addr, _host_key) = loopback_server(host);
    let _data = set_env("KG_DATA_DIR", dir.path().as_os_str());
    let _token = set_env("KG_HOST_TOKEN", std::ffi::OsStr::new(&token));
    let mut client = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())).unwrap();
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
    assert_eq!(concrete.calls.load(std::sync::atomic::Ordering::Acquire), 1);
}

#[test]
fn connect_target_reads_the_token_from_the_data_folder() {
    let dir = tempfile::tempdir().unwrap();
    HostToken::load_or_create(dir.path()).unwrap();
    let listener = bind_loopback(0).unwrap();
    let addr = listener.local_addr().unwrap();
    let host: Arc<dyn Host> = Arc::new(TestHost::new(7));
    serve_loopback(listener, host, dir.path().to_path_buf());
    let _data = set_env("KG_DATA_DIR", dir.path().as_os_str());
    let _token = unset_env("KG_HOST_TOKEN");
    let mut client = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())).unwrap();
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
}

#[test]
fn loopback_listener_checks_the_rotated_token_on_each_connection() {
    let host: Arc<dyn Host> = Arc::new(TestHost::new(7));
    let (dir, old_token, addr, _host_key) = loopback_server(host);
    let _data = set_env("KG_DATA_DIR", dir.path().as_os_str());
    let new_token = HostToken::rotate(dir.path()).unwrap();
    assert_ne!(old_token, new_token.as_str());
    {
        let _old = set_env("KG_HOST_TOKEN", std::ffi::OsStr::new(&old_token));
        let Err(error) = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())) else {
            panic!("connected with the rotated-out token");
        };
        assert!(
            matches!(error, OpError::Invalid(ref message) if message.contains("invalid host token")),
            "{error:?}"
        );
    }
    let _new = set_env("KG_HOST_TOKEN", std::ffi::OsStr::new(new_token.as_str()));
    let mut client = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())).unwrap();
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
}

#[test]
fn connect_target_reports_a_wrong_loopback_token() {
    let host: Arc<dyn Host> = Arc::new(TestHost::new(7));
    let (dir, _token, addr, _host_key) = loopback_server(host);
    let _data = set_env("KG_DATA_DIR", dir.path().as_os_str());
    let _wrong = set_env("KG_HOST_TOKEN", std::ffi::OsStr::new(&"0".repeat(64)));
    let Err(error) = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())) else {
        panic!("connected with the wrong token");
    };
    assert!(
        matches!(error, OpError::Invalid(ref message) if message.contains("invalid host token")),
        "{error:?}"
    );
}

#[test]
fn connect_target_refuses_non_loopback_tcp_targets() {
    for target in [
        "192.168.1.10:4312",
        "0.0.0.0:4312",
        "[::]:4312",
        "localhost:4312",
    ] {
        let Err(error) = Client::connect_target(std::ffi::OsStr::new(target)) else {
            panic!("{target} was accepted");
        };
        assert!(matches!(error, OpError::Invalid(_)), "{target}: {error:?}");
        assert!(error.to_string().contains("loopback"), "{target}: {error}");
    }
}

#[test]
fn connect_target_connects_to_a_local_socket_path() {
    let (_dir, name) = v1_server("connect-local", Arc::new(TestHost::new(7)));
    let mut client = Client::connect_target(&name).unwrap();
    assert_eq!(client.call(&Op::Sidebar), Ok(OpResult::Done));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn os_thread_count() -> usize {
    #[cfg(target_os = "macos")]
    {
        use std::mem::MaybeUninit;
        let mut info = MaybeUninit::<libc::proc_taskinfo>::uninit();
        let size = i32::try_from(std::mem::size_of::<libc::proc_taskinfo>()).unwrap_or(i32::MAX);
        // SAFETY: `info` is sized for proc_taskinfo and the kernel writes at most `size` bytes.
        let read = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if read == size {
            // SAFETY: the kernel filled a complete proc_taskinfo.
            let threads = unsafe { info.assume_init() }.pti_threadnum;
            usize::try_from(threads).unwrap_or_default()
        } else {
            0
        }
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_dir("/proc/self/task").map_or(0, Iterator::count)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
struct SessionGate {
    ready: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::watch::Receiver<bool>,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn twenty_concurrent_socket_sessions_add_at_most_one_os_thread() {
    let host: Arc<dyn Host> = Arc::new(TestHost::new(7));
    let (_dir, token, addr, host_key) = loopback_server(host);
    let runtime = kg_core::tokio_runtime();
    let warmup = token.clone();
    futures::executor::block_on(runtime.spawn(async move {
        connect_noise_session(addr, &warmup, host_key, None)
            .await
            .expect("warmup session");
    }));
    let pool = Arc::new(std::sync::Barrier::new(8));
    let mut workers = Vec::new();
    for _ in 0..8 {
        let pool = Arc::clone(&pool);
        workers.push(runtime.spawn_blocking(move || {
            pool.wait();
        }));
    }
    futures::executor::block_on(async move {
        for worker in workers {
            worker.await;
        }
    });
    std::thread::sleep(std::time::Duration::from_millis(50));
    let before = os_thread_count();
    let clients = token.clone();
    futures::executor::block_on(runtime.spawn(async move {
        let (release, released) = tokio::sync::watch::channel(false);
        let mut tasks = Vec::new();
        for _ in 0..20 {
            let token = clients.clone();
            let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
            let gate = SessionGate {
                ready: ready_tx,
                release: released.clone(),
            };
            tasks.push(tokio::spawn(async move {
                connect_noise_session(addr, &token, host_key, Some(gate)).await
            }));
            tokio::time::timeout(std::time::Duration::from_secs(10), ready_rx)
                .await
                .expect("session became ready")
                .expect("session signalled ready");
        }
        let after = os_thread_count();
        let threads_ok = after <= before.saturating_add(1);
        let _ = release.send(true);
        assert!(
            threads_ok,
            "20 concurrent socket sessions changed OS threads from {before} to {after}"
        );
        for task in tasks {
            task.await.expect("client task").expect("session");
        }
    }));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn connect_noise_session(
    addr: std::net::SocketAddr,
    token: &str,
    host_key: VerifyingPubkey,
    gate: Option<SessionGate>,
) -> std::io::Result<()> {
    let mut stream = tokio::net::TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    let device = SigningKeypair::generate();
    let mut handshake = NoiseHandshake::connect_ik(&device, &host_key)?;
    let first = handshake.write_message()?;
    write_handshake_frame(&mut stream, &first).await?;
    let second = read_handshake_frame(&mut stream).await?.ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "handshake closed")
    })?;
    handshake.read_message(&second)?;
    let session = handshake.into_session()?;
    let mut transport = Transport::noise(stream, session);
    transport
        .outgoing
        .write_frame(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: Some(token.to_owned()),
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        })
        .await?;
    let mut frames = FrameReader::new(MAX_FRAME_BYTES);
    let line = transport
        .incoming
        .read_line(&mut frames)
        .await?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "closed"))?;
    let _hello: ServerHello = kg_protocol::decode_line(&line)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
    if let Some(gate) = gate {
        let _ = gate.ready.send(());
        let mut release = gate.release;
        while !*release.borrow() {
            if release.changed().await.is_err() {
                break;
            }
        }
    }
    transport
        .outgoing
        .write_frame(&ClientFrame::Ping { seq: 1 })
        .await?;
    let line = transport
        .incoming
        .read_line(&mut frames)
        .await?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "closed"))?;
    let frame: HostFrame = kg_protocol::decode_line(&line)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
    assert_eq!(frame, HostFrame::Pong { seq: 1 });
    Ok(())
}

#[test]
fn loopback_connect_pins_the_host_key_from_host_key() {
    let host: Arc<dyn Host> = Arc::new(TestHost::new(7));
    let (_dir, token, addr, _host_key) = loopback_server(host);
    let other = tempfile::tempdir().unwrap();
    HostIdentity::load_or_create(other.path()).unwrap();
    let _data = set_env("KG_DATA_DIR", other.path().as_os_str());
    let _token = set_env("KG_HOST_TOKEN", std::ffi::OsStr::new(&token));
    let Err(error) = Client::connect_target(std::ffi::OsStr::new(&addr.to_string())) else {
        panic!("a host with another pinned key was accepted");
    };
    assert!(
        matches!(error, OpError::Failed(_)),
        "unexpected refusal: {error:?}"
    );
}

#[test]
fn connect_host_rejects_a_server_hello_with_another_host_id() {
    let dir = tempfile::tempdir().unwrap();
    let host_keypair = SigningKeypair::from_seed([44; 32]);
    let host_id = host_keypair.verifying_key().host_id().to_string();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut stream = NoiseStream::accept_ik(stream, &host_keypair).unwrap();
        let _hello = stream.read_frame_line().unwrap();
        stream
            .write_frame_line(&ServerHello {
                protocol: PROTOCOL_VERSION,
                host_id: "wrong-host-id".into(),
                version: "test".into(),
                capabilities: Vec::new(),
                scope: None,
            })
            .unwrap();
    });
    crate::socket::hosts::save_alias(
        dir.path(),
        "bad",
        crate::socket::hosts::HostAlias {
            host_id,
            endpoint: addr.to_string(),
            token: None,
        },
    )
    .unwrap();
    let _data = set_env("KG_DATA_DIR", dir.path().as_os_str());
    let Err(error) = Client::connect_host("bad") else {
        panic!("accepted a server hello with another host id");
    };
    assert!(
        matches!(&error, OpError::Failed(message) if message.contains("host id mismatch")),
        "{error:?}"
    );
    server.join().unwrap();
}
