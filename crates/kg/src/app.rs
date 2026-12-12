use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::pin::pin;

use anyhow::{Context as _, Result};
use async_channel::{Receiver, Sender};
use futures::executor::block_on;
use futures::future::{Either, select};
use gpui_kit::QuitMode;
use kg_domain::{Op, OpError, OpResult};

use crate::socket;

const LOCK_FILE: &str = "kagan.lock";
const PID_FILE: &str = "kagan.pid";

type Request = (Op, kg_core::Requester, Sender<Result<OpResult, OpError>>);

struct Opened;
impl gpui_kit::Global for Opened {}

// Offscreen windows need no display, so they run on the headless platform on every OS.
fn desktop(presentation: kg_ui::Presentation) -> gpui_kit::Application {
    match presentation {
        kg_ui::Presentation::Offscreen => {
            gpui_kit::Application::with_platform(gpui_kit::platform::current_platform(true))
        }
        kg_ui::Presentation::Window => windowed(),
    }
}

// WebKitGTK embeds only in an X11 window. When `DISPLAY` is set, including XWayland, the
// window uses X11 so the browser can sit in it, unless `GDK_BACKEND` names Wayland first.
// With no X11 display the window stays on Wayland or headless, and opening a page says that it needs X11.
#[cfg(any(test, target_os = "linux"))]
fn gdk_names_wayland(value: Option<&OsString>) -> bool {
    value
        .and_then(|value| value.to_str())
        .and_then(|value| value.split(',').next())
        .is_some_and(|first| first.trim().eq_ignore_ascii_case("wayland"))
}

#[cfg(any(test, target_os = "linux"))]
fn force_x11(display: Option<&OsString>, gdk: Option<&OsString>) -> bool {
    display.is_some_and(|value| !value.is_empty()) && !gdk_names_wayland(gdk)
}

#[cfg(target_os = "linux")]
fn windowed() -> gpui_kit::Application {
    let force = force_x11(
        std::env::var_os("DISPLAY").as_ref(),
        std::env::var_os("GDK_BACKEND").as_ref(),
    );
    let modes = if force {
        gpui_kit::WindowingModes::X11 | gpui_kit::WindowingModes::HEADLESS
    } else {
        gpui_kit::WindowingModes::all()
    };
    gpui_kit::platform::linux(modes)
}

#[cfg(not(target_os = "linux"))]
fn windowed() -> gpui_kit::Application {
    gpui_kit::application()
}

/// The data folder: `KG_DATA_DIR`, else `HOME/.kagan`, else `USERPROFILE/.kagan`.
pub(crate) fn data_dir_from_env() -> Result<PathBuf> {
    data_dir_of(
        std::env::var_os("KG_DATA_DIR"),
        std::env::var_os("HOME"),
        std::env::var_os("USERPROFILE"),
    )
}

pub(crate) fn data_dir_of(
    data: Option<OsString>,
    home: Option<OsString>,
    profile: Option<OsString>,
) -> Result<PathBuf> {
    if let Some(dir) = socket::non_empty(data) {
        return Ok(PathBuf::from(dir));
    }
    let home = socket::non_empty(home)
        .or_else(|| socket::non_empty(profile))
        .context("HOME or USERPROFILE is not set")?;
    Ok(Path::new(&home).join(".kagan"))
}

/// Holds a data folder for one app. A second app on the same folder would run the same threads
/// again and write the same database, so it is refused. The lock ends when the app exits.
/// The lock file itself is never read: Windows blocks reads of a locked range, so the owner's
/// pid goes in `kagan.pid` beside it.
pub(crate) fn lock_data_dir(data_dir: &Path) -> Result<File> {
    let lock = open_lock(data_dir)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            anyhow::bail!("this data folder is in use by {}", holder_text(data_dir));
        }
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    std::fs::write(data_dir.join(PID_FILE), format!("{}\n", std::process::id()))
        .with_context(|| format!("cannot write {PID_FILE}"))?;
    Ok(lock)
}

/// Who holds a data folder, as `pid N`, or `None` when no app holds it. The lock is released at
/// once when it was free.
pub(crate) fn folder_holder(data_dir: &Path) -> Result<Option<String>> {
    match open_lock(data_dir)?.try_lock() {
        Ok(()) => Ok(None),
        Err(TryLockError::WouldBlock) => Ok(Some(holder_text(data_dir))),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn open_lock(data_dir: &Path) -> Result<File> {
    private_data_folder(data_dir)?;
    let path = data_dir.join(LOCK_FILE);
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))
}

