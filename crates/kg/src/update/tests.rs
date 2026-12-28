use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::TestAppContext;
use kg_domain::{InstallKind, Op, OpError, OpResult, PreferenceOp, UpdateOp, UpdateState};
use serde_json::json;

use kg_core::Workspace;

use super::Updater;
use super::install::Target;

struct Fixture {
    dir: tempfile::TempDir,
    workspace: kg_core::TestWorkspace,
    updater: Updater,
}

impl Fixture {
    fn new(cx: &mut TestAppContext) -> Self {
        Self::open(cx)
    }

    fn open(cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let runtime = kg_core::test_runtime!(
            gpui,
            cx.background_executor.clone(),
            cx.foreground_executor.to_send()
        );
        let opened = kg_core::open_test_workspace(
            dir.path().to_path_buf(),
            std::env::current_exe().unwrap(),
            None,
            runtime,
            |_| {},
        );
        let workspace = cx.foreground_executor().block_test(opened).unwrap();
        let updater = Updater::install(&workspace.handle()).expect("updater installs");
        Self {
            dir,
            workspace,
            updater,
        }
    }
}

const PAYLOAD: &[u8] = include_bytes!("fixtures/payload");

/// A throwaway minisign key, signing the way cargo-packager does.
struct Signer {
    key: String,
    secret: minisign::SecretKey,
}

impl Signer {
    fn new() -> Self {
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        Self {
            key: pair.pk.to_base64(),
            secret: pair.sk,
        }
    }

    fn sign(&self, bytes: &[u8]) -> String {
        let signature = minisign::sign(None, &self.secret, bytes, None, None).unwrap();
        kg_domain::base64::encode(signature.to_string().as_bytes())
    }
}

#[derive(Clone)]
struct Server {
    url: String,
    hits: Arc<AtomicUsize>,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    stall: Arc<Mutex<Option<Stall>>>,
}

