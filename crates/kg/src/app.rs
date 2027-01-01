use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use async_channel::Receiver;

use crate::data_folder::{data_dir_from_env, lock_data_dir, non_empty};
use crate::socket;
#[cfg(not(feature = "desktop"))]
use crate::socket::host_listener::ListenerHandle;
use crate::socket::host_listener::{Advertise, Listen};

mod requests;

use requests::{AppHost, Request, serve_requests};

#[cfg(feature = "desktop")]
mod desktop {
    use std::path::PathBuf;

    use anyhow::Result;
    use gpui::QuitMode;

    use super::HostSetup;
    use super::requests::{refuse_requests, serve_requests};

    use crate::socket::host_listener::Listen;
    #[cfg(any(target_os = "linux", test))]
    use std::ffi::OsStr;

    pub(super) struct Opened {
        _subscription: gpui::Subscription,
    }
    impl gpui::Global for Opened {}

    // Offscreen windows need no display, so they run on the headless platform on every OS.
    fn desktop(presentation: kg_ui::Presentation, headless: bool) -> gpui::Application {
        match presentation {
            kg_ui::Presentation::Offscreen => {
                gpui::Application::with_platform(gpui_fast_platform::current_platform(true))
            }
            kg_ui::Presentation::Window => windowed(headless),
        }
    }

