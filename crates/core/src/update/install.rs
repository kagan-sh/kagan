#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kg_domain::InstallKind;

/// The copy of kagan that runs, and where it lives on disk. `staged` is the staging folder before `prepare`, the random file or folder after.
#[derive(Clone, Debug, Default)]
pub struct Target {
    pub(crate) install: InstallKind,
    path: PathBuf,
    staged: PathBuf,
}

impl Target {
    pub(super) fn detect() -> Self {
        // `kg` on PATH is a link into the bundle.
        let exe = std::env::current_exe()
            .and_then(dunce::canonicalize)
            .unwrap_or_default();
        let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
        let appdir = std::env::var_os("APPDIR").map(PathBuf::from);
        let brew = std::env::var_os("HOMEBREW_PREFIX")
            .map(PathBuf::from)
            .into_iter()
            .chain([PathBuf::from("/opt/homebrew"), PathBuf::from("/usr/local")])
            .collect::<Vec<_>>();
        Self::find(
            std::env::consts::OS,
            &exe,
            appimage,
            appdir.as_deref(),
            &brew,
        )
    }

    /// Reads how kagan was installed from where it runs. `appimage` and `appdir` are what the
    /// `AppImage` runtime set; a child process inherits them, so they count only when `exe` is
    /// inside `appdir`. `brew` lists Homebrew prefixes.
    #[must_use]
    pub fn find(
        os: &str,
        exe: &Path,
        appimage: Option<PathBuf>,
        appdir: Option<&Path>,
        brew: &[PathBuf],
    ) -> Self {
        let mounted = appdir.is_some_and(|dir| exe.starts_with(dir));
        let (install, path) = match os {
            "macos" => match bundle(exe) {
                Some(app) if cask(&app, brew) => (InstallKind::Homebrew, app),
                Some(app) => (InstallKind::App, app),
                None => (InstallKind::Other, exe.to_path_buf()),
            },
            "windows" if exe.with_file_name("uninstall.exe").is_file() => {
                (InstallKind::Installer, exe.to_path_buf())
            }
            "linux" => match appimage.filter(|_| mounted) {
                Some(image) => (InstallKind::AppImage, image),
                None => (InstallKind::Other, exe.to_path_buf()),
            },
            _ => (InstallKind::Other, exe.to_path_buf()),
        };
        let staged = if install == InstallKind::Installer {
            updates_dir()
        } else {
            path.parent().map_or_else(PathBuf::new, Path::to_path_buf)
        };
        Self {
            install,
            path,
            staged,
        }
    }

    pub(super) fn clean(&self) {
        if let Some(dir) = self.staging_parent() {
            sweep(&dir);
        }
    }

    fn staging_parent(&self) -> Option<PathBuf> {
        match self.install {
            InstallKind::Installer => Some(updates_dir()),
            InstallKind::App | InstallKind::AppImage => self.path.parent().map(Path::to_path_buf),
            InstallKind::Homebrew | InstallKind::Other => None,
        }
    }

