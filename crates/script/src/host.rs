use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    rc::Rc,
};

use rquickjs::{Ctx, Exception, Function, Persistent, Result as JsResult};

use crate::{Args, Value};

/// Identifies one pending asynchronous host call; ids start at 1 in each [`Script`](crate::Script).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CallId(u64);

/// A host function or global registration said no.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostError {
    message: String,
    kind: Option<&'static str>,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: None,
        }
    }

    #[must_use]
    pub fn with_kind(mut self, kind: &'static str) -> Self {
        self.kind = Some(kind);
        self
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    #[must_use]
    pub fn kind(&self) -> Option<&'static str> {
        self.kind
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

impl From<String> for HostError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for HostError {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

/// The level a script logged at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        }
    }
}

type LogSink = Rc<dyn Fn(LogLevel, &str)>;
type SyncFn = Rc<dyn Fn(Args) -> Result<Value, HostError>>;
type AsyncFn = Rc<dyn Fn(Args, CallId) -> Result<(), HostError>>;

#[derive(Clone, Default)]
struct FunctionTable {
    functions: BTreeMap<String, SyncFn>,
    async_functions: BTreeMap<String, AsyncFn>,
}

impl FunctionTable {
    fn function(&mut self, name: String, body: SyncFn) {
        self.async_functions.remove(&name);
        self.functions.insert(name, body);
    }

    fn async_function(&mut self, name: String, body: AsyncFn) {
        self.functions.remove(&name);
        self.async_functions.insert(name, body);
    }

    fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .functions
            .keys()
            .chain(self.async_functions.keys())
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        names
    }

    fn sync_declarations(&self) -> impl Iterator<Item = &str> {
        self.functions.keys().map(String::as_str)
    }

    fn async_declarations(&self) -> impl Iterator<Item = &str> {
        self.async_functions.keys().map(String::as_str)
    }

    fn sync_fn(&self, name: &str) -> Option<SyncFn> {
        self.functions.get(name).cloned()
    }

    fn async_fn(&self, name: &str) -> Option<AsyncFn> {
        self.async_functions.get(name).cloned()
    }
}

/// One named set of host functions a script may import.
#[derive(Clone)]
pub struct HostModule {
    name: String,
    functions: FunctionTable,
    declarations: Option<String>,
}

impl fmt::Debug for HostModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostModule")
            .field("name", &self.name)
            .field("functions", &self.functions.names())
            .field("declarations", &self.declarations.as_ref().map(String::len))
            .finish()
    }
}

impl HostModule {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            functions: FunctionTable::default(),
            declarations: None,
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn declarations(mut self, typescript: impl Into<String>) -> Self {
        self.declarations = Some(typescript.into());
        self
    }

    #[must_use]
    pub fn declared(&self) -> Option<&str> {
        self.declarations.as_deref()
    }

    /// Registers a synchronous host function.
    #[must_use]
    pub fn function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(Args) -> Result<Value, HostError> + 'static,
    ) -> Self {
        self.functions.function(name.into(), Rc::new(body));
        self
    }

    /// Registers an asynchronous host function; the script gets a promise settled with [`Script::resolve`] or [`Script::resolve_response`].
    #[must_use]
    pub fn async_function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(Args, CallId) -> Result<(), HostError> + 'static,
    ) -> Self {
        self.functions.async_function(name.into(), Rc::new(body));
        self
    }

    pub(crate) fn function_names(&self) -> Vec<&str> {
        self.functions.names()
    }

    pub(crate) fn sync_declarations(&self) -> impl Iterator<Item = &str> {
        self.functions.sync_declarations()
    }

    pub(crate) fn async_declarations(&self) -> impl Iterator<Item = &str> {
        self.functions.async_declarations()
    }
}

/// One named global object, such as `localStorage`, whose methods are host functions.
#[derive(Clone)]
pub struct HostGlobal {
    module: HostModule,
}

impl fmt::Debug for HostGlobal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostGlobal")
            .field("module", &self.module)
            .finish()
    }
}

impl HostGlobal {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            module: HostModule::new(name),
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.module.name()
    }

    #[must_use]
    pub fn function(
        self,
        name: impl Into<String>,
        body: impl Fn(Args) -> Result<Value, HostError> + 'static,
    ) -> Self {
        Self {
            module: self.module.function(name, body),
        }
    }

    #[must_use]
    pub fn async_function(
        self,
        name: impl Into<String>,
        body: impl Fn(Args, CallId) -> Result<(), HostError> + 'static,
    ) -> Self {
        Self {
            module: self.module.async_function(name, body),
        }
    }

    pub(crate) fn function_names(&self) -> Vec<&str> {
        self.module.function_names()
    }

    pub(crate) fn methods(&self) -> Vec<(&str, bool)> {
        let mut methods: Vec<(&str, bool)> = self
            .module
            .sync_declarations()
            .map(|name| (name, false))
            .chain(self.module.async_declarations().map(|name| (name, true)))
            .collect();
        methods.sort_unstable_by_key(|(name, _)| *name);
        methods
    }
}