struct Stall {
    started: async_channel::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            hits: Arc::default(),
            files: Arc::default(),
            stall: Arc::default(),
        };
        let shared = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() <= 2 {
                        break;
                    }
                }
                if let Some(stall) = shared.stall.lock().unwrap().take() {
                    let _ = stall.started.send_blocking(());
                    let _ = stall.release.recv_timeout(Duration::from_secs(5));
                }
                shared.hits.fetch_add(1, Ordering::SeqCst);
                let body = shared.files.lock().unwrap().get(&path).cloned();
                let (status, body) =
                    body.map_or(("404 Not Found", Vec::new()), |body| ("200 OK", body));
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        server
    }

    fn stall_next(&self) -> (async_channel::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (started, started_rx) = async_channel::bounded(1);
        let (release, release_rx) = std::sync::mpsc::channel();
        *self.stall.lock().unwrap() = Some(Stall {
            started,
            release: release_rx,
        });
        (started_rx, release)
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(path.into(), body.into());
    }

    /// Serves a signed `update.json` that offers `version` as `url`.
    fn offer(&self, signer: &Signer, version: &str, url: &str, signature: &str) {
        self.offer_with_notes(signer, version, url, signature, None);
    }

    fn offer_with_notes(
        &self,
        signer: &Signer,
        version: &str,
        url: &str,
        signature: &str,
        notes_markdown: Option<&str>,
    ) {
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let mut manifest = json!({
            "version": version,
            "platforms": { platform: { "url": url, "signature": signature } },
        });
        if let Some(notes_markdown) = notes_markdown {
            manifest["notes_markdown"] = json!(notes_markdown);
        }
        let manifest = manifest.to_string();
        self.put("/update.json.sig", signer.sign(manifest.as_bytes()));
        self.put("/update.json", manifest);
    }

    fn file(&self, name: &str) -> String {
        format!("{}/{name}", self.url)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

fn appimage(dir: &Path) -> (Target, PathBuf) {
    let image = dir.join("kagan.AppImage");
    std::fs::write(&image, "old kagan").unwrap();
    let target = Target::find(
        "linux",
        Path::new("/tmp/.mount_kagan/usr/bin/kg"),
        Some(image.clone()),
        Some(Path::new("/tmp/.mount_kagan")),
        &[],
    );
    (target, image)
}

fn source(fixture: &Fixture, server: &Server, key: &str, target: Target) {
    let endpoint = server.file("update.json");
    fixture.updater.use_source(endpoint, key.into(), target);
}

fn offer_payload(server: &Server, signer: &Signer) {
    server.put("/payload", PAYLOAD);
    server.offer(
        signer,
        "99.0.0",
        &server.file("payload"),
        &signer.sign(PAYLOAD),
    );
}

fn source_appimage(fixture: &Fixture, server: &Server, signer: &Signer) {
    source(fixture, server, &signer.key, appimage(fixture.dir.path()).0);
}

fn offer_appimage(fixture: &Fixture, server: &Server, signer: &Signer) -> Target {
    let target = appimage(fixture.dir.path()).0;
    offer_payload(server, signer);
    source(fixture, server, &signer.key, target.clone());
    target
}

async fn op(cx: &mut TestAppContext, op: Op) -> Result<OpResult, OpError> {
    cx.update(|cx| Workspace::dispatch(op, cx)).await
}

async fn check(fixture: &Fixture) -> Result<OpResult, OpError> {
    fixture.updater.op(UpdateOp::Check).await
}

fn state(fixture: &Fixture) -> UpdateState {
    fixture.updater.state()
}

async fn download(fixture: &Fixture, at_quit: bool) -> Result<(), OpError> {
    let when = if at_quit {
        kg_domain::InstallWhen::AtQuit
    } else {
        kg_domain::InstallWhen::Now
    };
    fixture.updater.download(when).await
}

async fn replace(fixture: &Fixture) -> Result<(), OpError> {
    fixture.updater.replace().await
}

#[gpui::test]
async fn the_automatic_check_is_off_by_default(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    server.offer(
        &signer,
        "99.0.0",
        &server.file("payload"),
        &signer.sign(PAYLOAD),
    );
    source(
        &fixture,
        &server,
        &signer.key,
        appimage(fixture.dir.path()).0,
    );
    cx.executor().advance_clock(Duration::from_hours(25));
    cx.run_until_parked();
    assert_eq!(server.hits(), 0);
    let Ok(OpResult::Update(status)) = fixture.updater.op(UpdateOp::Status).await else {
        panic!("status failed");
    };
    assert!(!status.automatic);
    assert_eq!(status.state, UpdateState::Unchecked);

    op(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: "update-check".into(),
            value: json!(true),
        }),
    )
    .await
    .unwrap();
    cx.executor().advance_clock(Duration::from_hours(1));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while server.hits() < 2 || !matches!(state(&fixture), UpdateState::Available { .. }) {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "the automatic check never finished"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
async fn a_stuck_download_does_not_delay_an_unrelated_background_task(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    offer_appimage(&fixture, &server, &signer);
    check(&fixture).await.unwrap();

    let (started, release) = server.stall_next();
    let work = fixture.updater.download(kg_domain::InstallWhen::Now);
    let unrelated = cx.executor().spawn(async move {
        if started.recv().await.is_err() {
            return false;
        }
        release.send(()).is_ok()
    });
    let (downloaded, unrelated_ran) = futures::future::join(work, unrelated).await;
    assert!(downloaded.is_ok(), "the download finishes");
    assert!(
        unrelated_ran,
        "the unrelated background task ran while the download waited"
    );
}

#[gpui::test]
async fn a_check_offers_only_a_newer_release(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    source_appimage(&fixture, &server, &signer);
    for (version, offered) in [
        ("0.0.1", false),
        (env!("CARGO_PKG_VERSION"), false),
        ("99.0.0-rc.1", false),
        ("v99.0.0", true),
    ] {
        server.offer(&signer, version, &server.file("payload"), "");
        let Ok(OpResult::Update(status)) = check(&fixture).await else {
            panic!("check failed");
        };
        assert_eq!(
            status.state
                == UpdateState::Available {
                    version: "99.0.0".into(),
                    notes: "https://github.com/kagan-sh/kagan/releases/tag/v99.0.0".into(),
                    notes_markdown: None,
                },
            offered,
            "{version}: {:?}",
            status.state
        );
        assert_eq!(status.state == UpdateState::Current, !offered);
    }
}

#[gpui::test]
async fn a_failed_check_says_why(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    source(
        &fixture,
        &server,
        &Signer::new().key,
        appimage(fixture.dir.path()).0,
    );
    assert!(check(&fixture).await.is_err());
    assert!(matches!(state(&fixture), UpdateState::Failed { .. }));
}

#[gpui::test]
async fn a_list_that_is_unsigned_tampered_or_signed_by_another_key_is_refused(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    source_appimage(&fixture, &server, &signer);

    server.offer(&Signer::new(), "99.0.0", &server.file("payload"), "");
    let refused = check(&fixture).await.unwrap_err().to_string();
    assert!(refused.contains("signature"), "{refused}");

    server.offer(&signer, "99.0.0", &server.file("payload"), "");
    let list = server.files.lock().unwrap()["/update.json"].clone();
    server.put(
        "/update.json",
        String::from_utf8(list).unwrap().replace("99.0.0", "99.0.1"),
    );
    let refused = check(&fixture).await.unwrap_err().to_string();
    assert!(refused.contains("signature"), "{refused}");

    server.files.lock().unwrap().remove("/update.json.sig");
    assert!(check(&fixture).await.is_err());
    assert!(matches!(state(&fixture), UpdateState::Failed { .. }));
}

#[gpui::test]
async fn an_update_link_off_https_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    let target = appimage(fixture.dir.path()).0;
    fixture.updater.use_source(
        "http://example.com/update.json".into(),
        signer.key.clone(),
        target.clone(),
    );
    let refused = check(&fixture).await.unwrap_err().to_string();
    assert!(refused.contains("HTTPS"), "{refused}");

    source(&fixture, &server, &signer.key, target);
    server.offer(
        &signer,
        "99.0.0",
        "http://example.com/payload",
        &signer.sign(PAYLOAD),
    );
    check(&fixture).await.unwrap();
    let refused = download(&fixture, false).await.unwrap_err().to_string();
    assert!(refused.contains("HTTPS"), "{refused}");
}

