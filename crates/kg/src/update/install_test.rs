use super::*;

fn posix(path: &str) -> PathBuf {
    PathBuf::from(path)
}

#[test]
fn a_mac_app_is_replaced_in_place() {
    let exe = posix("/Applications/kagan.app/Contents/MacOS/kg");
    let target = Target::find("macos", &exe, None, None, &[]);
    assert_eq!(target.install, InstallKind::App);
    assert_eq!(target.path, posix("/Applications/kagan.app"));
    assert_eq!(target.staged, posix("/Applications"));
}

#[test]
fn a_cask_app_counts_as_homebrew() {
    let exe = posix("/opt/homebrew/Caskroom/kagan/kagan.app/Contents/MacOS/kg");
    let target = Target::find("macos", &exe, None, None, &[posix("/opt/homebrew")]);
    assert_eq!(target.install, InstallKind::Homebrew);
}

#[test]
fn an_executable_outside_a_bundle_is_other() {
    let exe = posix("/usr/local/bin/kg");
    let target = Target::find("macos", &exe, None, None, &[]);
    assert_eq!(target.install, InstallKind::Other);
    assert_eq!(target.path, exe);
}

#[test]
fn a_windows_copy_with_an_uninstaller_is_installer() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("kg.exe");
    std::fs::write(dir.path().join("uninstall.exe"), "").unwrap();
    let target = Target::find("windows", &exe, None, None, &[]);
    assert_eq!(target.install, InstallKind::Installer);
    assert_eq!(target.staged, updates_dir());
    assert!(
        !target
            .staged
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .starts_with('.')
    );
}

#[test]
fn staging_starts_in_the_bundle_folder_not_at_a_fixed_name() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("kagan.app");
    let exe = app.join("Contents/MacOS/kg");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    let target = Target::find("macos", &exe, None, None, &[]);
    assert_eq!(target.staged, dir.path());
}

