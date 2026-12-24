use std::{
    cell::RefCell,
    fmt,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use rquickjs::{
    Context, Ctx, Error as JsError, Exception, Function, Module, Persistent, Runtime,
    Value as JsValue,
};

use crate::{
    HostError, ScriptError,
    budget::{self, SharedBudget},
    builtins,
    host::{HostModules, HostState},
    resolver::{self, ScriptLoader},
    response::{Reply, Response},
    timers::SharedTimers,
    value::Value,
};

/// Time, memory and stack limits for one script.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub load: Duration,
    pub slice: Duration,
    pub wall: Duration,
    pub memory: usize,
    pub stack: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            load: Duration::from_secs(5),
            slice: Duration::from_millis(50),
            wall: Duration::from_secs(30),
            memory: 64 * 1024 * 1024,
            stack: 1024 * 1024,
        }
    }
}

/// One loaded plugin script and its JavaScript VM.
pub struct Script {
    state: Rc<HostState>,
    context: Context,
    run_timer: Persistent<Function<'static>>,
    _runtime: Runtime,
    budget: SharedBudget,
    timers: SharedTimers,
    module_error: Rc<RefCell<Option<String>>>,
    limits: Limits,
}

impl fmt::Debug for Script {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Script")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        self.state.clear();
    }
}

struct PendingGuard {
    state: Rc<HostState>,
    armed: bool,
}

impl PendingGuard {
    fn new(state: Rc<HostState>) -> Self {
        Self { state, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        if self.armed {
            self.state.clear();
        }
    }
}

impl Script {
    /// Loads an ES module from the plugin root and runs its top-level code until it suspends or completes.
    ///
    /// # Errors
    ///
    /// Returns the typed reason the root, a module, the top-level code or a limit refused the load.
    pub fn load(
        root: &Path,
        entry: &str,
        modules: HostModules,
        limits: Limits,
    ) -> Result<Self, ScriptError> {
        resolver::validate_host_modules(&modules)?;
        let root = root.canonicalize().map_err(|_| ScriptError::Module {
            specifier: entry.to_owned(),
        })?;
        if !root.is_dir() {
            return Err(ScriptError::Module {
                specifier: entry.to_owned(),
            });
        }
        let entry_relative = resolver::resolve_entry(&root, entry)?;
        let source =
            resolver::read_module(&root, &entry_relative).map_err(|_| ScriptError::Module {
                specifier: entry.to_owned(),
            })?;
        let hosts = Rc::new(modules);
        let state = HostState::new(hosts.clone());
        let runtime = Runtime::new().map_err(|error| ScriptError::Thrown {
            message: error.to_string(),
            stack: None,
        })?;
        runtime.set_memory_limit(limits.memory);
        runtime.set_max_stack_size(limits.stack);
        let budget = budget::shared();
        budget::install(&runtime, budget.clone());
        let context = Context::full(&runtime).map_err(|error| ScriptError::Thrown {
            message: error.to_string(),
            stack: None,
        })?;
        let mut pending_guard = PendingGuard::new(state.clone());
        let module_error = Rc::new(RefCell::new(None));
        let loader = ScriptLoader::new(root.clone(), hosts, module_error.clone());
        runtime.set_loader(loader.clone(), loader);

        budget::arm(&budget, limits.load, limits.wall);
        let installed = context.with(|ctx| {
            builtins::install(&ctx, state.clone()).map_err(|error| {
                budget::classify(
                    &ctx,
                    &error,
                    budget::interrupted(&budget),
                    module_error.borrow_mut().take(),
                )
            })
        });
        let interrupted = budget::disarm(&budget);
        let _ = module_error.borrow_mut().take();
        if interrupted {
            return Err(ScriptError::Budget);
        }
        let builtins::Installed { timers, run_timer } = installed?;

        let entry_name = format!("file:{entry_relative}");
        budget::arm(&budget, limits.load, limits.wall);
        let evaluated = context.with(|ctx| {
            let (_, promise) = Module::declare(ctx.clone(), entry_name, source)
                .and_then(Module::eval)
                .map_err(|error| {
                    budget::classify(
                        &ctx,
                        &error,
                        budget::interrupted(&budget),
                        module_error.borrow_mut().take(),
                    )
                })?;
            if let Some(result) = promise.result::<JsValue<'_>>()
                && result.is_err()
            {
                return Err(budget::classify(
                    &ctx,
                    &JsError::Exception,
                    budget::interrupted(&budget),
                    module_error.borrow_mut().take(),
                ));
            }
            Ok(())
        });
        let interrupted = budget::disarm(&budget);
        let _ = module_error.borrow_mut().take();
        if interrupted {
            return Err(ScriptError::Budget);
        }
        evaluated?;

        pending_guard.disarm();
        Ok(Self {
            state,
            context,
            run_timer,
            _runtime: runtime,
            budget,
            timers,
            module_error,
            limits,
        })
    }

    /// Resolves or rejects one pending asynchronous host call with a plain value.
    ///
    /// # Errors
    ///
    /// Returns the typed reason converting or settling the promise failed.
    pub fn resolve(
        &mut self,
        call: crate::CallId,
        result: Result<Value, HostError>,
    ) -> Result<(), ScriptError> {
        self.settle(call, result.map(Reply::Value))
    }