#[gpui::test]
async fn the_signature_check_refuses_a_tampered_file_a_wrong_key_and_no_signature(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    let (target, image) = appimage(fixture.dir.path());
    let mut tampered = PAYLOAD.to_vec();
    tampered[0] ^= 1;
    server.put("/payload", PAYLOAD);
    server.put("/tampered", tampered);
    source(&fixture, &server, &signer.key, target);

    for (file, signature) in [
        ("tampered", signer.sign(PAYLOAD)),
        ("payload", Signer::new().sign(PAYLOAD)),
        ("payload", String::new()),
    ] {
        server.offer(&signer, "99.0.0", &server.file(file), &signature);
        check(&fixture).await.unwrap();
        let refused = download(&fixture, false).await.unwrap_err().to_string();
        assert!(refused.contains("signature"), "{file}: {refused}");
        assert!(matches!(state(&fixture), UpdateState::Available { .. }));
        assert_eq!(std::fs::read(&image).unwrap(), b"old kagan");
    }

    server.offer(
        &signer,
        "99.0.0",
        &server.file("payload"),
        &signer.sign(PAYLOAD),
    );
    check(&fixture).await.unwrap();
    download(&fixture, true).await.unwrap();
    assert!(matches!(
        state(&fixture),
        UpdateState::Ready { at_quit: true, .. }
    ));
    download(&fixture, false).await.unwrap();
    assert!(matches!(
        state(&fixture),
        UpdateState::Ready { at_quit: false, .. }
    ));
    replace(&fixture).await.unwrap();
    assert_eq!(std::fs::read(&image).unwrap(), PAYLOAD);
}

#[cfg(unix)]
#[gpui::test]
async fn a_folder_kagan_cannot_write_fails_before_the_download(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    let folder = fixture.dir.path().join("locked");
    std::fs::create_dir(&folder).unwrap();
    let target = appimage(&folder).0;
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    offer_payload(&server, &signer);
    source(&fixture, &server, &signer.key, target);
    check(&fixture).await.unwrap();
    let hits = server.hits();
    let refused = download(&fixture, false).await.unwrap_err().to_string();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(refused.contains("Move kagan to Applications"), "{refused}");
    assert_eq!(server.hits(), hits);
}

#[cfg(target_os = "macos")]
#[gpui::test]
async fn an_app_update_swaps_the_bundle_in_one_step(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    let app = fixture.dir.path().join("kagan.app");
    let exe = app.join("Contents/MacOS/kg");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "old kagan\n").unwrap();
    let target = Target::find("macos", &exe, None, None, &[]);
    let archive = include_bytes!("fixtures/kagan.app.tar.gz");
    server.put("/kagan.app.tar.gz", archive.to_vec());
    server.offer(
        &signer,
        "99.0.0",
        &server.file("kagan.app.tar.gz"),
        &signer.sign(archive),
    );
    source(&fixture, &server, &signer.key, target);
    check(&fixture).await.unwrap();
    download(&fixture, false).await.unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"old kagan\n");
    replace(&fixture).await.unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new kagan\n");
    let leftovers: Vec<_> = std::fs::read_dir(fixture.dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .starts_with(".kagan-update-")
        })
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    let replaced = leftovers[0].join("kagan.app/Contents/MacOS/kg");
    assert_eq!(std::fs::read(replaced).unwrap(), b"old kagan\n");
}