#[cfg(unix)]
fn assert_private_staging(staged: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    assert!(
        staged
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .starts_with(".kagan-update-"),
        "{}",
        staged.display()
    );
    assert_eq!(
        std::fs::symlink_metadata(staged)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[cfg(unix)]
#[test]
fn prepare_makes_a_random_private_staging_dir() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("kagan.app");
    let exe = app.join("Contents/MacOS/kg");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    let mut first = Target::find("macos", &exe, None, None, &[]);
    let mut second = Target::find("macos", &exe, None, None, &[]);
    first.prepare().unwrap();
    assert_private_staging(&first.staged);
    second.prepare().unwrap();
    assert_ne!(first.staged, second.staged, "staging must be random");
    assert!(
        !first.staged.exists(),
        "the next prepare sweeps the last staging dir"
    );
    assert_private_staging(&second.staged);
    second.clean();
    assert!(!second.staged.exists());
}

#[cfg(unix)]
#[test]
fn an_appimage_stage_is_exclusive_and_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("kagan.AppImage");
    std::fs::write(&image, "old kagan").unwrap();
    let mut target = Target::find(
        "linux",
        dir.path().join("mounted/usr/bin/kg").as_path(),
        Some(image.clone()),
        Some(dir.path()),
        &[],
    );
    assert_eq!(target.install, InstallKind::AppImage);
    target.prepare().unwrap();
    let dest = target.staged.join("kagan.AppImage");
    std::os::unix::fs::symlink(dir.path().join("victim"), &dest).unwrap();
    let mut first = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::io::Write::write_all(&mut first, b"new kagan").unwrap();
    assert!(
        target.stage(first.path()).is_err(),
        "a planted link must not be followed"
    );
    std::fs::remove_file(&dest).unwrap();
    let staged = target.stage(first.path()).unwrap();
    assert_eq!(staged, dest);
    assert_eq!(std::fs::read(&staged).unwrap(), b"new kagan");
    assert_eq!(
        std::fs::symlink_metadata(&staged)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let mut second = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::io::Write::write_all(&mut second, b"newer kagan").unwrap();
    assert!(
        target.stage(second.path()).is_err(),
        "a second stage must not overwrite"
    );
}

#[test]
fn installer_staging_is_random_inside_a_private_dir() {
    let dir = tempfile::tempdir().unwrap();
    let previous = std::env::var_os("LOCALAPPDATA");
    // SAFETY: the updater tests own LOCALAPPDATA while this runs and restore it after.
    unsafe { std::env::set_var("LOCALAPPDATA", dir.path()) };
    let exe = dir.path().join("kg.exe");
    std::fs::write(dir.path().join("uninstall.exe"), "").unwrap();
    let mut first = Target::find("windows", &exe, None, None, &[]);
    let mut second = Target::find("windows", &exe, None, None, &[]);
    first.prepare().unwrap();
    let updates = first.staged.clone();
    let mut one_file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::io::Write::write_all(&mut one_file, b"setup one").unwrap();
    let mut two_file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::io::Write::write_all(&mut two_file, b"setup two").unwrap();
    let one = first.stage(one_file.path()).unwrap();
    let two = second.stage(two_file.path()).unwrap();
    assert_ne!(one, two, "each stage must pick a fresh name");
    for staged in [&one, &two] {
        assert_eq!(staged.parent().unwrap(), updates.as_path());
        let name = staged.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(".kagan-update-"), "{name}");
        assert!(name.ends_with(".exe"), "{name}");
    }
    assert_eq!(std::fs::read(&one).unwrap(), b"setup one");
    // A second prepare re-arms the same target instead of failing on the staged file.
    first.prepare().unwrap();
    assert_eq!(first.staged, updates);
    let stale = updates.join(".kagan-update-stale.exe");
    let stale_download = updates.join(".kagan-download-stale.exe");
    let kept = updates.join("keep-me.exe");
    std::fs::write(&stale, "stale").unwrap();
    std::fs::write(&stale_download, "stale-download").unwrap();
    std::fs::write(&kept, "kept").unwrap();
    first.clean();
    assert!(!stale.exists(), "clean sweeps stale setups");
    assert!(!stale_download.exists(), "clean sweeps stale downloads");
    assert!(!one.exists() && !two.exists(), "clean sweeps past stages");
    assert!(kept.exists(), "clean keeps other files");
    // SAFETY: restores the value this test replaced.
    unsafe {
        match previous {
            Some(value) => std::env::set_var("LOCALAPPDATA", value),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }
}

#[cfg(unix)]
#[test]
fn clean_leaves_a_planted_link_alone() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("kagan.app");
    let exe = app.join("Contents/MacOS/kg");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    let target = Target::find("macos", &exe, None, None, &[]);

    let victim = dir.path().join("victim");
    std::fs::create_dir(&victim).unwrap();
    std::fs::write(victim.join("keep"), "keep").unwrap();
    let link = dir.path().join(".kagan-update-evil");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let victim_file = dir.path().join("victim-file");
    std::fs::write(&victim_file, "keep").unwrap();
    let file_link = dir.path().join(".kagan-update-evil-file");
    std::os::unix::fs::symlink(&victim_file, &file_link).unwrap();
    let download_link = dir.path().join(".kagan-download-evil-file");
    std::os::unix::fs::symlink(&victim_file, &download_link).unwrap();
    let stale = dir.path().join(".kagan-update-stale");
    std::fs::create_dir(&stale).unwrap();
    let stale_download = dir.path().join(".kagan-download-stale");
    std::fs::write(&stale_download, "stale").unwrap();

    target.clean();

    for planted in [&link, &file_link, &download_link] {
        assert!(
            std::fs::symlink_metadata(planted)
                .unwrap()
                .file_type()
                .is_symlink(),
            "a planted link is left alone"
        );
    }
    assert_eq!(std::fs::read(victim.join("keep")).unwrap(), b"keep");
    assert_eq!(std::fs::read(&victim_file).unwrap(), b"keep");
    assert!(!stale.exists(), "a real leftover dir is still swept");
    assert!(
        !stale_download.exists(),
        "a real leftover download is still swept"
    );
}
#[test]
fn a_windows_copy_without_an_uninstaller_is_other() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("kg.exe");
    let target = Target::find("windows", &exe, None, None, &[]);
    assert_eq!(target.install, InstallKind::Other);
}

#[test]
fn an_appimage_counts_only_while_the_runtime_mounted_it() {
    let image = posix("/home/person/kagan.AppImage");
    let mounted = posix("/tmp/.mount_kagan");
    let inside = mounted.join("usr/bin/kg");
    let target = Target::find("linux", &inside, Some(image.clone()), Some(&mounted), &[]);
    assert_eq!(target.install, InstallKind::AppImage);
    assert_eq!(target.path, image);
    assert_eq!(target.staged, posix("/home/person"));

    let outside = posix("/usr/bin/kg");
    let target = Target::find("linux", &outside, Some(image), Some(&mounted), &[]);
    assert_eq!(target.install, InstallKind::Other);
}

fn env_of(command: &Command, name: &str) -> Option<String> {
    command
        .get_envs()
        .find(|(key, _)| *key == name)
        .and_then(|(_, value)| value)
        .map(|value| value.to_string_lossy().into_owned())
}

