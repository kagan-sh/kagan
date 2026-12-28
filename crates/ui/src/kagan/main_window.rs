use crate::kagan::{Kagan, dispatch};
use gpui::{
    Action, AnyWindowHandle, App, AppContext as _, Context, Entity, Global, WeakEntity, Window,
};
use kg_domain::{Op, ThreadId, WindowOp};

pub(super) type Pending = Box<dyn FnOnce(&mut Kagan, &mut Window, &mut Context<Kagan>)>;

pub(super) enum MainWindow {
    Opening {
        waiters: Vec<async_channel::Sender<gpui::Result<()>>>,
        pending: Vec<Pending>,
    },
    Open {
        handle: AnyWindowHandle,
        kagan: WeakEntity<Kagan>,
    },
}

impl Global for MainWindow {}

pub(crate) fn shows(id: &ThreadId, cx: &App) -> bool {
    cx.try_global::<MainWindow>()
        .and_then(|open| match open {
            MainWindow::Open { kagan, .. } => kagan.upgrade(),
            MainWindow::Opening { .. } => None,
        })
        .is_some_and(|kagan| kagan.read(cx).shown_thread(cx).as_ref() == Some(id))
}

pub(crate) fn front(cx: &App) -> Option<(AnyWindowHandle, Entity<Kagan>)> {
    let open = cx.try_global::<MainWindow>()?;
    match open {
        MainWindow::Open { handle, kagan } => Some((*handle, kagan.upgrade()?)),
        MainWindow::Opening { .. } => None,
    }
}

pub(crate) fn open_thread(id: &ThreadId, cx: &mut App) {
    with_front(cx, |kagan, window, cx| kagan.open_thread(id, window, cx));
}

#[cfg(feature = "desktop")]
pub(crate) fn show_preview(thread: Option<ThreadId>, path: String, cx: &mut App) {
    if front(cx).is_none() {
        return;
    }
    crate::presentation::activate(cx);
    with_front(cx, |kagan, window, cx| {
        if let Some(id) = thread.as_ref()
            && kagan.shown_thread(cx).as_ref() != Some(id)
        {
            kagan.select(id.clone(), window, cx);
        }
        kagan.show_preview(thread, path, window, cx);
    });
}

pub(crate) fn with_front(
    cx: &mut App,
    act: impl FnOnce(&mut Kagan, &mut Window, &mut Context<Kagan>),
) {
    let Some((handle, kagan)) = front(cx) else {
        return;
    };
    _ = cx.update_window(handle, |_, window, cx| {
        kagan.update(cx, |kagan, cx| act(kagan, window, cx));
    });
}

pub(super) fn dispatch(op: WindowOp, cx: &mut App) {
    dispatch::logged(Op::Window(op), cx);
}

pub(super) fn bind<A: Action>(cx: &mut App, op: WindowOp) {
    cx.on_action(move |_: &A, cx| dispatch(op, cx));
}
