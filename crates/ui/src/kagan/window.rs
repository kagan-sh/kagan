#[cfg(target_os = "macos")]
use super::dock;
use super::{Kagan, MIN_HEIGHT, TITLE, attention, layout, notify, web_panel};
use crate::kagan::dispatch;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    Action, AnyWindowHandle, App, AppContext as _, Context, Entity, Global, Task, WeakEntity,
    Window, WindowBounds, WindowOptions, px, size,
};
use kg_domain::{Op, ProjectId, ThreadId, WindowOp};
use kg_plugins::HostUi;

type Pending = Box<dyn FnOnce(&mut Kagan, &mut Window, &mut Context<Kagan>)>;

enum MainWindow {
    Opening {
        waiters: Vec<async_channel::Sender<gpui_kit::Result<()>>>,
        pending: Vec<Pending>,
    },
    Open {
        handle: AnyWindowHandle,
        kagan: WeakEntity<Kagan>,
    },
}
impl Global for MainWindow {}

#[cfg(test)]
pub(crate) fn open(cx: &mut App) -> Task<gpui_kit::Result<Entity<Kagan>>> {
    let opening = gpui_kit::open_window(window_options(cx), cx, |window, cx| {
        cx.new(|cx| Kagan::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let (handle, kagan) = opening.await?;
        cx.update(|cx| {
            crate::presentation::activate(cx);
            cx.set_global(MainWindow::Open {
                handle,
                kagan: kagan.downgrade(),
            });
        });
        Ok(kagan)
    })
}

pub(crate) fn show(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, None)
}

#[expect(
    clippy::too_many_lines,
    reason = "the single-flight show with its driver, waiter broadcast and teardown"
)]
fn show_then(cx: &mut App, act: Option<Pending>) -> Task<gpui_kit::Result<()>> {
    if let Some((handle, kagan)) = match cx.try_global::<MainWindow>() {
        Some(MainWindow::Open { handle, kagan }) => Some((*handle, kagan.clone())),
        Some(MainWindow::Opening { .. }) | None => None,
    } {
        crate::presentation::activate(cx);
        let alive = cx
            .update_window(handle, |_, window, cx| {
                crate::presentation::activate_window(window, cx);
            })
            .is_ok();
        if alive {
            if let Some(act) = act {
                _ = cx.update_window(handle, |_, window, cx| {
                    if let Some(kagan) = kagan.upgrade() {
                        kagan.update(cx, |kagan, cx| act(kagan, window, cx));
                    }
                });
            }
            return Task::ready(Ok(()));
        }
        cx.remove_global::<MainWindow>();
    }
    if cx
        .try_global::<MainWindow>()
        .is_some_and(|main| matches!(main, MainWindow::Opening { .. }))
    {
        let (sender, receiver) = async_channel::bounded(1);
        {
            let MainWindow::Opening { waiters, pending } = cx.global_mut::<MainWindow>() else {
                unreachable!("checked Opening above");
            };
            if let Some(act) = act {
                pending.push(act);
            }
            waiters.push(sender);
        }
        return cx.spawn(async move |_| receiver.recv().await.unwrap_or(Ok(())));
    }
    let mut pending = Vec::new();
    if let Some(act) = act {
        pending.push(act);
    }
    cx.set_global(MainWindow::Opening {
        waiters: Vec::new(),
        pending,
    });
    let (starter, receiver) = async_channel::bounded(1);
    {
        let MainWindow::Opening { waiters, .. } = cx.global_mut::<MainWindow>() else {
            unreachable!("set Opening above");
        };
        waiters.push(starter);
    }
    let opening = gpui_kit::open_window(window_options(cx), cx, |window, cx| {
        cx.new(|cx| Kagan::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let settled: gpui_kit::Result<()> = match opening.await {
            Ok((handle, kagan)) => {
                let entity = kagan.clone();
                let (waiters, pending) = cx.update(|cx| {
                    let opened = if cx.has_global::<MainWindow>() {
                        match cx.remove_global::<MainWindow>() {
                            MainWindow::Opening { waiters, pending } => Some((waiters, pending)),
                            MainWindow::Open { .. } => None,
                        }
                    } else {
                        None
                    };
                    let (waiters, pending) = opened.unwrap_or_default();
                    cx.set_global(MainWindow::Open {
                        handle,
                        kagan: kagan.downgrade(),
                    });
                    (waiters, pending)
                });
                cx.update(crate::presentation::activate);
                let painted = cx.update_window(handle, |_, window, cx| {
                    crate::presentation::activate_window(window, cx);
                    entity.update(cx, |kagan, cx| {
                        for act in pending {
                            act(kagan, window, cx);
                        }
                    });
                });
                match painted {
                    Ok(()) => {
                        for sender in waiters {
                            let _ = sender.try_send(Ok(()));
                        }
                        Ok(())
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        for sender in waiters {
                            let _ =
                                sender.try_send(Err(std::io::Error::other(message.clone()).into()));
                        }
                        Err(std::io::Error::other(message.clone()).into())
                    }
                }
            }
            Err(error) => {
                let message = format!("{error:#}");
                let waiters = cx.update(|cx| {
                    if cx.has_global::<MainWindow>() {
                        match cx.remove_global::<MainWindow>() {
                            MainWindow::Opening { waiters, .. } => waiters,
                            MainWindow::Open { .. } => Vec::new(),
                        }
                    } else {
                        Vec::new()
                    }
                });
                for sender in waiters {
                    let _ = sender.try_send(Err(std::io::Error::other(message.clone()).into()));
                }
                Err(std::io::Error::other(message.clone()).into())
            }
        };
        let _ = settled;
    })
    .detach();
    cx.spawn(async move |_| receiver.recv().await.unwrap_or(Ok(())))
}

pub(crate) fn watch_waiting(cx: &mut App) {
    attention::init(cx);
    super::ask_form::init(cx);
    #[cfg(target_os = "macos")]
    dock::watch(cx);
    notify::init(cx);
    notify::watch(cx);
}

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

// Kagan's own windows: the main window and the About window, sorted by WindowId. A plugin's
// windows are never among them, hidden or not.
pub(crate) fn kagan_windows(cx: &App) -> Vec<AnyWindowHandle> {
    let open = cx.windows();
    let mut handles: Vec<_> = front(cx)
        .map(|(handle, _)| handle)
        .into_iter()
        .chain(crate::about::shown(cx))
        .filter(|handle| open.contains(handle))
        .collect();
    handles.sort_by_key(AnyWindowHandle::window_id);
    handles
}

pub(crate) fn show_settings(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, Some(Box::new(Kagan::open_settings)))
}

