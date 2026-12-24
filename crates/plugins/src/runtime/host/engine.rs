use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kg_domain::PluginId;
use kg_script::{Script, ScriptError, ScriptErrorKind, thread_cpu_time};
use serde_json::{Map, Value};

use super::bridge::{Bridge, Delivery};
use super::driver::Driver;
use crate::jobs::Jobs;
use crate::manifest::Grant;
use crate::runtime::context::enter_app;
use crate::runtime::host::handle::{PluginHostHandle, WeakHost};

pub(crate) const FOREGROUND_WINDOW: Duration = Duration::from_secs(5);
pub(crate) const FOREGROUND_SHARE: f32 = 0.30;
const BUDGET_REASON: &str = "a plugin script ran too long and was stopped; reload it to try again";

pub(crate) struct LoadRequest {
    pub(crate) host: WeakHost,
    pub(crate) id: PluginId,
    pub(crate) root: std::path::PathBuf,
    pub(crate) entry: String,
    pub(crate) grant: Grant,
    pub(crate) read_roots: Vec<std::path::PathBuf>,
    pub(crate) data: std::path::PathBuf,
    pub(crate) processes: std::sync::Arc<crate::process::Processes>,
    pub(crate) downloads: crate::downloads::Downloads,
    pub(crate) sidecar: crate::sidecar::Sidecar,
    pub(crate) watches: crate::runtime::watch::Watches,
    pub(crate) watcher: kg_watch::Watcher,
    pub(crate) jobs: std::sync::Arc<Jobs>,
    pub(crate) settings: std::sync::Arc<Mutex<Map<String, Value>>>,
    pub(crate) secrets: crate::secret::Store,
    pub(crate) status: Option<crate::authoring::contributions::StatusContribution>,
    pub(crate) generation: u64,
}

pub(crate) struct Started {
    pub(crate) jobs: std::sync::Arc<Jobs>,
    pub(crate) processes: std::sync::Arc<crate::process::Processes>,
    pub(crate) downloads: crate::downloads::Downloads,
    pub(crate) watches: crate::runtime::watch::Watches,
    pub(crate) sidecar: crate::sidecar::Sidecar,
    pub(crate) driver: Driver,
}

enum Command {
    Load(
        Box<LoadRequest>,
        async_channel::Sender<Result<Started, String>>,
    ),
}

pub(crate) struct Engine {
    commands: async_channel::Sender<Command>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Engine")
    }
}

impl Engine {
    pub(crate) fn new(runtime: &kg_core::Runtime) -> Self {
        let (commands, incoming) = async_channel::unbounded::<Command>();
        #[cfg(any(test, feature = "test"))]
        if !runtime.is_tokio() {
            runtime.spawn_local(async move {
                let local = tokio::task::LocalSet::new();
                local.run_until(serve(incoming)).await;
            });
            return Self {
                commands,
                thread: Mutex::new(None),
            };
        }
        let _ = runtime;
        let thread = std::thread::Builder::new()
            .name("kg-plugins-engine".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() else {
                    kg_core::log::error(format_args!("plugin engine: cannot build runtime"));
                    return;
                };
                let local = tokio::task::LocalSet::new();
                local.block_on(&runtime, serve(incoming));
            });
        Self {
            commands,
            thread: Mutex::new(thread.ok()),
        }
    }

    pub(crate) fn submit(
        &self,
        request: LoadRequest,
    ) -> async_channel::Receiver<Result<Started, String>> {
        let (sender, receiver) = async_channel::bounded(1);
        let _ = self
            .commands
            .try_send(Command::Load(Box::new(request), sender));
        receiver
    }
}

