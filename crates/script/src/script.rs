use std::{
    cell::RefCell,
    path::Path,
    ptr,
    rc::Rc,
    time::{Duration, Instant},
};

use rquickjs::{
    Context, Ctx, Error as JsError, Exception, Function, Module, Object, Runtime, Value as JsValue,
};

use crate::{
    ScriptError,
    budget::{self, SharedBudget},
    builtins,
    host::{CallId, HostModules},
    resolver::{self, ScriptLoader},
    timers::SharedTimers,
    value::{Value, into_js},
};

const MAX_JOBS_PER_RUN: usize = 1024;

/// Time, memory and stack limits for one script.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub load: Duration,
    pub slice: Duration,
    pub memory: usize,
    pub stack: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            load: Duration::from_secs(5),
            slice: Duration::from_millis(500),
            memory: 64 * 1024 * 1024,
            stack: 1024 * 1024,
        }
    }
}

/// One loaded plugin script and its JavaScript VM.
pub struct Script {
    context: Context,
    _runtime: Runtime,
    budget: SharedBudget,
    timers: SharedTimers,
    module_error: Rc<RefCell<Option<String>>>,
    limits: Limits,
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
        let hosts = Rc::new(modules);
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
        let module_error = Rc::new(RefCell::new(None));
        let loader = ScriptLoader::new(root.clone(), hosts.clone(), module_error.clone());
        runtime.set_loader(loader.clone(), loader);

        budget::arm(&budget, limits.load);
        let installed = context.with(|ctx| {
            builtins::install(&ctx, &hosts).map_err(|error| {
                budget::classify(
                    &ctx,
                    error,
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
        let timers = installed?;

        let source =
            std::fs::read(root.join(&entry_relative)).map_err(|_| ScriptError::Module {
                specifier: entry.to_owned(),
            })?;
        let entry_name = format!("file:{entry_relative}");
        budget::arm(&budget, limits.load);
        let evaluated = context.with(|ctx| {
            let (_, promise) = Module::declare(ctx.clone(), entry_name, source)
                .and_then(Module::eval)
                .map_err(|error| {
                    budget::classify(
                        &ctx,
                        error,
                        budget::interrupted(&budget),
                        module_error.borrow_mut().take(),
                    )
                })?;
            if let Some(result) = promise.result::<JsValue<'_>>()
                && result.is_err()
            {
                return Err(budget::classify(
                    &ctx,
                    JsError::Exception,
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

        Ok(Self {
            context,
            _runtime: runtime,
            budget,
            timers,
            module_error,
            limits,
        })
    }

    /// Resolves or rejects one pending asynchronous host call.
    ///
    /// # Errors
    ///
    /// Returns the typed reason converting or settling the promise failed.
    pub fn resolve(
        &mut self,
        call: CallId,
        result: Result<Value, String>,
    ) -> Result<(), ScriptError> {
        self.with_slice(|ctx| {
            let calls: Object = ctx.globals().get("__kg_calls")?;
            let key = call.key();
            let entry: JsValue = calls.get(&key)?;
            if entry.is_undefined() {
                return Ok(());
            }
            calls.remove(&key)?;
            let holder = entry.into_array().ok_or_else(|| {
                Exception::throw_message(ctx, "pending call entry is not an array")
            })?;
            let resolve: Function = holder.get(0)?;
            let reject: Function = holder.get(1)?;
            match result {
                Ok(value) => {
                    let value = into_js(ctx, value)?;
                    resolve.call::<_, ()>((value,))?;
                }
                Err(message) => {
                    let exception = Exception::from_message(ctx.clone(), &message)?;
                    let value = exception.into_object().into_value();
                    reject.call::<_, ()>((value,))?;
                }
            }
            Ok(())
        })
    }

    /// Runs queued promise jobs one synchronous slice at a time.
    ///
    /// # Errors
    ///
    /// Returns the typed reason the next job threw or ran past its time budget.
    pub fn run_pending(&mut self) -> Result<(), ScriptError> {
        for _ in 0..MAX_JOBS_PER_RUN {
            budget::arm(&self.budget, self.limits.slice);
            let step = self.context.with(|ctx| {
                // SAFETY: `ctx` is live and Context::with holds the runtime lock.
                let runtime = unsafe { rquickjs::qjs::JS_GetRuntime(ctx.as_raw().as_ptr()) };
                let mut failed_ctx: *mut rquickjs::qjs::JSContext = ptr::null_mut();
                // SAFETY: the runtime is live and the out-pointer is valid for the call.
                let code =
                    unsafe { rquickjs::qjs::JS_ExecutePendingJob(runtime, &raw mut failed_ctx) };
                match code {
                    0 => Ok(false),
                    1 => Ok(true),
                    _ => Err(budget::classify(
                        &ctx,
                        JsError::Exception,
                        budget::interrupted(&self.budget),
                        self.module_error.borrow_mut().take(),
                    )),
                }
            });
            let interrupted = budget::disarm(&self.budget);
            let _ = self.module_error.borrow_mut().take();
            if interrupted {
                return Err(ScriptError::Budget);
            }
            match step {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// The next time a timer is due, if any timer is pending.
    #[must_use]
    pub fn next_timer(&self) -> Option<Instant> {
        self.timers.borrow().values().map(|entry| entry.due).min()
    }

    /// Runs every timer due at or before `now`.
    ///
    /// # Errors
    ///
    /// Returns the first typed failure from a timer callback.
    pub fn fire_timers(&mut self, now: Instant) -> Result<(), ScriptError> {
        let due = self.due_timers(now);
        let mut first_error = None;
        for id in due {
            let Some(repeat) = self.timers.borrow().get(&id).map(|entry| entry.repeat) else {
                continue;
            };
            let result = self.with_slice(|ctx| {
                let run: Function = ctx.globals().get("__kg_timer_run")?;
                run.call::<_, ()>((f64::from(id), repeat.is_some()))
            });
            {
                let mut timers = self.timers.borrow_mut();
                if let Some(entry) = timers.get_mut(&id) {
                    match entry.repeat {
                        Some(interval) => entry.due = now + interval,
                        None => {
                            timers.remove(&id);
                        }
                    }
                }
            }
            if let Err(error) = result
                && first_error.is_none()
            {
                first_error = Some(error);
            }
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

    fn with_slice<T>(
        &self,
        body: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<T>,
    ) -> Result<T, ScriptError> {
        budget::arm(&self.budget, self.limits.slice);
        let result = self.context.with(|ctx| match body(&ctx) {
            Ok(value) => Ok(value),
            Err(error) => Err(budget::classify(
                &ctx,
                error,
                budget::interrupted(&self.budget),
                self.module_error.borrow_mut().take(),
            )),
        });
        let interrupted = budget::disarm(&self.budget);
        let _ = self.module_error.borrow_mut().take();
        if interrupted {
            return Err(ScriptError::Budget);
        }
        result
    }
}