#[derive(Clone)]
pub(crate) enum GlobalBinding {
    Function(SyncFn),
    AsyncFunction(AsyncFn),
    Object(HostGlobal),
}

/// The host modules, globals, log sink and data directory a script is loaded with.
#[derive(Default)]
pub struct HostModules {
    modules: BTreeMap<String, HostModule>,
    globals: BTreeMap<String, GlobalBinding>,
    log: Option<LogSink>,
    data_dir: Option<PathBuf>,
}

impl fmt::Debug for HostModules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostModules")
            .field("modules", &self.modules.keys().collect::<Vec<_>>())
            .field("globals", &self.globals.keys().collect::<Vec<_>>())
            .field("log", &self.log.is_some())
            .field("data_dir", &self.data_dir)
            .finish()
    }
}

impl HostModules {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn module(mut self, module: HostModule) -> Self {
        self.modules.insert(module.name.clone(), module);
        self
    }

    /// Installs a synchronous function on `globalThis`.
    #[must_use]
    pub fn global_function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(Args) -> Result<Value, HostError> + 'static,
    ) -> Self {
        self.globals
            .insert(name.into(), GlobalBinding::Function(Rc::new(body)));
        self
    }

    /// Installs an asynchronous function on `globalThis`, such as `fetch`.
    #[must_use]
    pub fn global_async_function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(Args, CallId) -> Result<(), HostError> + 'static,
    ) -> Self {
        self.globals
            .insert(name.into(), GlobalBinding::AsyncFunction(Rc::new(body)));
        self
    }

    /// Installs one named global object whose methods are host functions.
    #[must_use]
    pub fn global_object(mut self, global: HostGlobal) -> Self {
        self.globals
            .insert(global.name().to_owned(), GlobalBinding::Object(global));
        self
    }

    #[must_use]
    pub fn log(mut self, sink: impl Fn(LogLevel, &str) + 'static) -> Self {
        self.log = Some(Rc::new(sink));
        self
    }

    #[must_use]
    pub fn data_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(path.into());
        self
    }

    pub(crate) fn has_module(&self, name: &str) -> bool {
        self.modules.contains_key(name)
    }

    pub(crate) fn find_module(&self, name: &str) -> Option<&HostModule> {
        self.modules.get(name)
    }

    pub(crate) fn module_names(&self) -> impl Iterator<Item = &str> {
        self.modules.keys().map(String::as_str)
    }

    pub(crate) fn globals(&self) -> impl Iterator<Item = (&str, &GlobalBinding)> {
        self.globals
            .iter()
            .map(|(name, binding)| (name.as_str(), binding))
    }

    pub(crate) fn emit_log(&self, level: LogLevel, message: &str) {
        if let Some(sink) = &self.log {
            sink(level, message);
        }
    }

    pub(crate) fn data_path(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }
}

pub(crate) enum HostTarget {
    Module { module: String, function: String },
    Global { name: String },
    GlobalMethod { object: String, method: String },
}

impl HostTarget {
    pub(crate) fn from_parts(kind: u8, owner: String, function: String) -> Self {
        match kind {
            0 => Self::Module {
                module: owner,
                function,
            },
            1 => Self::Global { name: owner },
            _ => Self::GlobalMethod {
                object: owner,
                method: function,
            },
        }
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Module { module, function } => format!("`{module}.{function}`"),
            Self::Global { name } => format!("`{name}`"),
            Self::GlobalMethod { object, method } => format!("`{object}.{method}`"),
        }
    }
}

pub(crate) struct PendingCall {
    pub(crate) resolve: Persistent<Function<'static>>,
    pub(crate) reject: Persistent<Function<'static>>,
    pub(crate) label: String,
}

const MAX_PENDING_CALLS: usize = 1024;

pub(crate) struct HostState {
    hosts: Rc<HostModules>,
    next_call: Cell<u64>,
    pending: RefCell<BTreeMap<CallId, PendingCall>>,
}

pub(crate) struct ScriptData {
    pub(crate) state: Rc<HostState>,
}

// SAFETY: `ScriptData` has no JavaScript values or borrowed lifetime, so its type is unchanged for every lifetime.
unsafe impl rquickjs::JsLifetime<'_> for ScriptData {
    type Changed<'to> = ScriptData;
}

