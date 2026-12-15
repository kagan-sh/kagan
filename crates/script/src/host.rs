use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{Args, Value};

/// Identifies one pending asynchronous host call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CallId(u64);

impl CallId {
    #[must_use]
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn key(self) -> String {
        self.0.to_string()
    }
}

impl Default for CallId {
    fn default() -> Self {
        Self::new()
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
type SyncFn = Rc<dyn Fn(Args) -> Result<Value, String>>;
type AsyncFn = Rc<dyn Fn(Args) -> Result<CallId, String>>;

/// One named set of host functions a script may import.
#[derive(Clone)]
pub struct HostModule {
    name: String,
    functions: BTreeMap<String, SyncFn>,
    async_functions: BTreeMap<String, AsyncFn>,
}

impl HostModule {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            functions: BTreeMap::new(),
            async_functions: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Registers a synchronous host function.
    #[must_use]
    pub fn function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(Args) -> Result<Value, String> + 'static,
    ) -> Self {
        let name = name.into();
        self.async_functions.remove(&name);
        self.functions.insert(name, Rc::new(body));
        self
    }

    /// Registers an asynchronous host function.
    ///
    /// The script gets a promise. The closure returns the [`CallId`] the embedder later resolves through
    /// [`Script::resolve`](crate::Script::resolve).
    #[must_use]
    pub fn async_function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(Args) -> Result<CallId, String> + 'static,
    ) -> Self {
        let name = name.into();
        self.functions.remove(&name);
        self.async_functions.insert(name, Rc::new(body));
        self
    }

    pub(crate) fn function_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .functions
            .keys()
            .chain(self.async_functions.keys())
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        names
    }

    pub(crate) fn sync_declarations(&self) -> impl Iterator<Item = &str> {
        self.functions.keys().map(String::as_str)
    }

    pub(crate) fn async_declarations(&self) -> impl Iterator<Item = &str> {
        self.async_functions.keys().map(String::as_str)
    }

    pub(crate) fn call(&self, function: &str, args: Args) -> Result<Value, String> {
        let body = self
            .functions
            .get(function)
            .ok_or_else(|| format!("HostModule `{}` has no function `{function}`", self.name))?;
        body(args)
    }

    pub(crate) fn call_async(&self, function: &str, args: Args) -> Result<CallId, String> {
        let body = self.async_functions.get(function).ok_or_else(|| {
            format!(
                "HostModule `{}` has no async function `{function}`",
                self.name
            )
        })?;
        body(args)
    }
}

/// The host modules, log sink and data directory a script is loaded with.
#[derive(Default)]
pub struct HostModules {
    modules: BTreeMap<String, HostModule>,
    log: Option<LogSink>,
    data_dir: Option<PathBuf>,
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

    pub(crate) fn emit_log(&self, level: LogLevel, message: &str) {
        if let Some(sink) = &self.log {
            sink(level, message);
        }
    }

    pub(crate) fn data_path(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    pub(crate) fn call(&self, module: &str, function: &str, args: Args) -> Result<Value, String> {
        let found = self
            .modules
            .get(module)
            .ok_or_else(|| format!("HostModule `{module}` is not registered"))?;
        found.call(function, args)
    }

    pub(crate) fn call_async(
        &self,
        module: &str,
        function: &str,
        args: Args,
    ) -> Result<CallId, String> {
        let found = self
            .modules
            .get(module)
            .ok_or_else(|| format!("HostModule `{module}` is not registered"))?;
        found.call_async(function, args)
    }
}

pub(crate) fn is_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_' || first == '$')
        && characters.all(|it| it.is_ascii_alphanumeric() || it == '_' || it == '$')
}