    /// Resolves or rejects one pending asynchronous host call with a response-like object.
    ///
    /// # Errors
    ///
    /// Returns the typed reason converting or settling the promise failed.
    pub fn resolve_response(
        &mut self,
        call: crate::CallId,
        result: Result<Response, HostError>,
    ) -> Result<(), ScriptError> {
        self.settle(call, result.map(Reply::Response))
    }

    fn settle(
        &mut self,
        call: crate::CallId,
        result: Result<Reply, HostError>,
    ) -> Result<(), ScriptError> {
        let Some(pending) = self.state.take_pending(call) else {
            return Ok(());
        };
        self.with_slice(|ctx| {
            let resolve = pending.resolve.restore(ctx)?;
            let reject = pending.reject.restore(ctx)?;
            match result {
                Ok(reply) => {
                    let value = reply.into_js(ctx)?;
                    resolve.call::<_, ()>((value,))?;
                }
                Err(error) => {
                    let message = format!("{}: {}", pending.label, error.message());
                    let exception = Exception::from_message(ctx.clone(), &message)?;
                    let object = exception.into_object();
                    if let Some(kind) = error.kind() {
                        object.set("kind", kind)?;
                    }
                    let value = object.into_value();
                    reject.call::<_, ()>((value,))?;
                }
            }
            Ok(())
        })
    }

    /// Runs queued promise jobs in one synchronous slice.
    ///
    /// # Errors
    ///
    /// Returns the typed reason the next job threw or the queue ran past its time budget.
    pub fn run_pending(&mut self) -> Result<(), ScriptError> {
        budget::arm(&self.budget, self.limits.slice, self.limits.wall);
        let result = self.context.with(|ctx| {
            ctx.drain_jobs().map_err(|error| {
                budget::classify_job(
                    &ctx,
                    &error,
                    budget::interrupted(&self.budget),
                    self.module_error.borrow_mut().take(),
                )
            })
        });
        let interrupted = budget::disarm(&self.budget);
        let _ = self.module_error.borrow_mut().take();
        if interrupted {
            return Err(ScriptError::Budget);
        }
        result
    }

    /// The next time a timer is due, if any timer is pending.
    #[must_use]
    pub fn next_timer(&self) -> Option<Instant> {
        self.timers.borrow().values().map(|entry| entry.due).min()
    }

    #[cfg(test)]
    pub(crate) fn timer_delays(&self) -> Vec<Duration> {
        self.timers
            .borrow()
            .values()
            .map(|entry| entry.delay)
            .collect()
    }

    pub fn clear_timers(&mut self) {
        self.timers.borrow_mut().clear();
    }

    /// Runs every timer due at or before `now` in one synchronous burst slice.
    ///
    /// # Errors
    ///
    /// Returns the first typed failure from a timer callback.
    pub fn fire_timers(&mut self, now: Instant) -> Result<(), ScriptError> {
        let due = self.due_timers(now);
        let mut first_error = None;
        budget::arm(&self.budget, self.limits.slice, self.limits.wall);
        for id in due {
            let Some(repeat) = self.timers.borrow().get(&id).map(|entry| entry.repeat) else {
                continue;
            };
            let run_timer = self.run_timer.clone();
            let result = self.with_armed_slice(|ctx| {
                let run: Function = run_timer.restore(ctx)?;
                run.call::<_, ()>((f64::from(id), repeat))
            });
            {
                let mut timers = self.timers.borrow_mut();
                if matches!(result, Err(ScriptError::Budget)) || !repeat {
                    timers.remove(&id);
                } else if let Some(entry) = timers.get_mut(&id) {
                    if result.is_ok() {
                        entry.due = now + entry.delay;
                    } else {
                        let base = Instant::now().max(now);
                        entry.due = base + entry.delay.max(Duration::from_millis(1));
                    }
                }
            }
            if let Err(error) = result {
                if matches!(error, ScriptError::Budget) {
                    let _ = budget::disarm(&self.budget);
                    let _ = self.module_error.borrow_mut().take();
                    return Err(error);
                }
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        let interrupted = budget::disarm(&self.budget);
        let _ = self.module_error.borrow_mut().take();
        if interrupted {
            return Err(ScriptError::Budget);
        }
        first_error.map_or(Ok(()), Err)
    }

    fn due_timers(&self, now: Instant) -> Vec<u32> {
        let timers = self.timers.borrow();
        let mut due: Vec<(Instant, u32)> = timers
            .iter()
            .filter(|(_, entry)| entry.due <= now)
            .map(|(id, entry)| (entry.due, *id))
            .collect();
        due.sort_unstable();
        due.into_iter().map(|(_, id)| id).collect()
    }

    fn with_armed_slice<T>(
        &self,
        body: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<T>,
    ) -> Result<T, ScriptError> {
        self.context.with(|ctx| match body(&ctx) {
            Ok(value) => Ok(value),
            Err(error) => Err(budget::classify(
                &ctx,
                &error,
                budget::interrupted(&self.budget),
                self.module_error.borrow_mut().take(),
            )),
        })
    }

    fn with_slice<T>(
        &self,
        body: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<T>,
    ) -> Result<T, ScriptError> {
        budget::arm(&self.budget, self.limits.slice, self.limits.wall);
        let result = self.with_armed_slice(body);
        let interrupted = budget::disarm(&self.budget);
        let _ = self.module_error.borrow_mut().take();
        if interrupted {
            return Err(ScriptError::Budget);
        }
        result
    }
}