pub(crate) fn show_skills(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, Some(Box::new(Kagan::show_skills)))
}

pub(crate) fn show_design(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, Some(Box::new(Kagan::open_design)))
}

pub(crate) fn show_automations(
    project: Option<ProjectId>,
    cx: &mut App,
) -> Task<gpui_kit::Result<()>> {
    show_then(
        cx,
        Some(Box::new(move |kagan, window, cx| {
            kagan.show_automations(project.clone(), window, cx);
        })),
    )
}

pub(crate) fn show_project_settings(
    project: ProjectId,
    cx: &mut App,
) -> Task<gpui_kit::Result<()>> {
    show_then(
        cx,
        Some(Box::new(move |kagan, window, cx| {
            let _ = kagan.open_project_page(project, window, cx);
        })),
    )
}

pub(crate) fn show_plugin_settings(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, Some(Box::new(Kagan::manage_plugins)))
}

pub(crate) fn open_thread(id: &ThreadId, cx: &mut App) {
    with_front(cx, |kagan, window, cx| kagan.open_thread(id, window, cx));
}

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

pub(crate) fn start_plugin(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, Some(Box::new(Kagan::add_plugin)))
}

pub(crate) fn start_skill(cx: &mut App) -> Task<gpui_kit::Result<()>> {
    show_then(cx, Some(Box::new(Kagan::ask_for_skill)))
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

pub(crate) fn release_window(this: &mut Kagan, cx: &mut App) {
    web_panel::clear(cx);
    let id = this.window.window_id();
    this.cancel_build_start();
    this.slots.surface_check = None;
    this.slots.surface_hold = false;
    if let Some(host) = HostUi::global(cx) {
        host.update(cx, |host, cx| host.remove_window(id, cx));
    }
}

pub(crate) fn window_options(cx: &mut App) -> WindowOptions {
    crate::prepare_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(
                    px(crate::design::geometry::review::WINDOW_DEFAULT_WIDTH),
                    px(crate::design::geometry::review::WINDOW_DEFAULT_HEIGHT),
                ),
                cx,
            ))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some(TITLE.into()),
                traffic_light_position: Some(gpui_kit::point(
                    px(crate::design::geometry::shell::TRAFFIC_LIGHT_X),
                    px(crate::design::geometry::shell::TRAFFIC_LIGHT_Y),
                )),
                ..TitleBar::title_bar_options()
            }),
            window_min_size: Some(size(
                px(layout::CENTER_MIN + layout::LEFT_RANGE.0),
                px(MIN_HEIGHT),
            )),
            ..TitleBar::window_options()
        },
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::window_options;

    #[gpui_kit::test]
    fn traffic_lights_center_in_top_chrome_strip(cx: &mut gpui_kit::TestAppContext) {
        let options = cx.update(window_options);
        let pos = options
            .titlebar
            .and_then(|t| t.traffic_light_position)
            .expect("traffic_light_position");
        let x = f32::from(pos.x);
        let y = f32::from(pos.y);
        let strip_top = crate::design::fixed::PAGE_INSET;
        let strip_bottom = strip_top + crate::design::fixed::HEADER_HEIGHT;
        assert!(x >= 12. && x + 54. < crate::design::fixed::TRAFFIC_LIGHT_INSET);
        assert!(y > strip_top && y + 12. < strip_bottom);
    }
}