#[test]
fn the_waiter_is_powershell_and_gets_the_pid_and_setup_path_exactly() {
    let setup = posix("C:/kagan dir/it's/kagan-update-setup.exe");
    let command = windows_setup(&setup, true);
    assert_eq!(
        Path::new(command.get_program()).file_name().unwrap(),
        "powershell.exe"
    );
    assert_eq!(
        env_of(&command, "KAGAN_UPDATE_PID"),
        Some(std::process::id().to_string())
    );
    assert_eq!(
        env_of(&command, "KAGAN_UPDATE_SETUP"),
        Some(setup.to_string_lossy().into_owned())
    );
}

#[test]
fn a_restart_passes_r_and_an_install_at_quit_does_not() {
    let setup = posix("C:/kagan/kagan-update-setup.exe");
    assert_eq!(
        env_of(&windows_setup(&setup, true), "KAGAN_UPDATE_ARGS").as_deref(),
        Some("/P /R")
    );
    assert_eq!(
        env_of(&windows_setup(&setup, false), "KAGAN_UPDATE_ARGS").as_deref(),
        Some("/P")
    );
}

fn waiter_script(command: &Command) -> String {
    command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_waiter_pins_its_helpers_outside_path() {
    let script = waiter_script(&waiting(r#"exec open -n "$@""#));
    assert!(script.contains("/bin/sleep"), "{script}");
    assert!(!script.contains("do sleep "), "{script}");
    let bundle = posix("/Applications/kagan.app");
    let reopened = reopen(&bundle);
    let script = waiter_script(&reopened);
    assert!(script.contains("/usr/bin/open -n"), "{script}");
    assert!(reopened.get_args().any(|arg| arg == bundle.as_os_str()));
    let setup = posix("C:/kagan/kagan-update-setup.exe");
    let program = windows_setup(&setup, true).get_program().to_owned();
    assert_eq!(Path::new(&program).file_name().unwrap(), "powershell.exe");
}

#[test]
fn powershell_is_pinned_below_system_root() {
    let previous = std::env::var_os("SystemRoot");
    // SAFETY: the updater tests own SystemRoot while this runs and restore it after.
    unsafe {
        std::env::set_var(
            "SystemRoot",
            if cfg!(windows) {
                "C:\\Windows"
            } else {
                "/tmp/fake-root"
            },
        );
    };
    let program = powershell();
    let root = if cfg!(windows) {
        r"C:\Windows"
    } else {
        "/tmp/fake-root"
    };
    assert!(program.starts_with(root), "{program:?}");
    let text = program.to_string_lossy().replace('\\', "/");
    assert!(
        text.ends_with("System32/WindowsPowerShell/v1.0/powershell.exe"),
        "{text}"
    );
    for value in [None, Some(""), Some("relative\\root")] {
        // SAFETY: the updater tests own SystemRoot while this runs and restore it after.
        unsafe {
            match value {
                Some(value) => std::env::set_var("SystemRoot", value),
                None => std::env::remove_var("SystemRoot"),
            }
        }
        let program = powershell();
        assert!(program.starts_with(r"C:\Windows"), "{program:?}");
        let text = program.to_string_lossy().replace('\\', "/");
        assert!(
            text.ends_with("System32/WindowsPowerShell/v1.0/powershell.exe"),
            "{text}"
        );
    }
    // SAFETY: restores the value this test replaced.
    unsafe {
        match previous {
            Some(value) => std::env::set_var("SystemRoot", value),
            None => std::env::remove_var("SystemRoot"),
        }
    }
}

// Off Windows there is no PowerShell, so a waiter fails with NotFound. The old direct start of
// the setup fails with PermissionDenied, because the setup is not executable. The error kind
// tells the two apart, so these fail if `replace` or `relaunch` starts the setup directly.
#[cfg(not(windows))]
fn installer_target(dir: &tempfile::TempDir) -> (Target, PathBuf) {
    let staged = dir.path().join("kagan-update-setup.exe");
    std::fs::write(&staged, "not a program").unwrap();
    let target = Target {
        install: InstallKind::Installer,
        path: dir.path().join("kg.exe"),
        staged: staged.clone(),
    };
    (target, staged)
}

#[cfg(not(windows))]
#[test]
fn replace_starts_the_waiter_not_the_setup() {
    let dir = tempfile::tempdir().unwrap();
    let (target, staged) = installer_target(&dir);
    let error = target.replace(&staged).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[cfg(not(windows))]
#[test]
fn relaunch_starts_the_waiter_not_the_setup() {
    let dir = tempfile::tempdir().unwrap();
    let (target, _) = installer_target(&dir);
    let error = target.relaunch().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn another_os_is_other() {
    let exe = posix("/opt/kagan/kg");
    let target = Target::find("freebsd", &exe, None, None, &[]);
    assert_eq!(target.install, InstallKind::Other);
    assert_eq!(target.path, exe);
}