    // WebKitGTK embeds only in an X11 window, so DISPLAY with an x11 allowed GDK_BACKEND forces X11;
    // Wayland-only GDK_BACKEND stays Wayland, XWayland drops inherited GDK_SCALE, and KG_SCALE overrides it.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn gdk_allows_x11(value: Option<&OsStr>) -> bool {
        let Some(value) = value.and_then(|value| value.to_str()) else {
            return true;
        };
        let mut tokens = value
            .split(',')
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .peekable();
        tokens.peek().is_none()
            || tokens.any(|token| token.eq_ignore_ascii_case("x11") || token == "*")
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn force_x11(display: Option<&OsStr>, gdk: Option<&OsStr>) -> bool {
        display.is_some_and(|value| !value.is_empty()) && gdk_allows_x11(gdk)
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn scale_override(value: Option<&OsStr>) -> Option<&str> {
        let value = value?.to_str()?.trim();
        let scale = value.parse::<f32>().ok()?;
        (scale.is_normal() && scale > 0.0).then_some(value)
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn drop_gdk_scale(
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
        let scale = scale_override(kg_scale.as_deref()).filter(|_| {
            std::env::var_os("GPUI_X11_SCALE_FACTOR").is_none_or(|value| value.is_empty())
        });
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
    fn windowed(_headless: bool) -> gpui::Application {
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
    fn windowed(headless: bool) -> gpui::Application {
        let app = gpui_fast_platform::application();
        #[cfg(target_os = "macos")]
        let app = if headless {
            app.with_windowing(gpui::WindowingRequest::Headless)
        } else {
            app
        };
        #[cfg(not(target_os = "macos"))]
        let _ = headless;
        app
    }

    fn open_window_soon(cx: &mut gpui::App) {
        let task = kg_ui::open_window(cx);
        cx.spawn(async move |_| {
            if let Err(error) = task.await {
                eprintln!("kg: {error}");
            }
        })
        .detach();
    }

    fn subscribe_open(cx: &mut gpui::App) -> gpui::Subscription {
        kg_ui::HostClient::global(cx).subscribe_workspace_app(cx, |event, cx| {
            if matches!(event, kg_core::WorkspaceEvent::Open) {
                open_window_soon(cx);
            }
        })
    }

    fn release_remote(client: &kg_client::NoiseClient) {
        for thread in &client.snapshot().threads {
            let _ = client.unsubscribe_thread(thread.id.clone());
        }
        for (thread, terminal) in client.state().grid_keys() {
            let _ = client.unsubscribe_terminal(thread, terminal);
        }
        let _ = client.suspend();
    }

    pub(crate) fn run(
        presentation: kg_ui::Presentation,
        safe_mode: bool,
        open_window: bool,
    ) -> Result<()> {
        run_with_host_port(presentation, safe_mode, None, open_window)
    }

    fn run_app(
        presentation: kg_ui::Presentation,
        headless: bool,
        on_start: impl FnOnce(&mut gpui::App) + 'static,
    ) {
        #[cfg(target_os = "linux")]
        if presentation == kg_ui::Presentation::Window {
            prepare_window_env();
        }
        let app = desktop(presentation, headless)
            .with_assets(kg_ui::Assets)
            .with_quit_mode(QuitMode::Explicit);
        app.on_reopen(|cx| {
            // Before the workspace opens there is no window to show, only the start failure.
            if cx.has_global::<Opened>() {
                open_window_soon(cx);
            }
        });
        app.run(move |cx| {
            kg_ui::set_presentation(cx, presentation);
            #[cfg(target_os = "macos")]
            crate::icon::install();
            on_start(cx);
        });
    }

    fn run_with_host_port(
        presentation: kg_ui::Presentation,
        safe_mode: bool,
        host_port: Option<Listen>,
        open_window: bool,
    ) -> Result<()> {
        let headless = presentation == kg_ui::Presentation::Window && !open_window;
        let (setup, _cleanup, _data_folder) = super::prepare(host_port, None)?;
        #[cfg(unix)]
        let quit_socket_path = PathBuf::from(&setup.location);
        run_app(presentation, headless, move |cx| {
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

    pub(crate) fn run_remote(
        presentation: kg_ui::Presentation,
        config: kg_client::NoiseConfig,
        data_dir: PathBuf,
        alias: String,
    ) {
        run_app(presentation, false, move |cx| {
            cx.spawn(async move |cx| {
                let runtime = kg_core::tokio_runtime();
                let connected = runtime
                    .spawn(async move { kg_client::NoiseClient::connect_noise(config).await })
                    .await;
                match connected {
                    Ok(client) => {
                        cx.update(|cx| {
                            let quit = client.clone();
                            cx.on_app_quit(move |_| {
                                release_remote(&quit);
                                async {}
                            })
                            .detach();
                            kg_kit::init(cx);
                            kg_ui::HostClient::install_remote(cx, client, data_dir, alias.clone());
                            kg_ui::init(cx);
                            let subscription = subscribe_open(cx);
                            cx.set_global(Opened {
                                _subscription: subscription,
                            });
                            open_window_soon(cx);
                        });
                    }
                    Err(error) => {
                        eprintln!("kg: cannot connect to the host: {error}");
                        cx.update(|cx| cx.quit());
                    }
                }
            })
            .detach();
        });
    }

    fn install_updater(workspace: &kg_core::WorkspaceHandle) -> Option<crate::update::Updater> {
        match crate::update::Updater::install(workspace) {
            Ok(updater) => Some(updater),
            Err(error) => {
                eprintln!("kg: updater: {error}");
                None
            }
        }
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
            remote_host,
        } = setup;
        let runtime = kg_core::tokio_runtime();
        let open_runtime = runtime.clone();
        let workspace =
            match kg_core::open_workspace(data_dir, cli, Some(location), open_runtime).await {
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
        let Some(updater) = install_updater(&workspace) else {
            return;
        };
        let request_workspace = workspace.clone();
        let request_runtime = runtime.clone();
        let ui_updater = updater.clone();
        let plugins = cx.update(|cx| {
            kg_kit::init(cx);
            kg_ui::HostClient::install_in_process(cx, workspace.clone());
            kg_ui::init(cx);
            kg_ui::install_updates(cx, std::sync::Arc::new(ui_updater));
            kg_ui::install_remote_control(cx, remote_host);
            let subscription = subscribe_open(cx);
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
                open_window_soon(cx);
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
            serve_requests(
                &incoming,
                &request_workspace,
                &request_runtime,
                false,
                Some(&updater),
            );
        });
    }
}

#[cfg(feature = "desktop")]
pub(crate) use desktop::{run, run_remote};

struct HostSetup {
    data_dir: PathBuf,
    location: OsString,
    cli: PathBuf,
    incoming: Receiver<Request>,
    #[cfg(feature = "desktop")]
    remote_host: Arc<crate::remote_host::LiveRemoteHost>,
    #[cfg(not(feature = "desktop"))]
    listener: Option<ListenerHandle>,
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

fn prepare(
    host_port: Option<Listen>,
    advertise: Option<Advertise>,
) -> Result<(HostSetup, SocketCleanup, std::fs::File)> {
    let data_dir = data_dir_from_env()?;
    let data_folder = lock_data_dir(&data_dir)?;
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
    let location = socket::location()?;
    let Some(listener) = socket::open(&location).context("cannot open the kg socket")? else {
        anyhow::bail!(
            "an app is already listening on {}",
            Path::new(&location).display()
        );
    };
    let cleanup = SocketCleanup::new(&location);
    let auth = Arc::new(socket::v1::HostAuth::load_or_create(data_dir.clone())?);
    let host: Arc<dyn socket::v1::Host> = Arc::new(AppHost {
        requests,
        host_id: auth.host_id().to_string(),
    });
    let listen = match host_port {
        Some(listen) => Some(listen),
        None => match non_empty(std::env::var_os("KG_HOST_PORT")) {
            Some(port) => Some(Listen::Port(
                port.to_str()
                    .context("KG_HOST_PORT must be UTF-8")?
                    .parse()
                    .context("KG_HOST_PORT must be a port from 0 to 65535")?,
            )),
            None => None,
        },
    };
    let initial_listener = if let Some(listen) = listen {
        let advertise_str = advertise.map(|a| a.as_str().to_owned());
        let handle = socket::host_listener::start_stoppable(
            listen,
            Arc::clone(&host),
            Arc::clone(&auth),
            advertise_str,
        )
        .context("cannot start the host listener")?;
        eprintln!("kg: host protocol listening on {}", handle.addr());
        Some(handle)
    } else {
        None
    };
    #[cfg(feature = "desktop")]
    let remote_host = Arc::new(crate::remote_host::LiveRemoteHost::new(
        Arc::clone(&host),
        Arc::clone(&auth),
        initial_listener,
    ));
    #[cfg(feature = "desktop")]
    socket::serve_host_with_auth(listener, host, Some(auth));
    #[cfg(not(feature = "desktop"))]
    let host_listener = initial_listener;
    #[cfg(not(feature = "desktop"))]
    socket::serve_host_with_auth(listener, Arc::clone(&host), Some(Arc::clone(&auth)));
    let cli = std::env::current_exe()?;
    kg_process::warm_user_path();
    Ok((
        HostSetup {
            data_dir,
            location,
            cli,
            incoming,
            #[cfg(feature = "desktop")]
            remote_host,
            #[cfg(not(feature = "desktop"))]
            listener: host_listener,
        },
        cleanup,
        data_folder,
    ))
}

pub(crate) fn run_headless(
    safe_mode: bool,
    host_port: Option<Listen>,
    advertise: Option<Advertise>,
) -> Result<()> {
    let (setup, _cleanup, _data_folder) = prepare(host_port, advertise)?;
    #[cfg(feature = "desktop")]
    let HostSetup {
        data_dir,
        location,
        cli,
        incoming,
        remote_host,
    } = setup;
    #[cfg(feature = "desktop")]
    let _remote_host = remote_host;
    #[cfg(not(feature = "desktop"))]
    let HostSetup {
        data_dir,
        location,
        cli,
        incoming,
        listener,
    } = setup;
    let runtime = kg_core::tokio_runtime();
    let workspace = futures::executor::block_on(kg_core::open_workspace(
        data_dir,
        cli,
        Some(location),
        runtime.clone(),
    ))?;
    #[cfg(feature = "desktop")]
    kg_ui::keymap::install(&workspace);
    let updater = crate::update::Updater::install(&workspace)?;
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
    serve_requests(&incoming, &workspace, &runtime, true, Some(&updater));
    if let Some(host) = kg_plugins::PluginHost::try_global(&()) {
        futures::executor::block_on(host.quit());
    }
    workspace.end_programs();
    #[cfg(not(feature = "desktop"))]
    if let Some(listener) = &listener {
        listener.stop();
    }
    Ok(())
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

#[cfg(all(test, feature = "desktop"))]
use desktop::{drop_gdk_scale, force_x11, gdk_allows_x11, scale_override};

#[cfg(test)]
#[path = "app_test.rs"]
mod tests;