// The folder holds every thread's log, screen text and attachments, so no other local user may
// read it. An existing folder is tightened as well: earlier versions made it with the umask.
#[cfg(unix)]
fn private_data_folder(data_dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data_dir)
        .with_context(|| format!("cannot create {}", data_dir.display()))?;
    let owner = std::fs::metadata(data_dir)
        .with_context(|| format!("cannot read {}", data_dir.display()))?
        .uid();
    if owner != socket::effective_uid() {
        anyhow::bail!(
            "the data folder {} belongs to another user",
            data_dir.display()
        );
    }
    std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("cannot secure {}", data_dir.display()))
}

#[cfg(not(unix))]
fn private_data_folder(data_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(data_dir)
        .with_context(|| format!("cannot create {}", data_dir.display()))
}

fn holder_text(data_dir: &Path) -> String {
    std::fs::read_to_string(data_dir.join(PID_FILE))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| text.parse::<u32>().is_ok())
        .map_or_else(|| "another kagan app".into(), |pid| format!("pid {pid}"))
}

pub(crate) fn run(presentation: kg_ui::Presentation) -> Result<()> {
    let data_dir = data_dir_from_env()?;
    let _data_folder = lock_data_dir(&data_dir)?;
    let location = socket::location()?;
    let Some(listener) = socket::open(&location).context("cannot open the kg socket")? else {
        anyhow::bail!(
            "an app is already listening on {}",
            Path::new(&location).display()
        );
    };
    let (requests, incoming) = async_channel::unbounded::<Request>();
    socket::serve(listener, move |op, gone, waiting| {
        let (reply, replied) = async_channel::bounded(1);
        let (questions, asked) = async_channel::unbounded();
        let requester = kg_core::Requester::new(gone.clone()).waiting_on(questions);
        requests
            .send_blocking((op, requester, reply))
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?;
        wait_for_reply(&asked, &replied, waiting)
    });
    let cli = std::env::current_exe()?;
    kg_process::warm_user_path();
    let components = component_catalog()?;
    let app = desktop(presentation)
        .with_assets(kg_ui::Assets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| {
        // Before the workspace opens there is no window to show, only the start failure.
        if !cx.has_global::<Opened>() {
            return;
        }
        if let Err(error) = kg_ui::open_window(cx) {
            eprintln!("kg: {error}");
        }
    });
    app.run(move |cx| {
        kg_ui::set_presentation(cx, presentation);
        #[cfg(target_os = "macos")]
        crate::icon::install();
        let open = kg_core::Workspace::open(data_dir, cli, Some(location), cx);
        cx.spawn(async move |cx| {
            if let Err(error) = open.await {
                eprintln!("kg: {error}");
                cx.update(|cx| {
                    if let Err(shown) = kg_ui::show_start_failure(error.to_string(), cx) {
                        eprintln!("kg: {shown}");
                        cx.quit();
                    }
                });
                while let Ok((_, _, reply)) = incoming.recv().await {
                    // The client may have hung up already.
                    let _ = reply.send(Err(error.clone())).await;
                }
                return;
            }
            let (_open_window, plugins) = cx.update(|cx| {
                cx.set_global(Opened);
                gpui_kit::init(cx);
                kg_ui::init(cx);
                let open_window = cx.subscribe(&kg_core::Workspace::global(cx), |_, event, cx| {
                    if matches!(event, kg_core::WorkspaceEvent::Open)
                        && let Err(error) = kg_ui::open_window(cx)
                    {
                        eprintln!("kg: {error}");
                    }
                });
                (open_window, kg_plugins::init(cx, components))
            });
            if let Err(error) = plugins.await {
                eprintln!("kg: plugins: {error}");
            }
            cx.update(kg_ui::plugins_ready);
            while let Ok((op, requester, reply)) = incoming.recv().await {
                let task =
                    cx.update(|cx| kg_core::Workspace::dispatch_for(op, Some(requester), cx));
                cx.spawn(async move |_| reply.send(task.await).await)
                    .detach();
            }
        })
        .detach();
    });
    Ok(())
}

