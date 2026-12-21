use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use async_channel::{Receiver, Sender};
use futures::executor::block_on;
use futures::future::{Either, select};
use gpui::QuitMode;
use kg_core::{CoreEventSubscription, private_data_folder};
use kg_domain::{Op, OpError, OpResult, ThreadId};
use kg_protocol::{AnswerTarget, GridSnapshot, PROTOCOL_VERSION, ServerHello};
use serde_json::Value;

use crate::socket;

const LOCK_FILE: &str = "kagan.lock";
const PID_FILE: &str = "kagan.pid";

enum Request {
    Dispatch {
        op: Op,
        requester: Option<kg_core::Requester>,
        reply: Sender<Result<OpResult, OpError>>,
    },
    Snapshot {
        reply: Sender<Result<socket::v1::HostSnapshot, OpError>>,
    },
    Subscribe {
        reply: Sender<Result<CoreEventSubscription, OpError>>,
    },
    Grid {
        thread_id: ThreadId,
        reply: Sender<Option<GridSnapshot>>,
    },
    PersonAnswer {
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
        reply: Sender<Result<OpResult, OpError>>,
    },
}

struct AppHost {
    requests: Sender<Request>,
}

impl AppHost {
    fn request<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, OpError>>) -> Request,
    ) -> Result<T, OpError>
    where
        T: Send + 'static,
    {
        let (reply, replied) = async_channel::bounded(1);
        self.requests
            .send_blocking(build(reply))
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?;
        replied
            .recv_blocking()
            .map_err(|_| OpError::Failed("kagan dropped the request".into()))?
    }
}

impl socket::v1::Host for AppHost {
    fn hello(&self) -> ServerHello {
        ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: format!("kagan-{}", std::process::id()),
            version: env!("CARGO_PKG_VERSION").into(),
            capabilities: vec![
                "dispatch".into(),
                "snapshot".into(),
                "subscribe".into(),
                "grid".into(),
                "person_answer".into(),
            ],
        }
    }

    fn snapshot(&self) -> Result<socket::v1::HostSnapshot, OpError> {
        self.request(|reply| Request::Snapshot { reply })
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        self.request(|reply| Request::Subscribe { reply })
    }

    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
    ) -> Result<OpResult, OpError> {
        let (reply, replied) = async_channel::bounded(1);
        let (questions, asked) = async_channel::unbounded();
        let requester = kg_core::Requester::new(gone.clone()).waiting_on(questions);
        self.requests
            .send_blocking(Request::Dispatch {
                op,
                requester: Some(requester),
                reply,
            })
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?;
        wait_for_reply(&asked, &replied, waiting)
    }

    fn grid(&self, thread_id: &ThreadId) -> Option<GridSnapshot> {
        let (reply, replied) = async_channel::bounded(1);
        self.requests
            .send_blocking(Request::Grid {
                thread_id: thread_id.clone(),
                reply,
            })
            .ok()?;
        replied.recv_blocking().ok().flatten()
    }

    fn answer(
        &self,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, OpError> {
        self.request(|reply| Request::PersonAnswer {
            target,
            option_id,
            fields,
            reply,
        })
    }

    fn ui_reply(
        &self,
        _job_id: u64,
        _result: kg_protocol::FrameResult<Value>,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Failed("no ui job is waiting".into()))
    }
}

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

fn holder_text(data_dir: &Path) -> String {
    std::fs::read_to_string(data_dir.join(PID_FILE))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| text.parse::<u32>().is_ok())
        .map_or_else(|| "another kagan app".into(), |pid| format!("pid {pid}"))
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
                op: Op::Window(kg_domain::WindowOp::Quit),
                requester: None,
                reply,
            });
        })
        .context("cannot install signal handler")?;
    }
    let host: Arc<dyn socket::v1::Host> = Arc::new(AppHost {
        requests: requests.clone(),
    });
    let port = match host_port {
        Some(port) => Some(port),
        None => match socket::non_empty(std::env::var_os("KG_HOST_PORT")) {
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

async fn refuse_requests(incoming: Receiver<Request>, error: OpError, cx: &mut gpui::AsyncApp) {
    while let Ok(request) = incoming.recv().await {
        match request {
            Request::Dispatch { op, reply, .. } => {
                if matches!(op, Op::Window(kg_domain::WindowOp::Quit)) {
                    let _ = reply.send(Ok(OpResult::Done)).await;
                    cx.update(|cx| cx.quit());
                    return;
                }
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Snapshot { reply } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Subscribe { reply } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Grid { reply, .. } => {
                let _ = reply.send(None).await;
            }
            Request::PersonAnswer { reply, .. } => {
                let _ = reply.send(Err(error.clone())).await;
            }
        }
    }
}

async fn handle_request(request: Request, cx: &mut gpui::AsyncApp) {
    match request {
        Request::Dispatch {
            op,
            requester,
            reply,
        } => {
            let task = cx.update(|cx| kg_core::Workspace::dispatch_for(op, requester, cx));
            cx.spawn(async move |_| {
                let _ = reply.send(task.await).await;
            })
            .detach();
        }
        Request::Snapshot { reply } => {
            let (workspace, pending) = cx.update(|cx| {
                let workspace = kg_core::Workspace::global(cx);
                let workspace = workspace.read(cx);
                (
                    workspace.snapshot(cx),
                    workspace.active_pending_interactions(),
                )
            });
            cx.spawn(async move |_| {
                let pending = pending.await.unwrap_or_default();
                let _ = reply
                    .send(Ok(socket::v1::HostSnapshot { workspace, pending }))
                    .await;
            })
            .detach();
        }
        Request::Subscribe { reply } => {
            let events = cx.update(|cx| kg_core::Workspace::global(cx).read(cx).subscribe_events());
            let _ = reply.send(Ok(events)).await;
        }
        Request::Grid { thread_id, reply } => {
            let grid = cx.update(|cx| {
                let workspace = kg_core::Workspace::global(cx);
                let workspace = workspace.read(cx);
                workspace
                    .grid(&thread_id, None)
                    .map(|grid| GridSnapshot::from(&*grid))
            });
            let _ = reply.send(grid).await;
        }
        Request::PersonAnswer {
            target,
            option_id,
            fields,
            reply,
        } => {
            let task = cx.update(|cx| match target {
                AnswerTarget::Thread {
                    thread_id,
                    interaction_id,
                } => kg_core::Workspace::answer_fields(
                    &thread_id,
                    interaction_id,
                    option_id,
                    fields,
                    cx,
                ),
                AnswerTarget::Standalone { interaction_id } => {
                    kg_core::Workspace::answer_standalone(interaction_id, option_id, cx)
                }
            });
            cx.spawn(async move |_| {
                let _ = reply.send(task.await).await;
            })
            .detach();
        }
    }
}

async fn run_session(
    data_dir: PathBuf,
    cli: PathBuf,
    location: OsString,
    incoming: Receiver<Request>,
    safe_mode: bool,
    cx: &mut gpui::AsyncApp,
) {
    let open = cx.update(|cx| kg_core::Workspace::open(data_dir, cli, Some(location), cx));
    if let Err(error) = open.await {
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
    let (_open_window, plugins) = cx.update(|cx| {
        cx.set_global(Opened);
        kg_kit::init(cx);
        kg_ui::init(cx);
        let open_window = cx.subscribe(&kg_core::Workspace::global(cx), |_, event, cx| {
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
            kg_plugins::init_safe_mode(cx)
        } else {
            kg_plugins::init(cx)
        };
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

#[cfg(test)]
#[path = "app_test.rs"]
mod tests;