#[test]
fn each_install_kind_updates_its_own_way() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bundle = |folder: &str| {
        let exe = root.join(folder).join("kagan.app/Contents/MacOS/kg");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        exe
    };
    let dmg = bundle("Downloads");
    let cask = bundle("Applications");
    let brew = root.join("brew");
    std::fs::create_dir_all(brew.join("Caskroom/kagan")).unwrap();
    let windows = root.join("Programs/kagan/kg.exe");
    std::fs::create_dir_all(windows.parent().unwrap()).unwrap();
    std::fs::write(windows.with_file_name("uninstall.exe"), "").unwrap();
    let image = root.join("kagan.AppImage");
    let mount = root.join(".mount_kagan");
    let mounted = mount.join("usr/bin/kg");
    let plain = root.join("target/release/kg");
    let none: Option<&Path> = None;

    for (os, exe, appimage, appdir, prefixes, kind) in [
        (
            "macos",
            &dmg,
            None,
            none,
            vec![brew.clone()],
            InstallKind::App,
        ),
        (
            "macos",
            &cask,
            None,
            none,
            vec![brew.clone()],
            InstallKind::Homebrew,
        ),
        (
            "macos",
            &cask,
            None,
            none,
            vec![root.join("nobrew")],
            InstallKind::App,
        ),
        (
            "macos",
            &plain,
            None,
            none,
            vec![brew.clone()],
            InstallKind::Other,
        ),
        (
            "windows",
            &windows,
            None,
            none,
            vec![],
            InstallKind::Installer,
        ),
        ("windows", &plain, None, none, vec![], InstallKind::Other),
        (
            "linux",
            &mounted,
            Some(image.clone()),
            Some(mount.as_path()),
            vec![],
            InstallKind::AppImage,
        ),
        (
            "linux",
            &plain,
            Some(image.clone()),
            Some(mount.as_path()),
            vec![],
            InstallKind::Other,
        ),
        (
            "linux",
            &plain,
            Some(image.clone()),
            none,
            vec![],
            InstallKind::Other,
        ),
        ("linux", &plain, None, none, vec![], InstallKind::Other),
    ] {
        let target = Target::find(os, exe, appimage, appdir, &prefixes);
        assert_eq!(target.install, kind, "{os} {}", exe.display());
    }
    assert!(InstallKind::App.replaces_itself());
    assert!(InstallKind::Installer.replaces_itself());
    assert!(InstallKind::AppImage.replaces_itself());
    assert!(!InstallKind::Homebrew.replaces_itself());
    assert!(!InstallKind::Other.replaces_itself());
}

#[gpui::test]
async fn homebrew_and_other_copies_are_not_replaced(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    server.put("/payload", PAYLOAD);
    server.offer(
        &signer,
        "99.0.0",
        &server.file("payload"),
        &signer.sign(PAYLOAD),
    );
    for target in [
        Target::find("linux", Path::new("/usr/bin/kg"), None, None, &[]),
        Target::find("windows", Path::new("/nowhere/kg.exe"), None, None, &[]),
    ] {
        source(&fixture, &server, &signer.key, target);
        check(&fixture).await.unwrap();
        assert!(matches!(
            download(&fixture, false).await,
            Err(OpError::Invalid(_))
        ));
    }
}

#[gpui::test]
async fn signed_notes_are_offered_and_cached(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let server = Server::start();
    let signer = Signer::new();
    let (target, _) = appimage(fixture.dir.path());
    source(&fixture, &server, &signer.key, target);
    let notes = "### New\n\n- Faster updates.\n";
    server.offer_with_notes(&signer, "99.0.0", &server.file("payload"), "", Some(notes));
    check(&fixture).await.unwrap();
    let trimmed = notes.trim();
    let Ok(OpResult::Update(status)) = fixture.updater.op(UpdateOp::Status).await else {
        panic!("status failed");
    };
    assert!(
        matches!(
            &status.state,
            UpdateState::Available {
                version,
                notes_markdown: Some(markdown),
                ..
            } if version == "99.0.0" && markdown == trimmed
        ),
        "{:?}",
        status.state
    );
    let stored = fixture
        .workspace
        .handle()
        .host_setting("update-notes")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored, json!({"version": "99.0.0", "markdown": trimmed}));
}

#[gpui::test]
async fn cached_notes_for_this_version_wait_for_dismissal(cx: &mut TestAppContext) {
    let version = env!("CARGO_PKG_VERSION");
    let markdown = "### New\n\n- Fresh notes.";
    let fixture = Fixture::open(cx);
    fixture
        .workspace
        .handle()
        .set_host_setting(
            "update-notes",
            &json!({"version": version, "markdown": markdown}),
        )
        .await
        .unwrap();
    drop(fixture.updater);
    let updater = Updater::install(&fixture.workspace.handle()).expect("updater installs");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !updater.whats_new_pending() {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "cached notes never loaded"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let notes = updater.whats_new().expect("cached notes");
    assert_eq!(notes.version, version);
    assert_eq!(notes.markdown, markdown);
    let _ = updater.mark_seen();
    assert!(!updater.whats_new_pending());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let seen = fixture
            .workspace
            .handle()
            .host_setting("update-seen")
            .await
            .unwrap();
        if seen == Some(json!(version)) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "seen version not saved"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn a_fresh_install_has_no_whats_new(cx: &mut TestAppContext) {
    let fresh = Fixture::new(cx);
    cx.run_until_parked();
    assert!(!fresh.updater.whats_new_pending());
    assert!(fresh.updater.whats_new().is_none());
}
