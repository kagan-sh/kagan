use std::cell::UnsafeCell;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

use kg_core::{OrderedRuntime, Runtime, RuntimeTask, WorkspaceHandle};
use kg_domain::PluginId;

use crate::runtime::changes::notify_changed;

use super::PluginHost;

pub(crate) type ClipboardPng = Arc<dyn Fn(&PluginId, Vec<u8>) -> Result<(), String> + Send + Sync>;
pub(crate) type OpenUrl = Arc<dyn Fn(&str) + Send + Sync>;
type ChangedHook = Arc<dyn Fn(&mut dyn std::any::Any) -> bool + Send + Sync>;

pub(crate) struct Shared {
    pub(crate) state: HostState,
    pub(crate) runtime: Runtime,
    pub(crate) ordered: OrderedRuntime,
    pub(crate) engine: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    pub(crate) clipboard_png: Mutex<Option<ClipboardPng>>,
    pub(crate) open_url: Mutex<Option<OpenUrl>>,
    pub(crate) refresh: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub(crate) changed: Mutex<Option<ChangedHook>>,
    pub(crate) setting_writer: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("runtime", &self.runtime)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct LockState {
    owner: Option<std::thread::ThreadId>,
    depth: usize,
    writing: bool,
}

pub(crate) struct HostState {
    host: UnsafeCell<PluginHost>,
    gate: Mutex<LockState>,
    ready: Condvar,
}

// SAFETY: the gate admits one thread at a time, so the host is accessed only as the guards permit.
unsafe impl Sync for HostState {}

impl HostState {
    pub(crate) fn new(host: PluginHost) -> Self {
        Self {
            host: UnsafeCell::new(host),
            gate: Mutex::new(LockState::default()),
            ready: Condvar::new(),
        }
    }

    fn read(&self) -> HostRead<'_> {
        let thread = std::thread::current().id();
        let mut gate = kg_process::lock(&self.gate);
        while gate.owner.is_some_and(|owner| owner != thread) {
            gate = self
                .ready
                .wait(gate)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if gate.writing {
            drop(gate);
            panic!("plugin host read during an update");
        }
        gate.owner = Some(thread);
        gate.depth += 1;
        HostRead {
            state: self,
            thread,
            _not_send: std::marker::PhantomData,
        }
    }

    fn write(&self) -> HostWrite<'_> {
        let thread = std::thread::current().id();
        let mut gate = kg_process::lock(&self.gate);
        if gate.owner == Some(thread) {
            drop(gate);
            panic!("plugin host update re-entered");
        }
        while gate.owner.is_some() {
            gate = self
                .ready
                .wait(gate)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        gate.owner = Some(thread);
        gate.depth = 1;
        gate.writing = true;
        HostWrite {
            state: self,
            thread,
            _not_send: std::marker::PhantomData,
        }
    }

    fn release(&self, thread: std::thread::ThreadId) {
        let mut gate = kg_process::lock(&self.gate);
        if gate.owner == Some(thread) {
            gate.depth -= 1;
            if gate.depth == 0 {
                gate.owner = None;
                gate.writing = false;
                self.ready.notify_all();
            }
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.state.write().close();
    }
}

#[derive(Clone)]
pub struct PluginHostHandle {
    pub(crate) shared: Arc<Shared>,
}

impl std::fmt::Debug for PluginHostHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost").finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(crate) struct WeakHost(pub(crate) Weak<Shared>);

impl WeakHost {
    pub(crate) fn upgrade(&self) -> Option<PluginHostHandle> {
        self.0.upgrade().map(|shared| PluginHostHandle { shared })
    }
}

pub struct HostRead<'a> {
    state: &'a HostState,
    thread: std::thread::ThreadId,
    _not_send: std::marker::PhantomData<*const ()>,
}

impl std::fmt::Debug for HostRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.deref().fmt(f)
    }
}

impl Deref for HostRead<'_> {
    type Target = PluginHost;

    fn deref(&self) -> &Self::Target {
        // SAFETY: a read guard is registered in the gate, so no writer holds the host.
        unsafe { &*self.state.host.get() }
    }
}

impl Drop for HostRead<'_> {
    fn drop(&mut self) {
        self.state.release(self.thread);
    }
}

struct HostWrite<'a> {
    state: &'a HostState,
    thread: std::thread::ThreadId,
    _not_send: std::marker::PhantomData<*const ()>,
}

impl Deref for HostWrite<'_> {
    type Target = PluginHost;

    fn deref(&self) -> &Self::Target {
        // SAFETY: a write guard excludes every other reader and writer.
        unsafe { &*self.state.host.get() }
    }
}

impl DerefMut for HostWrite<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: a write guard excludes every other reader and writer.
        unsafe { &mut *self.state.host.get() }
    }
}

impl Drop for HostWrite<'_> {
    fn drop(&mut self) {
        self.state.release(self.thread);
    }
}

pub struct HostCx {
    host: PluginHostHandle,
    dirty: Arc<AtomicBool>,
}

impl std::fmt::Debug for HostCx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostCx").finish_non_exhaustive()
    }
}

impl HostCx {
    pub(crate) fn handle(&self) -> &PluginHostHandle {
        &self.host
    }

    pub(crate) fn runtime(&self) -> Runtime {
        self.host.runtime()
    }

    pub(crate) fn notify(&mut self) {
        self.dirty.store(true, Ordering::Relaxed);
    }
}

impl PluginHost {
    #[must_use]
    pub fn global<C: ?Sized>(cx: &C) -> PluginHostHandle {
        PluginHostHandle::global(cx)
    }

    #[must_use]
    pub fn try_global<C: ?Sized>(cx: &C) -> Option<PluginHostHandle> {
        PluginHostHandle::try_global(cx)
    }
}

