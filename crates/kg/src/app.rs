use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use async_channel::Receiver;
use gpui::QuitMode;

use crate::data_folder::{data_dir_from_env, lock_data_dir, non_empty};
use crate::socket;
use crate::{Cli, Command};

mod requests;

use requests::{AppHost, Request, refuse_requests, serve_requests};

struct Opened {
    _subscription: gpui::Subscription,
}
impl gpui::Global for Opened {}

// Offscreen windows need no display, so they run on the headless platform on every OS.
fn desktop(presentation: kg_ui::Presentation) -> gpui::Application {
    match presentation {
        kg_ui::Presentation::Offscreen => {
            gpui::Application::with_platform(gpui_fast_platform::current_platform(true))
        }
        kg_ui::Presentation::Window => windowed(),
    }
}

// WebKitGTK embeds only in an X11 window, so DISPLAY with an x11 allowed GDK_BACKEND forces X11;
// Wayland-only GDK_BACKEND stays Wayland, XWayland drops inherited GDK_SCALE, and KG_SCALE overrides it.
#[cfg(any(test, target_os = "linux"))]
fn gdk_allows_x11(value: Option<&OsStr>) -> bool {
    let Some(value) = value.and_then(|value| value.to_str()) else {
        return true;
    };
    let mut tokens = value
        .split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .peekable();
    tokens.peek().is_none() || tokens.any(|token| token.eq_ignore_ascii_case("x11") || token == "*")
}

#[cfg(any(test, target_os = "linux"))]
fn force_x11(display: Option<&OsStr>, gdk: Option<&OsStr>) -> bool {
    display.is_some_and(|value| !value.is_empty()) && gdk_allows_x11(gdk)
}

#[cfg(any(test, target_os = "linux"))]
fn scale_override(value: Option<&OsStr>) -> Option<&str> {
    let value = value?.to_str()?.trim();
    let scale = value.parse::<f32>().ok()?;
    (scale.is_normal() && scale > 0.0).then_some(value)
}

#[cfg(any(test, target_os = "linux"))]
fn drop_gdk_scale(
    wayland_display: Option<&OsStr>,
    gdk_scale: Option<&OsStr>,
    kg_scale: Option<&OsStr>,
) -> bool {
    let gdk_scale = gdk_scale.filter(|value| !value.is_empty());
    if gdk_scale.is_none() {
        return false;
    }
    if scale_override(kg_scale).is_some() {
        return true;
    }
    let inherited = gdk_scale
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            let value = value.trim();
            !value.is_empty() && value != "1"
        });
    wayland_display.is_some_and(|value| !value.is_empty()) && inherited
}

#[cfg(target_os = "linux")]
fn prepare_window_env() {
    if !force_x11(
        std::env::var_os("DISPLAY").as_deref(),
        std::env::var_os("GDK_BACKEND").as_deref(),
    ) {
        return;
    }
    let kg_scale = std::env::var_os("KG_SCALE");
    let drop_scale = drop_gdk_scale(
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("GDK_SCALE").as_deref(),
        kg_scale.as_deref(),
    );
    let scale = scale_override(kg_scale.as_deref())
        .filter(|_| std::env::var_os("GPUI_X11_SCALE_FACTOR").is_none_or(|value| value.is_empty()));
    // SAFETY: called once at the start of app::run while the process is still single-threaded, before any worker, signal, or UI threads are spawned.
    unsafe {
        if drop_scale {
            std::env::remove_var("GDK_SCALE");
        }
        if let Some(scale) = scale {
            std::env::set_var("GPUI_X11_SCALE_FACTOR", scale);
        }
    }
}

#[cfg(target_os = "linux")]
fn windowed() -> gpui::Application {
    let force = force_x11(
        std::env::var_os("DISPLAY").as_deref(),
        std::env::var_os("GDK_BACKEND").as_deref(),
    );
    let modes = if force {
        gpui::WindowingModes::X11 | gpui::WindowingModes::HEADLESS
    } else {
        gpui::WindowingModes::all()
    };
    gpui_fast_platform::linux(modes)
}

#[cfg(not(target_os = "linux"))]
fn windowed() -> gpui::Application {
    gpui_fast_platform::application()
}

struct HostSetup {
    data_dir: PathBuf,
    location: OsString,
    cli: PathBuf,
    incoming: Receiver<Request>,
}

struct SocketCleanup {
    #[cfg(unix)]
    path: PathBuf,
}

impl SocketCleanup {
    fn new(location: &OsStr) -> Self {
        #[cfg(unix)]
        let path = PathBuf::from(location);
        #[cfg(not(unix))]
        let _ = location;
        Self {
            #[cfg(unix)]
            path,
        }
    }
}