// Passes each question the op puts to the person to `waiting`, until the op replies.
fn wait_for_reply(
    asked: &Receiver<String>,
    replied: &Receiver<Result<OpResult, OpError>>,
    waiting: &mut dyn FnMut(&str),
) -> Result<OpResult, OpError> {
    let dropped = || OpError::Failed("kagan dropped the request".into());
    block_on(async {
        loop {
            match select(pin!(asked.recv()), pin!(replied.recv())).await {
                Either::Left((Ok(question), _)) => waiting(&question),
                Either::Left((Err(_), _)) => break,
                Either::Right((reply, _)) => return reply.unwrap_or_else(|_| Err(dropped())),
            }
        }
        replied.recv().await.unwrap_or_else(|_| Err(dropped()))
    })
}

fn component_catalog() -> Result<gpui_shell::FrozenComponentRegistry> {
    let mut registry = gpui_shell::components::registry()
        .context("cannot build the gpui-component catalog")?
        .with_window_opener(open_plugin_window);
    kg_ui::register_components(&mut registry).context("cannot register kagan components")?;
    registry
        .freeze()
        .context("cannot freeze the component catalog")
}

// gpui-component overlays locate their host with `window.root::<Root>()` and panic
// when the runtime roots the window at anything else.
fn open_plugin_window(
    cx: &mut gpui_shell::gpui::App,
    options: gpui_shell::gpui::WindowOptions,
    build: &mut dyn FnMut(
        &mut gpui_shell::gpui::Window,
        &mut gpui_shell::gpui::App,
    ) -> gpui_shell::gpui::AnyView,
) -> gpui_shell::anyhow::Result<gpui_shell::gpui::AnyWindowHandle> {
    use gpui_shell::gpui::AppContext as _;

    let options = kg_ui::prepare_window(options, cx);
    let handle = cx.open_window(options, |window, cx| {
        let inner = build(window, cx);
        cx.new(|cx| gpui_kit::component::Root::new(inner, window, cx))
    })?;
    Ok(handle.into())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::{force_x11, gdk_names_wayland};

    fn os(value: &str) -> OsString {
        OsString::from(value)
    }

    #[test]
    fn display_without_gdk_keeps_x11_for_the_page() {
        assert!(force_x11(Some(os(":0")).as_ref(), None));
        assert!(force_x11(Some(os(":0")).as_ref(), Some(os("x11")).as_ref()));
        assert!(force_x11(Some(os(":0")).as_ref(), Some(os("")).as_ref()));
    }

    #[test]
    fn gdk_wayland_first_keeps_the_wayland_window() {
        assert!(!force_x11(
            Some(os(":0")).as_ref(),
            Some(os("wayland")).as_ref()
        ));
        assert!(!force_x11(
            Some(os(":0")).as_ref(),
            Some(os("WAYLAND")).as_ref()
        ));
        assert!(!force_x11(
            Some(os(":0")).as_ref(),
            Some(os(" wayland ")).as_ref()
        ));
        assert!(!force_x11(
            Some(os(":0")).as_ref(),
            Some(os("wayland,x11")).as_ref()
        ));
    }

    #[test]
    fn gdk_x11_first_keeps_x11_for_the_page() {
        assert!(force_x11(
            Some(os(":0")).as_ref(),
            Some(os("x11,wayland")).as_ref()
        ));
    }

    #[test]
    fn no_display_never_forces_x11() {
        assert!(!force_x11(None, None));
        assert!(!force_x11(Some(os("")).as_ref(), None));
        assert!(!force_x11(None, Some(os("x11")).as_ref()));
        assert!(!force_x11(None, Some(os("wayland")).as_ref()));
    }

    #[test]
    fn gdk_wayland_names_only_wayland_first() {
        assert!(gdk_names_wayland(Some(os("wayland")).as_ref()));
        assert!(!gdk_names_wayland(None));
        assert!(!gdk_names_wayland(Some(os("")).as_ref()));
        assert!(!gdk_names_wayland(Some(os("x11")).as_ref()));
        assert!(!gdk_names_wayland(Some(os("x11,wayland")).as_ref()));
    }

    #[test]
    fn catalog_includes_gpui_component_and_kagan() {
        let catalog = super::component_catalog().unwrap();
        let names: Vec<_> = catalog
            .descriptors()
            .map(gpui_shell::ComponentDescriptor::name)
            .collect();
        for name in ["Spinner", "ThreadTitle", "ThreadStatus", "Markdown"] {
            assert!(names.contains(&name), "{name} missing from {names:?}");
        }
        assert!(catalog.initializer().is_some());
        assert!(catalog.window_opener().is_some());
    }
}