    pub(super) fn prepare(&mut self) -> io::Result<()> {
        if self.install == InstallKind::Installer {
            let Some(parent) = self.staging_parent() else {
                return Err(io::Error::other(
                    "this copy of kagan is updated outside kagan",
                ));
            };
            ensure_private_dir(&parent).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("kagan cannot write {} ({error})", parent.display()),
                )
            })?;
            sweep(&parent);
            self.staged = parent;
            return Ok(());
        }
        let made = match self.install {
            InstallKind::App | InstallKind::AppImage => {
                let Some(parent) = self.staging_parent() else {
                    return Err(io::Error::other(
                        "this copy of kagan is updated outside kagan",
                    ));
                };
                sweep(&parent);
                let mut staging = tempfile::Builder::new();
                staging.prefix(".kagan-update-");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    staging.permissions(std::fs::Permissions::from_mode(0o700));
                }
                staging.tempdir_in(&parent).map(|dir| {
                    self.staged = dir.keep();
                })
            }
            _ => {
                return Err(io::Error::other(
                    "this copy of kagan is updated outside kagan",
                ));
            }
        };
        made.map_err(|error| {
            let folder = self.path.parent().unwrap_or(&self.path).display();
            io::Error::new(
                error.kind(),
                format!(
                    "kagan cannot write {folder} ({error}). Move kagan to Applications, then update."
                ),
            )
        })
    }

    pub(super) fn stage(&mut self, bytes: &[u8]) -> io::Result<PathBuf> {
        let staged = match self.install {
            InstallKind::App => {
                unpack(bytes, &self.staged)?;
                std::fs::read_dir(&self.staged)?
                    .filter_map(std::result::Result::ok)
                    .map(|entry| entry.path())
                    .find(|path| path.extension().is_some_and(|ext| ext == "app"))
                    .ok_or_else(|| io::Error::other("the download holds no .app"))?
            }
            InstallKind::AppImage => {
                let name = self
                    .path
                    .file_name()
                    .ok_or_else(|| io::Error::other("the update has no file name"))?;
                let dest = self.staged.join(name);
                let mut open = std::fs::OpenOptions::new();
                open.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt as _;
                    open.mode(0o700);
                }
                open.open(&dest)?.write_all(bytes)?;
                dest
            }
            InstallKind::Installer => {
                let mut file = tempfile::Builder::new()
                    .prefix(".kagan-update-")
                    .suffix(".exe")
                    .tempfile_in(&self.staged)
                    .map_err(|error| {
                        let folder = self.staged.display();
                        io::Error::new(
                            error.kind(),
                            format!("kagan cannot write {folder} ({error})"),
                        )
                    })?;
                file.write_all(bytes)?;
                let (_, path) = file.keep().map_err(|error| error.error)?;
                path
            }
            InstallKind::Homebrew | InstallKind::Other => {
                return Err(io::Error::other(
                    "this copy of kagan is updated outside kagan",
                ));
            }
        };
        self.staged = staged;
        Ok(self.staged.clone())
    }

    // Puts `staged` in place of this copy in one step. The copy it replaced is left where
    // `staged` was, for the next start to remove. On Windows it starts the installer instead.
    pub(super) fn replace(&self, staged: &Path) -> io::Result<()> {
        match self.install {
            InstallKind::App => swap(staged, &self.path),
            InstallKind::Installer => windows_setup(staged, false).spawn().map(drop),
            _ => std::fs::rename(staged, &self.path),
        }
    }

    pub(super) fn relaunch(&self) -> io::Result<()> {
        let mut command = match self.install {
            InstallKind::Installer => {
                return windows_setup(&self.staged, true).spawn().map(drop);
            }
            // `open` starts the bundle as Finder would, and passes on only the `--env` it is given.
            InstallKind::App => reopen(&self.path),
            _ => {
                let mut command = waiting(r#"exec "$@""#);
                command.arg(&self.path);
                command
            }
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn().map(drop)
    }
}

// A shell that waits for this process to end, then runs `then` with the arguments added later.
fn waiting(then: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(format!(
            r#"pid=$1; shift; while kill -0 "$pid" 2>/dev/null; do /bin/sleep 0.1; done; {then}"#
        ))
        .arg("sh")
        .arg(std::process::id().to_string());
    command
}

fn reopen(bundle: &Path) -> Command {
    let mut command = waiting(r#"exec /usr/bin/open -n "$@""#);
    command.arg(bundle);
    for (name, value) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("KG_") {
            let mut pair = name;
            pair.push("=");
            pair.push(value);
            command.arg("--env").arg(pair);
        }
    }
    command
}

// The Windows setup cannot replace a kg.exe that is still running, so a waiter runs it after
// this process has ended. The waiter gets its inputs from the environment, so no `KG_` variable
// reaches kagan's own children.
const WINDOWS_WAIT: &str = "Wait-Process -Id $env:KAGAN_UPDATE_PID -Timeout 120 -ErrorAction SilentlyContinue; Start-Process -FilePath $env:KAGAN_UPDATE_SETUP -ArgumentList $env:KAGAN_UPDATE_ARGS";

fn windows_setup(setup: &Path, restart: bool) -> Command {
    let mut command = Command::new(powershell());
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            WINDOWS_WAIT,
        ])
        .env("KAGAN_UPDATE_PID", std::process::id().to_string())
        .env("KAGAN_UPDATE_SETUP", setup)
        .env("KAGAN_UPDATE_ARGS", if restart { "/P /R" } else { "/P" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // CREATE_NO_WINDOW: the waiter needs no console window of its own.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

// PowerShell outside `PATH`: a writable folder early in `PATH` must not supply the waiter.
fn powershell() -> PathBuf {
    const FALLBACK: &str = r"C:\Windows";
    let root = std::env::var_os("SystemRoot")
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .filter(|root| root.is_absolute());
    root.unwrap_or_else(|| PathBuf::from(FALLBACK))
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

#[must_use]
pub fn bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension()? == "app")
        .then(|| app.to_path_buf())
}

// The cask moves the bundle into an Applications folder and keeps its receipt in the Caskroom.
fn cask(app: &Path, brew: &[PathBuf]) -> bool {
    brew.iter().any(|prefix| {
        app.starts_with(prefix)
            || (prefix.join("Caskroom/kagan").is_dir()
                && app.file_name().is_some_and(|name| name == "kagan.app")
                && app
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|folder| folder == "Applications"))
    })
}

// The Windows installer stages in a private kagan-owned folder, never in shared `%TEMP%`.
fn updates_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("kagan")
        .join("updates")
}

#[cfg(unix)]
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the updates folder is not private",
            ));
        }
        Ok(_) => {}
    }
    std::fs::create_dir_all(dir)
}

fn sweep(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(".kagan-update-")
        {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            #[cfg(unix)]
            if !owned_dir(&path) {
                continue;
            }
            let _ = std::fs::remove_dir_all(&path);
        } else if kind.is_file() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// A folder staging leftovers are swept from may be shared: never follow a planted link.
#[cfg(unix)]
fn owned_dir(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    // SAFETY: geteuid only reads this process's credential and cannot fail.
    let owner = unsafe { libc::geteuid() };
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir() && meta.uid() == owner)
}

#[cfg(target_os = "macos")]
fn unpack(bytes: &[u8], into: &Path) -> io::Result<()> {
    tar::Archive::new(flate2::read::GzDecoder::new(bytes)).unpack(into)
}

#[cfg(not(target_os = "macos"))]
fn unpack(_: &[u8], _: &Path) -> io::Result<()> {
    Err(io::Error::other("an .app update needs macOS"))
}

#[cfg(target_os = "macos")]
fn swap(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both pointers are NUL-terminated paths that outlive the call, and renamex_np only
    // reads them.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "macos"))]
fn swap(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::other("an .app update needs macOS"))
}

#[cfg(test)]
#[path = "install_test.rs"]
mod tests;