impl Drop for SocketCleanup {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

fn prepare(host_port: Option<u16>) -> Result<(HostSetup, SocketCleanup, std::fs::File)> {
    let data_dir = data_dir_from_env()?;
    let data_folder = lock_data_dir(&data_dir)?;
    let location = socket::location()?;
    let Some(listener) = socket::open(&location).context("cannot open the kg socket")? else {
        anyhow::bail!(
            "an app is already listening on {}",
            Path::new(&location).display()
        );
    };
    let cleanup = SocketCleanup::new(&location);
    let (requests, incoming) = async_channel::unbounded::<Request>();
    #[cfg(unix)]
    {
        let requests = requests.clone();
        crate::signal::install(move || {
            let (reply, _) = async_channel::bounded(1);
            let _ = requests.send_blocking(Request::Dispatch {
                op: Box::new(kg_domain::Op::Window(kg_domain::WindowOp::Quit)),
                requester: None,
                reply,
            });
        })
        .context("cannot install signal handler")?;
    }
    let host: Arc<dyn socket::v1::Host> = Arc::new(AppHost { requests });
    let port = match host_port {
        Some(port) => Some(port),
        None => match non_empty(std::env::var_os("KG_HOST_PORT")) {
            Some(port) => Some(
                port.to_str()
                    .context("KG_HOST_PORT must be UTF-8")?
                    .parse()
                    .context("KG_HOST_PORT must be a port from 0 to 65535")?,
            ),
            None => None,
        },
    };
    if let Some(port) = port {
        let addr = socket::host_listener::start(&data_dir, port, Arc::clone(&host))
            .context("cannot start the loopback listener")?;
        eprintln!("kg: host protocol listening on {addr}");
    }
    socket::serve_host(listener, host);
    let cli = std::env::current_exe()?;
    kg_process::warm_user_path();
    Ok((
        HostSetup {
            data_dir,
            location,
            cli,
            incoming,
        },
        cleanup,
        data_folder,
    ))
}

pub(crate) fn run(
    presentation: kg_ui::Presentation,
    safe_mode: bool,
    open_window: bool,
) -> Result<()> {
    run_with_host_port(presentation, safe_mode, None, open_window)
}

pub(crate) fn run_with_host_port(
    presentation: kg_ui::Presentation,
    safe_mode: bool,
    host_port: Option<u16>,
    open_window: bool,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    if presentation == kg_ui::Presentation::Window {
        prepare_window_env();
    }
    let (setup, _cleanup, _data_folder) = prepare(host_port)?;
    #[cfg(unix)]
    let quit_socket_path = PathBuf::from(&setup.location);
    let app = desktop(presentation)
        .with_assets(kg_ui::Assets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| {
        // Before the workspace opens there is no window to show, only the start failure.
        if !cx.has_global::<Opened>() {
            return;
        }
        let task = kg_ui::open_window(cx);
        cx.spawn(async move |_| {
            if let Err(error) = task.await {
                eprintln!("kg: {error}");
            }
        })
        .detach();
    });
    app.run(move |cx| {
        kg_ui::set_presentation(cx, presentation);
        #[cfg(target_os = "macos")]
        crate::icon::install();
        #[cfg(unix)]
        cx.on_app_quit(move |_| {
            let _ = std::fs::remove_file(&quit_socket_path);
            async {}
        })
        .detach();
        cx.spawn(async move |cx| {
            run_session(setup, safe_mode, open_window, cx).await;
        })
        .detach();
    });
    Ok(())
}

pub(crate) fn run_headless(safe_mode: bool, host_port: Option<u16>) -> Result<()> {
    let (setup, _cleanup, _data_folder) = prepare(host_port)?;
    let HostSetup {
        data_dir,
        location,
        cli,
        incoming,
    } = setup;
    let runtime = kg_core::tokio_runtime();
    let workspace = futures::executor::block_on(kg_core::open_workspace(
        data_dir,
        cli,
        Some(location),
        runtime.clone(),
    ))?;
    let plugins = if safe_mode {
        kg_plugins::init_safe_mode(workspace.clone(), runtime.clone())
    } else {
        kg_plugins::init(workspace.clone(), runtime.clone())
    };
    runtime
        .spawn(async move {
            if let Err(error) = plugins.await {
                eprintln!("kg: plugins: {error}");
            }
        })
        .detach();
    serve_requests(&incoming, &workspace, &runtime, true);
    if let Some(host) = kg_plugins::PluginHost::try_global(&()) {
        futures::executor::block_on(host.quit());
    }
    workspace.end_programs();
    Ok(())
}

async fn run_session(
    setup: HostSetup,
    safe_mode: bool,
    open_window: bool,
    cx: &mut gpui::AsyncApp,
) {
    let HostSetup {
        data_dir,
        location,
        cli,
        incoming,
    } = setup;
    let runtime = kg_core::tokio_runtime();
    let open_runtime = runtime.clone();
    let workspace = match kg_core::open_workspace(data_dir, cli, Some(location), open_runtime).await
    {
        Ok(workspace) => workspace,
        Err(error) => {
            eprintln!("kg: {error}");
            cx.update(|cx| {
                let shown = kg_ui::show_start_failure(error.to_string(), cx);
                cx.spawn(async move |cx| {
                    if let Err(shown) = shown.await {
                        eprintln!("kg: {shown}");
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
            });
            if refuse_requests(incoming, error).await {
                cx.update(|cx| cx.quit());
            }
            return;
        }
    };
    let request_workspace = workspace.clone();
    let request_runtime = runtime.clone();
    let plugins = cx.update(|cx| {
        kg_kit::init(cx);
        kg_ui::HostClient::install_in_process(cx, workspace.clone());
        kg_ui::init(cx);
        let subscription =
            kg_ui::HostClient::global(cx).subscribe_workspace_app(cx, |event, cx| {
                if matches!(event, kg_core::WorkspaceEvent::Open) {
                    let task = kg_ui::open_window(cx);
                    cx.spawn(async move |_| {
                        if let Err(error) = task.await {
                            eprintln!("kg: {error}");
                        }
                    })
                    .detach();
                }
            });
        cx.set_global(Opened {
            _subscription: subscription,
        });
        let plugins = if safe_mode {
            kg_plugins::init_safe_mode(workspace.clone(), runtime.clone())
        } else {
            kg_plugins::init(workspace.clone(), runtime.clone())
        };
        if let Some(host) = kg_plugins::PluginHost::try_global(cx) {
            cx.on_app_quit(move |_| {
                let host = host.clone();
                async move {
                    host.quit().await;
                }
            })
            .detach();
        }
        kg_ui::plugins_ready(cx);
        if open_window {
            let task = kg_ui::open_window(cx);
            cx.spawn(async move |_| {
                if let Err(error) = task.await {
                    eprintln!("kg: {error}");
                }
            })
            .detach();
        }
        plugins
    });
    cx.spawn(async move |_| {
        if let Err(error) = plugins.await {
            eprintln!("kg: plugins: {error}");
        }
    })
    .detach();
    std::thread::spawn(move || {
        serve_requests(&incoming, &request_workspace, &request_runtime, false);
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchMode {
    Headless,
    Offscreen,
    Window,
    Socket,
}

pub(crate) fn launch_mode(cli: &Cli, no_app_listening: impl FnOnce() -> bool) -> LaunchMode {
    if cli.launch.headless {
        LaunchMode::Headless
    } else if cli.launch.offscreen {
        LaunchMode::Offscreen
    } else if (cli.safe_mode && cli.command.is_none()) || (opens_desktop(cli) && no_app_listening())
    {
        LaunchMode::Window
    } else {
        LaunchMode::Socket
    }
}

fn opens_desktop(cli: &Cli) -> bool {
    cli.connect.is_none()
        && !cli.launch.headless
        && std::env::var_os("KG_NO_START").is_none_or(|value| value.is_empty())
        && match &cli.command {
            None => true,
            Some(Command::Op(op)) => matches!(**op, kg_domain::Op::Open),
            Some(_) => false,
        }
}

pub(crate) fn no_app_listening() -> bool {
    let Ok(location) = socket::location() else {
        return false;
    };
    match socket::Client::open(&location) {
        Ok(_) => false,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => false,
        Err(_) => true,
    }
}

#[cfg(test)]
#[path = "app_test.rs"]
mod tests;

#[cfg(test)]
mod launch_tests {
    use clap::Parser as _;

    use super::{Cli, LaunchMode, launch_mode};

    fn mode(args: &[&str], no_app_listening: bool) -> LaunchMode {
        let cli = Cli::try_parse_from(args).unwrap_or_else(|error| panic!("{error}"));
        launch_mode(&cli, || no_app_listening)
    }

    #[test]
    fn interactive_launches_open_a_window_when_no_app_is_listening() {
        assert_eq!(mode(&["kg"], true), LaunchMode::Window);
        assert_eq!(mode(&["kg", "open"], true), LaunchMode::Window);
        assert_eq!(mode(&["kg", "--json", "open"], true), LaunchMode::Window);
        assert_eq!(mode(&["kg"], false), LaunchMode::Socket);
        assert_eq!(mode(&["kg", "project", "list"], true), LaunchMode::Socket);
        assert_eq!(mode(&["kg", "--offscreen"], true), LaunchMode::Offscreen);
        assert_eq!(mode(&["kg", "--headless"], true), LaunchMode::Headless);
    }
}