impl PluginHostHandle {
    pub(crate) fn new(shared: Shared) -> Self {
        Self {
            shared: Arc::new(shared),
        }
    }

    #[must_use]
    pub fn cx(&self) -> HostCx {
        HostCx {
            host: self.clone(),
            dirty: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn set_engine<E: Send + 'static>(&self, engine: E) {
        *kg_process::lock(&self.shared.engine) = Some(Box::new(engine));
    }

    pub(crate) fn with_engine<E: 'static, R>(&self, work: impl FnOnce(&mut E) -> R) -> Option<R> {
        let mut guard = kg_process::lock(&self.shared.engine);
        guard.as_mut()?.downcast_mut::<E>().map(work)
    }

    pub(crate) fn weak(&self) -> WeakHost {
        WeakHost(Arc::downgrade(&self.shared))
    }

    #[must_use]
    pub fn runtime(&self) -> Runtime {
        self.shared.runtime.clone()
    }

    #[must_use]
    pub fn workspace(&self) -> WorkspaceHandle {
        self.read(&()).workspace.clone()
    }

    pub fn read<C: ?Sized>(&self, _cx: &C) -> HostRead<'_> {
        self.shared.state.read()
    }

    pub fn read_with<C: ?Sized, R>(&self, cx: &C, read: impl FnOnce(&PluginHost, &C) -> R) -> R {
        let state = self.shared.state.read();
        read(&state, cx)
    }

    pub fn update<C: std::any::Any, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut PluginHost, &mut HostCx) -> R,
    ) -> R {
        let dirty = Arc::new(AtomicBool::new(false));
        let result = {
            let mut state = self.shared.state.write();
            let mut host = HostCx {
                host: self.clone(),
                dirty: dirty.clone(),
            };
            update(&mut state, &mut host)
        };
        if dirty.load(Ordering::Relaxed) {
            let hook = kg_process::lock(&self.shared.changed).as_ref().cloned();
            let handled = hook.as_ref().is_some_and(|hook| hook(cx));
            if !handled {
                notify_changed();
            }
        }
        result
    }

    pub fn set_changed_hook(
        &self,
        hook: impl Fn(&mut dyn std::any::Any) -> bool + Send + Sync + 'static,
    ) {
        *kg_process::lock(&self.shared.changed) = Some(Arc::new(hook));
    }

    pub(crate) fn spawn<F>(&self, future: F) -> RuntimeTask<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.shared.ordered.spawn(future)
    }

    pub(crate) fn spawn_blocking<T, F>(&self, work: F) -> RuntimeTask<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        self.shared.runtime.spawn_blocking(work)
    }

    pub fn set_window_keys(&self, keys: Vec<crate::keys::Taken>) {
        self.shared.state.write().set_window_keys(keys);
    }

    pub fn quit(&self) -> impl Future<Output = ()> + Send + 'static {
        let host = self.clone();
        async move {
            let waiting = {
                let mut state = host.shared.state.write();
                state.quitting = true;
                state.previews.quit_all();
                state.stop_programs()
            };
            waiting.await;
        }
    }

    pub(crate) fn timer(&self, duration: std::time::Duration) -> kg_core::RuntimeTimer {
        self.shared.runtime.timer(duration)
    }

    pub fn set_clipboard_png<F>(&self, write: F)
    where
        F: Fn(&PluginId, Vec<u8>) -> Result<(), String> + Send + Sync + 'static,
    {
        *kg_process::lock(&self.shared.clipboard_png) = Some(Arc::new(write));
    }

    #[doc = "# Errors\nWhen no window is open or the clipboard hook refuses the bytes."]
    pub fn write_clipboard_png(&self, plugin: &PluginId, bytes: Vec<u8>) -> Result<(), String> {
        let hook = kg_process::lock(&self.shared.clipboard_png)
            .as_ref()
            .cloned();
        match hook {
            Some(write) => write(plugin, bytes),
            None => Err("no kagan window is open".into()),
        }
    }

    pub fn set_refresh(&self, refresh: impl Fn() + Send + Sync + 'static) {
        *kg_process::lock(&self.shared.refresh) = Some(Arc::new(refresh));
    }

    pub(crate) fn refresh(&self) {
        let hook = kg_process::lock(&self.shared.refresh).as_ref().cloned();
        if let Some(refresh) = hook {
            refresh();
        }
    }

    pub fn set_open_url<F>(&self, open: F)
    where
        F: Fn(&str) + Send + Sync + 'static,
    {
        *kg_process::lock(&self.shared.open_url) = Some(Arc::new(open));
    }

    #[must_use]
    pub fn open_url(&self, url: &str) -> bool {
        let hook = kg_process::lock(&self.shared.open_url).as_ref().cloned();
        match hook {
            Some(open) => {
                open(url);
                true
            }
            None => false,
        }
    }

    #[doc = "# Panics\nWhen the plugin host is not initialized."]
    #[must_use]
    pub fn global<C: ?Sized>(_cx: &C) -> Self {
        match current() {
            Some(host) => host,
            None => panic!("the plugin host is not initialized"),
        }
    }

    #[must_use]
    pub fn try_global<C: ?Sized>(_cx: &C) -> Option<Self> {
        current()
    }

    pub(crate) fn set_current(&self) {
        *kg_process::lock(registry()) = Some(self.clone());
    }
}

fn registry() -> &'static Mutex<Option<PluginHostHandle>> {
    static CURRENT: OnceLock<Mutex<Option<PluginHostHandle>>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(None))
}

fn current() -> Option<PluginHostHandle> {
    kg_process::lock(registry()).clone()
}
