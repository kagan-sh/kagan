use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use async_channel::Receiver;
use gpui::QuitMode;

use crate::data_folder::{data_dir_from_env, lock_data_dir, non_empty};
use crate::socket;

mod requests;

use requests::{AppHost, Request, handle_request, refuse_requests};

struct Opened;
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
use std::ffi::OsStr;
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

pub(crate) fn run(presentation: kg_ui::Presentation, safe_mode: bool) -> Result<()> {
    run_with_host_port(presentation, safe_mode, None)
}

pub(crate) fn run_with_host_port(
    presentation: kg_ui::Presentation,
    safe_mode: bool,
    host_port: Option<u16>,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    if presentation == kg_ui::Presentation::Window {
        prepare_window_env();
    }
    let data_dir = data_dir_from_env()?;
    let _data_folder = lock_data_dir(&data_dir)?;
    let location = socket::location()?;
    #[cfg(unix)]
    let socket_path = std::path::PathBuf::from(&location);
    let Some(listener) = socket::open(&location).context("cannot open the kg socket")? else {
        anyhow::bail!(
            "an app is already listening on {}",
            Path::new(&location).display()
        );
    };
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
    #[cfg(unix)]
    let quit_socket_path = socket_path.clone();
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
            run_session(data_dir, cli, location, incoming, safe_mode, cx).await;
        })
        .detach();
    });
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(socket_path);
    }
    Ok(())
}

async fn run_session(
    data_dir: PathBuf,
    cli: PathBuf,
    location: OsString,
    incoming: Receiver<Request>,
    safe_mode: bool,
    cx: &mut gpui::AsyncApp,
) {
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
            refuse_requests(incoming, error, cx).await;
            return;
        }
    };
    let (_open_window, plugins) = cx.update(|cx| {
        cx.set_global(Opened);
        kg_kit::init(cx);
        kg_ui::HostClient::install_in_process(cx, workspace.clone());
        kg_ui::init(cx);
        let open_window = kg_ui::HostClient::global(cx).subscribe_workspace_app(cx, |event, cx| {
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
        (open_window, plugins)
    });
    cx.spawn(async move |_| {
        if let Err(error) = plugins.await {
            eprintln!("kg: plugins: {error}");
        }
    })
    .detach();
    while let Ok(request) = incoming.recv().await {
        handle_request(request, cx).await;
    }
}

#[cfg(test)]
#[path = "app_test.rs"]
mod tests;
