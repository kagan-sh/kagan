use std::any::{Any, TypeId};
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use kg_core::Runtime;
use kg_core::test_support::{BackgroundExecutor, ForegroundExecutor, Task, TestAppContext};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowId(u64);

impl WindowId {
    #[must_use]
    pub(crate) fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowHandle {
    id: u64,
}

impl WindowHandle {
    #[must_use]
    pub(crate) fn window_id(self) -> WindowId {
        WindowId(self.id)
    }
}

type QuitCallback =
    Box<dyn FnOnce(&mut TestContext) -> Pin<Box<dyn Future<Output = ()> + 'static>>>;

#[derive(Clone)]
pub(crate) struct TestContext {
    inner: TestAppContext,
    pub(crate) background_executor: BackgroundExecutor,
    globals: Rc<RefCell<HashMap<TypeId, Box<dyn Any>>>>,
    windows: Rc<RefCell<Vec<WindowHandle>>>,
    quit: Rc<RefCell<Vec<QuitCallback>>>,
}

impl TestContext {
    pub(crate) fn run<R>(run: impl FnOnce(&mut Self) -> R) -> R {
        let mut cx = Self::new();
        run(&mut cx)
    }

    pub(crate) fn new() -> Self {
        let inner = TestAppContext::new();
        let background_executor = inner.background_executor.clone();
        Self {
            inner,
            background_executor,
            globals: Rc::new(RefCell::new(HashMap::new())),
            windows: Rc::new(RefCell::new(Vec::new())),
            quit: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub(crate) fn runtime(&self) -> Runtime {
        self.inner.runtime()
    }

    pub(crate) fn update<R>(&mut self, update: impl FnOnce(&mut Self) -> R) -> R {
        update(self)
    }

    pub(crate) fn read<R>(&self, read: impl FnOnce(&Self) -> R) -> R {
        read(self)
    }

    pub(crate) fn run_until_parked(&self) {
        self.inner.run_until_parked();
    }

    pub(crate) fn executor(&self) -> &BackgroundExecutor {
        self.inner.executor()
    }

    pub(crate) fn foreground_executor(&self) -> &ForegroundExecutor {
        self.inner.foreground_executor()
    }

    pub(crate) fn global<T: 'static>(&self) -> Ref<'_, T> {
        Ref::map(self.globals.borrow(), |globals| {
            globals
                .get(&TypeId::of::<T>())
                .and_then(|value| value.downcast_ref::<T>())
                .expect("global was not set")
        })
    }

    pub(crate) fn set_global<T: 'static>(&self, value: T) {
        self.globals
            .borrow_mut()
            .insert(TypeId::of::<T>(), Box::new(value));
    }

    pub(crate) fn add_window<F, E>(&self, _build: F) -> WindowHandle
    where
        F: FnOnce(&mut Self, &mut Self) -> E,
    {
        let mut windows = self.windows.borrow_mut();
        let handle = WindowHandle {
            id: windows.len() as u64 + 1,
        };
        windows.push(handle);
        handle
    }

    pub(crate) fn windows(&self) -> Vec<WindowHandle> {
        self.windows.borrow().clone()
    }

    pub(crate) fn spawn<F, R>(&self, future: F) -> Task<R>
    where
        F: std::ops::AsyncFnOnce(&mut TestContext) -> R + 'static,
        R: 'static,
    {
        let mut context = self.clone();
        self.inner
            .foreground_executor()
            .spawn(async move { future(&mut context).await })
    }

    pub(crate) fn on_app_quit<F, Fut>(&self, callback: F)
    where
        F: FnOnce(&mut TestContext) -> Fut + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        let callback: QuitCallback = Box::new(move |cx| Box::pin(callback(cx)));
        self.quit.borrow_mut().push(callback);
    }

    #[cfg(unix)]
    pub(crate) fn quit(&mut self) {
        let callbacks = std::mem::take(&mut *self.quit.borrow_mut());
        for callback in callbacks {
            let mut context = self.clone();
            let future = callback(&mut context);
            self.inner.foreground_executor().block_test(future);
        }
    }
}

impl std::fmt::Debug for TestContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestContext").finish_non_exhaustive()
    }
}