async fn serve(incoming: async_channel::Receiver<Command>) {
    while let Ok(command) = incoming.recv().await {
        match command {
            Command::Load(request, reply) => load_and_start(*request, &reply),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.commands.close();
        let Some(thread) = kg_process::lock(&self.thread).take() else {
            return;
        };
        if std::thread::current().id() != thread.thread().id() {
            let _ = thread.join();
        }
    }
}

struct StartedScript {
    script: Rc<RefCell<Script>>,
    bridge: Bridge,
    wakeup: async_channel::Receiver<()>,
    cancel: async_channel::Sender<()>,
    stopped: async_channel::Receiver<()>,
}

fn load_and_start(request: LoadRequest, reply: &async_channel::Sender<Result<Started, String>>) {
    let Some(host) = request.host.upgrade() else {
        request.sidecar.close();
        request.processes.close();
        request.downloads.close();
        let _ = reply.try_send(Err("the plugin host is closed".into()));
        return;
    };
    match start_script(&host, &request) {
        Ok(parts) => {
            let LoadRequest {
                id,
                processes,
                downloads,
                watches: watch_set,
                sidecar,
                jobs,
                watcher: _fs_watcher,
                generation,
                ..
            } = request;
            let StartedScript {
                script,
                bridge,
                wakeup,
                cancel,
                stopped,
            } = parts;
            let weak = host.weak();
            let task = tokio::task::spawn_local(drive(
                weak, script, bridge, wakeup, stopped, id, generation,
            ));
            let driver = Driver::new(cancel, task);
            let _ = reply
                .try_send(Ok(Started {
                    jobs,
                    processes,
                    downloads,
                    watches: watch_set,
                    sidecar,
                    driver,
                }))
                .is_ok();
        }
        Err(error) => {
            request.sidecar.close();
            request.processes.close();
            request.downloads.close();
            request.watches.close(&request.watcher);
            let _ = reply.try_send(Err(error));
        }
    }
}

fn start_script(host: &PluginHostHandle, request: &LoadRequest) -> Result<StartedScript, String> {
    let bound = crate::runtime::modules::Bound {
        grant: &request.grant,
        root: &request.root,
        read_roots: &request.read_roots,
        processes: &request.processes,
        downloads: request.downloads.shared(),
        watcher: &request.watcher,
        watches: &request.watches,
        sidecar: &request.sidecar,
        workspace: host.workspace(),
        runtime: host.runtime(),
    };
    let modules = crate::runtime::modules::modules(
        &request.id,
        crate::runtime::modules::Values {
            settings: request.settings.clone(),
            secrets: request.secrets.clone(),
            status: request.status.clone(),
            generation: request.generation,
        },
        &request.jobs,
        Some(&bound),
        &request.data,
    )
    .into_iter()
    .filter(|(gate, _)| match gate {
        crate::runtime::modules::Gate::Always => true,
        crate::runtime::modules::Gate::Area(area) => request.grant.powers.areas.contains(area),
        crate::runtime::modules::Gate::Downloads => !request.grant.powers.downloads.is_empty(),
        crate::runtime::modules::Gate::Sidecar => !request.grant.powers.sidecar.is_empty(),
    })
    .map(|(_, module)| module)
    .collect::<Vec<_>>();
    let (bridge, wakeup) = Bridge::new(request.id.clone(), request.generation);
    let runtime = host.runtime();
    let log = crate::secret::sink(&runtime, request.id.clone(), request.secrets.clone());
    let mut script_modules = kg_script::HostModules::new()
        .data_dir(&request.data)
        .log(log);
    for module in modules {
        script_modules = script_modules.module(module.bind(&bridge));
    }
    script_modules = crate::fetch::install(
        script_modules,
        &bridge,
        &request.grant.powers.fetch,
        &request.downloads.shared(),
    );
    script_modules = crate::local_storage::install(
        script_modules,
        &request.data,
        &request.id,
        request.generation,
        &request.secrets,
    );
    let loaded = enter_app(host, || {
        Script::load(
            &request.root,
            &request.entry,
            script_modules,
            kg_script::Limits::default(),
        )
    });
    match loaded {
        Ok(script) => {
            let (cancel, stopped) = async_channel::bounded(1);
            Ok(StartedScript {
                script: Rc::new(RefCell::new(script)),
                bridge,
                wakeup,
                cancel,
                stopped,
            })
        }
        Err(error) => Err(error.to_string()),
    }
}

struct Step {
    more: bool,
    error: Option<ScriptError>,
}

enum Woke {
    Wake,
    Stop,
    Timer,
}

async fn wait_for_timer(
    wakeup: &async_channel::Receiver<()>,
    stop_rx: &async_channel::Receiver<()>,
    timer: kg_core::RuntimeTimer,
) -> Woke {
    let wake = wakeup.recv();
    let stop = stop_rx.recv();
    futures::pin_mut!(wake, stop, timer);
    let outcome = futures::future::select(futures::future::select(wake, stop), timer).await;
    match outcome {
        futures::future::Either::Left((futures::future::Either::Left((Ok(()), _)), _)) => {
            Woke::Wake
        }
        futures::future::Either::Left((futures::future::Either::Right((Ok(()), _)), _)) => {
            Woke::Stop
        }
        futures::future::Either::Right(((), _)) => Woke::Timer,
        futures::future::Either::Left(_) => Woke::Stop,
    }
}

async fn drive(
    host: WeakHost,
    script: Rc<RefCell<Script>>,
    bridge: Bridge,
    wakeup: async_channel::Receiver<()>,
    stop_rx: async_channel::Receiver<()>,
    id: PluginId,
    generation: u64,
) {
    let mut pending_jobs = true;
    let mut foreground: VecDeque<(Instant, Duration)> = VecDeque::new();
    loop {
        if stop_rx.is_closed() {
            return;
        }
        bridge.collect();
        let Some(handle) = host.upgrade() else {
            return;
        };
        let runtime = handle.runtime();
        let (step, spent) =
            measure(|| enter_app(&handle, || step_once(&script, &bridge, &mut pending_jobs)));
        if let Some(error) = step.error {
            script.borrow_mut().clear_timers();
            let kind = error.kind();
            let message = match kind {
                ScriptErrorKind::Budget => BUDGET_REASON.to_owned(),
                _ => error.to_string(),
            };
            handle.update(&mut (), |state, cx| {
                state.runtime_failed(&id, generation, &message, Some(kind), cx);
            });
            return;
        }
        let finished = Instant::now();
        foreground.push_back((finished, spent));
        let active = foreground_active(&mut foreground, finished);
        if active > FOREGROUND_WINDOW.mul_f32(FOREGROUND_SHARE) {
            script.borrow_mut().clear_timers();
            let share = FOREGROUND_SHARE * 100.0;
            let message = format!(
                "a plugin used more than {share:.0}% of the plugin engine thread over the last {} seconds; it was stopped — reload it to try again",
                FOREGROUND_WINDOW.as_secs()
            );
            handle.update(&mut (), |state, cx| {
                state.runtime_failed(&id, generation, &message, None, cx);
            });
            return;
        }
        if step.more {
            tokio::task::yield_now().await;
            continue;
        }
        let now = Instant::now();
        let due = script.borrow().next_timer();
        match due {
            None => {
                let wake = wakeup.recv();
                let cancelled = stop_rx.recv();
                futures::pin_mut!(wake, cancelled);
                if !matches!(
                    futures::future::select(wake, cancelled).await,
                    futures::future::Either::Left((Ok(()), _))
                ) {
                    return;
                }
            }
            Some(due) if due <= now => {
                tokio::task::yield_now().await;
            }
            Some(due) => {
                let duration = due.saturating_duration_since(now);
                let timer = runtime.timer(duration);
                let woke = wait_for_timer(&wakeup, &stop_rx, timer).await;
                if matches!(woke, Woke::Stop) {
                    return;
                }
            }
        }
    }
}

fn measure<T>(body: impl FnOnce() -> T) -> (T, Duration) {
    let cpu = thread_cpu_time();
    let started = Instant::now();
    let value = body();
    let spent = cpu
        .zip(thread_cpu_time())
        .map_or_else(|| started.elapsed(), |(from, to)| to.saturating_sub(from));
    (value, spent)
}

fn foreground_active(
    foreground: &mut VecDeque<(Instant, Duration)>,
    finished: Instant,
) -> Duration {
    while foreground
        .front()
        .is_some_and(|(at, _)| finished.saturating_duration_since(*at) > FOREGROUND_WINDOW)
    {
        foreground.pop_front();
    }
    foreground.iter().map(|(_, spent)| *spent).sum()
}

fn step_once(script: &Rc<RefCell<Script>>, bridge: &Bridge, pending_jobs: &mut bool) -> Step {
    let mut script = script.borrow_mut();
    if let Some(delivery) = bridge.pop() {
        let outcome = match delivery {
            Delivery::Value(call, result) => script.resolve(call, result),
            Delivery::Response(call, result) => script.resolve_response(call, result),
        };
        *pending_jobs = true;
        return Step {
            more: true,
            error: outcome.err(),
        };
    }
    if *pending_jobs {
        return match script.run_pending() {
            Ok(()) => {
                *pending_jobs = false;
                Step {
                    more: true,
                    error: None,
                }
            }
            Err(error) => Step {
                more: true,
                error: Some(error),
            },
        };
    }
    let now = Instant::now();
    if script.next_timer().is_some_and(|deadline| deadline <= now) {
        let error = script.fire_timers(now).err();
        *pending_jobs = true;
        return Step { more: true, error };
    }
    Step {
        more: false,
        error: None,
    }
}

#[cfg(test)]
#[path = "engine_test.rs"]
mod engine_test;