impl HostState {
    pub(crate) fn new(hosts: Rc<HostModules>) -> Rc<Self> {
        Rc::new(Self {
            hosts,
            next_call: Cell::new(0),
            pending: RefCell::new(BTreeMap::new()),
        })
    }

    pub(crate) fn hosts(&self) -> &HostModules {
        &self.hosts
    }

    pub(crate) fn call_sync(&self, target: &HostTarget, args: Args) -> Result<Value, HostError> {
        let body = self.sync_body(target)?;
        body(args)
    }

    pub(crate) fn start_async(
        &self,
        ctx: &Ctx<'_>,
        target: &HostTarget,
        args: Args,
        resolve: Persistent<Function<'static>>,
        reject: Persistent<Function<'static>>,
    ) -> JsResult<()> {
        let label = target.label();
        if self.pending.borrow().len() >= MAX_PENDING_CALLS {
            return Err(Exception::throw_message(
                ctx,
                &format!(
                    "{label} exceeded the per-script outstanding host call limit of {MAX_PENDING_CALLS}"
                ),
            ));
        }
        let body = self
            .async_body(target)
            .map_err(|error| Exception::throw_message(ctx, &format!("{label}: {error}")))?;
        let call = self.next_call();
        body(args, call)
            .map_err(|error| Exception::throw_message(ctx, &format!("{label}: {error}")))?;
        self.pending.borrow_mut().insert(
            call,
            PendingCall {
                resolve,
                reject,
                label,
            },
        );
        Ok(())
    }

    pub(crate) fn take_pending(&self, call: CallId) -> Option<PendingCall> {
        self.pending.borrow_mut().remove(&call)
    }

    pub(crate) fn clear(&self) {
        self.pending.borrow_mut().clear();
    }

    fn next_call(&self) -> CallId {
        let next = self.next_call.get() + 1;
        self.next_call.set(next);
        CallId(next)
    }

    fn module(&self, name: &str) -> Result<&HostModule, HostError> {
        self.hosts
            .modules
            .get(name)
            .ok_or_else(|| HostError::new(format!("HostModule `{name}` is not registered")))
    }

    fn sync_body(&self, target: &HostTarget) -> Result<SyncFn, HostError> {
        match target {
            HostTarget::Module { module, function } => {
                let found = self.module(module)?;
                found.functions.sync_fn(function).ok_or_else(|| {
                    HostError::new(format!(
                        "HostModule `{}` has no function `{function}`",
                        found.name
                    ))
                })
            }
            HostTarget::Global { name } => match self.hosts.globals.get(name) {
                Some(GlobalBinding::Function(body)) => Ok(body.clone()),
                Some(_) => Err(HostError::new(format!("global `{name}` is not a function"))),
                None => Err(HostError::new(format!("global `{name}` is not registered"))),
            },
            HostTarget::GlobalMethod { object, method } => match self.hosts.globals.get(object) {
                Some(GlobalBinding::Object(global)) => {
                    global.module.functions.sync_fn(method).ok_or_else(|| {
                        HostError::new(format!("global `{object}` has no function `{method}`"))
                    })
                }
                _ => Err(HostError::new(format!(
                    "global `{object}` is not an object"
                ))),
            },
        }
    }

    fn async_body(&self, target: &HostTarget) -> Result<AsyncFn, HostError> {
        match target {
            HostTarget::Module { module, function } => {
                let found = self.module(module)?;
                found.functions.async_fn(function).ok_or_else(|| {
                    HostError::new(format!(
                        "HostModule `{}` has no async function `{function}`",
                        found.name
                    ))
                })
            }
            HostTarget::Global { name } => match self.hosts.globals.get(name) {
                Some(GlobalBinding::AsyncFunction(body)) => Ok(body.clone()),
                Some(_) => Err(HostError::new(format!(
                    "global `{name}` is not an async function"
                ))),
                None => Err(HostError::new(format!("global `{name}` is not registered"))),
            },
            HostTarget::GlobalMethod { object, method } => match self.hosts.globals.get(object) {
                Some(GlobalBinding::Object(global)) => {
                    global.module.functions.async_fn(method).ok_or_else(|| {
                        HostError::new(format!(
                            "global `{object}` has no async function `{method}`"
                        ))
                    })
                }
                _ => Err(HostError::new(format!(
                    "global `{object}` is not an object"
                ))),
            },
        }
    }
}

pub(crate) fn is_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_' || first == '$')
        && characters.all(|it| it.is_ascii_alphanumeric() || it == '_' || it == '$')
}
