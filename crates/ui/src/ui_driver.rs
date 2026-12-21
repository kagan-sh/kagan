use std::path::{Path, PathBuf};
use std::rc::Rc;
#[cfg(not(target_os = "macos"))]
use std::sync::Arc;
#[cfg(not(target_os = "macos"))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_os = "macos"))]
use std::time::Duration;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, ElementId, Pixels, ScrollDelta, Task, point, px,
};
use kg_core::{UiJob, Workspace};
use kg_domain::{
    BrowserOp, BrowserSnapshot, DiffOp, DropSide, OpError, OpResult, PageAction, PluginId,
    SurfaceOp, UI_PERSON_ONLY, UI_UNAVAILABLE, UiElement, UiOp, UiSnapshot,
};

use crate::kagan::browser::{act, snapshot};

pub(crate) fn install(cx: &mut App) {
    Workspace::global(cx).update(cx, |workspace, _| {
        workspace.set_ui_driver(Rc::new(|job, cx| match job {
            UiJob::NewTheme { id, from } => crate::theme::new_theme(&id, from.as_deref(), cx),
            UiJob::Preview { thread, path } => {
                crate::show_preview(thread, path, cx);
                Task::ready(Ok(OpResult::Done))
            }
            UiJob::Browser(op) => browser(op, cx),
            UiJob::Diff(op) => diff(op, cx),
            UiJob::Op(UiOp::Screenshot { window, path }) => screenshot(window, path, cx),
            UiJob::Op(UiOp::Design) => {
                let shown = crate::kagan::show_design(cx);
                cx.spawn(async move |_| {
                    shown
                        .await
                        .map(|()| OpResult::Done)
                        .map_err(|error| OpError::Failed(error.to_string()))
                })
            }
            UiJob::Op(op) => cx.spawn(async move |cx| drive(op, cx).await),
            UiJob::Surface(op) if op.act().is_some() => {
                cx.spawn(async move |cx| crate::kagan::web_panel::agent::run(op, cx).await)
            }
            UiJob::Surface(op) => cx.spawn(async move |cx| drive_surface(op, cx).await),
        }));
    });
}

fn browser(op: BrowserOp, cx: &mut App) -> Task<Result<OpResult, OpError>> {
    cx.spawn(async move |cx| crate::kagan::browser::agent::run(op, cx).await)
}

fn diff(op: DiffOp, cx: &mut App) -> Task<Result<OpResult, OpError>> {
    let Some((handle, kagan)) = crate::kagan::front(cx) else {
        return Task::ready(Err(OpError::NotFound("no open window".into())));
    };
    Task::ready(
        match cx.update_window(handle, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.diff_op(op, window, cx))
        }) {
            Ok(result) => result,
            Err(_) => Err(OpError::NotFound("no open window".into())),
        },
    )
}

#[cfg(target_os = "macos")]
fn screenshot(window: u32, path: PathBuf, cx: &mut App) -> Task<Result<OpResult, OpError>> {
    cx.spawn(async move |cx| capture_scene(window, path, cx).await)
}

#[cfg(not(target_os = "macos"))]
fn screenshot(window: u32, path: PathBuf, cx: &mut App) -> Task<Result<OpResult, OpError>> {
    if crate::presentation::is_offscreen(cx) {
        return Task::ready(Err(OpError::Failed(
            kg_domain::UI_SCREENSHOT_UNAVAILABLE.into(),
        )));
    }
    cx.spawn(async move |cx| capture_after_present(window, path, cx).await)
}

fn closed() -> OpError {
    OpError::Failed("window closed".into())
}

async fn drive(op: UiOp, cx: &mut gpui::AsyncApp) -> Result<OpResult, OpError> {
    if let UiOp::Snapshot { window } = op {
        return snapshot_with_pages(window, cx).await;
    }
    if let Some(done) = page_action(&op, cx).await? {
        return Ok(done);
    }
    drive_native(op, cx)
}

fn drive_native(op: UiOp, cx: &mut gpui::AsyncApp) -> Result<OpResult, OpError> {
    let _armed = crate::synthetic::arm();
    let index = window_index(&op);
    let handle = cx.update(|cx| window_at(cx, index).ok_or_else(|| missing_window(cx, index)))?;
    let result = cx
        .update_window(handle, |_, window, cx| {
            crate::synthetic::with_active(|| run_op(op, window, cx))
        })
        .map_err(|_| closed())?;
    if crate::synthetic::take_person_blocked() {
        return Err(OpError::Invalid(UI_PERSON_ONLY.into()));
    }
    result
}

fn page_ref(element_id: &str) -> Option<(&str, u32)> {
    let (parent, ref_id) = element_id.rsplit_once('/')?;
    Some((parent, ref_id.parse().ok()?))
}

fn page_target(element_id: &str, cx: &mut gpui::AsyncApp) -> Option<(PluginId, String, u32)> {
    let (parent, ref_id) = page_ref(element_id)?;
    cx.update(|cx| crate::kagan::web_panel::panel_for_node(parent, cx))
        .map(|(plugin, panel)| (plugin, panel, ref_id))
}

async fn run_page_script(
    plugin: &PluginId,
    panel: &str,
    parent: &str,
    handle: AnyWindowHandle,
    index: u32,
    script: &str,
    cx: &mut gpui::AsyncApp,
) -> Result<OpResult, OpError> {
    let shown = cx
        .update_window(handle, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
            crate::ui_dispatch::snapshot(window, index)
                .elements
                .into_iter()
                .any(|element| element.id == parent && element.visible)
        })
        .map_err(|_| closed())?;
    if !shown {
        return Err(OpError::NotFound("the web panel is not on screen".into()));
    }
    let text = crate::kagan::web_panel::evaluate_action(plugin, panel, script, handle, cx).await?;
    snapshot::parse_info(&text)?;
    Ok(OpResult::Done)
}

async fn page_action(op: &UiOp, cx: &mut gpui::AsyncApp) -> Result<Option<OpResult>, OpError> {
    if let UiOp::Drag {
        from,
        to,
        at,
        within,
        hold,
        window,
    } = op
    {
        return page_drag(from, to, *at, within.as_deref(), *hold, *window, cx).await;
    }
    let (element_id, index) = match op {
        UiOp::Click {
            element_id, window, ..
        }
        | UiOp::Fill {
            element_id, window, ..
        }
        | UiOp::Press {
            element_id, window, ..
        }
        | UiOp::Select {
            element_id, window, ..
        }
        | UiOp::Scroll {
            element_id, window, ..
        } => (element_id, *window),
        _ => return Ok(None),
    };
    let Some((plugin, panel, ref_id)) = page_target(element_id, cx) else {
        return match op {
            UiOp::Fill { .. } => Err(OpError::Invalid(
                "fill needs a web page ref; use kg ui click and kg ui type for kagan's own fields"
                    .into(),
            )),
            UiOp::Press { .. } => Err(OpError::Invalid(
                "press needs a web page ref; use kg ui key for kagan's own controls".into(),
            )),
            UiOp::Select { .. } => Err(OpError::Invalid("select needs a web page ref".into())),
            _ => Ok(None),
        };
    };
    let handle = cx.update(|cx| window_at(cx, index).ok_or_else(|| missing_window(cx, index)))?;
    let parent = page_ref(element_id).map_or("", |(parent, _)| parent);
    let action = match op {
        UiOp::Click { .. } => PageAction::Click { ref_id },
        UiOp::Fill { text, .. } => PageAction::Fill { ref_id, text },
        UiOp::Press { key, .. } => PageAction::Press { key },
        UiOp::Select { option, .. } => PageAction::Select { ref_id, option },
        UiOp::Scroll { dy, .. } => PageAction::Scroll { dy: *dy },
        _ => return Ok(None),
    };
    let script = act::script(&action).map_err(OpError::Invalid)?;
    Ok(Some(
        run_page_script(&plugin, &panel, parent, handle, index, &script, cx).await?,
    ))
}

async fn page_drag(
    from: &str,
    to: &str,
    at: DropSide,
    within: Option<&str>,
    hold: bool,
    index: u32,
    cx: &mut gpui::AsyncApp,
) -> Result<Option<OpResult>, OpError> {
    let from_target = page_target(from, cx);
    let to_target = page_target(to, cx);
    if from_target.is_none() && to_target.is_none() {
        return Ok(None);
    }
    cx.update(|cx| crate::ui_dispatch::ensure_no_active_drag(cx))?;
    let (Some((plugin, panel, from_ref)), Some((to_plugin, to_panel, to_ref))) =
        (from_target, to_target)
    else {
        return Err(OpError::Invalid(
            "drag cannot cross between a web page and kagan's own controls".into(),
        ));
    };
    if plugin != to_plugin || panel != to_panel {
        return Err(OpError::Invalid(
            "a web page drag needs both refs on the same panel".into(),
        ));
    }
    if within.is_some() {
        return Err(OpError::Invalid(
            "drag --within needs kagan's own controls; a web page ref is already the control"
                .into(),
        ));
    }
    if hold {
        return Err(OpError::Invalid(
            "drag --hold needs kagan's own controls; a web page drag runs in one step".into(),
        ));
    }
    let handle = cx.update(|cx| window_at(cx, index).ok_or_else(|| missing_window(cx, index)))?;
    let parent = page_ref(from).map_or("", |(parent, _)| parent);
    let script = act::drag(from_ref, to_ref, at);
    Ok(Some(
        run_page_script(&plugin, &panel, parent, handle, index, &script, cx).await?,
    ))
}

async fn snapshot_with_pages(index: u32, cx: &mut gpui::AsyncApp) -> Result<OpResult, OpError> {
    let handle = cx.update(|cx| window_at(cx, index).ok_or_else(|| missing_window(cx, index)))?;
    let base = cx
        .update_window(handle, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
            crate::ui_dispatch::snapshot(window, index)
        })
        .map_err(|_| closed())?;
    let panels = cx.update(|cx| crate::kagan::web_panel::panels(cx));
    let mut pages = Vec::new();
    let mut notes = Vec::new();
    for element in &base.elements {
        if !element.visible {
            continue;
        }
        let Some((plugin, panel)) = panels
            .iter()
            .find(|(id, _, _)| id == &element.id)
            .map(|(_, plugin, panel)| (plugin.clone(), panel.clone()))
        else {
            continue;
        };
        if !cx.update(|cx| crate::kagan::web_panel::has_page(&plugin, &panel, cx)) {
            continue;
        }
        let answer = crate::kagan::web_panel::evaluate_snapshot(
            &plugin,
            &panel,
            snapshot::SNAPSHOT,
            handle,
            cx,
        )
        .await;
        match answer.and_then(|text| snapshot::parse_snapshot(&text)) {
            Ok(page) => pages.push((element.id.clone(), page)),
            Err(error) => notes.push((element.id.clone(), error.to_string())),
        }
    }
    Ok(OpResult::Ui(merge_pages(base, pages, notes)))
}

fn merge_pages(
    snapshot: UiSnapshot,
    pages: Vec<(String, BrowserSnapshot)>,
    notes: Vec<(String, String)>,
) -> UiSnapshot {
    let mut pages: std::collections::BTreeMap<_, _> = pages.into_iter().collect();
    let mut notes: std::collections::BTreeMap<_, _> = notes.into_iter().collect();
    let mut elements = Vec::with_capacity(snapshot.elements.len());
    for element in snapshot.elements {
        let page = pages.remove(&element.id);
        let note = notes.remove(&element.id);
        let parent_id = element.id.clone();
        let parent_path = element.path.clone();
        let bounds = element.bounds.clone();
        let visible = element.visible;
        elements.push(element);
        if let Some(error) = note {
            let id = format!("{parent_id}/note");
            let mut path = parent_path;
            path.push(id.clone());
            elements.push(UiElement {
                id,
                path,
                role: Some("Label".into()),
                label: Some(
                    "The page could not be read. Close and reopen the panel to try again.".into(),
                ),
                value: None,
                bounds,
                focused: Some(false),
                disabled: Some(false),
                selected: None,
                visible,
                hint: Some(error),
            });
            continue;
        }
        let Some(page) = page else {
            continue;
        };
        for control in page.controls {
            let id = format!("{parent_id}/{}", control.ref_id);
            let mut path = parent_path.clone();
            path.push(id.clone());
            elements.push(UiElement {
                id,
                path,
                role: Some(control.role),
                label: Some(control.name),
                value: control.value,
                bounds: bounds.clone(),
                focused: Some(control.focused),
                disabled: Some(control.disabled),
                selected: control.checked,
                visible,
                hint: None,
            });
        }
    }
    UiSnapshot {
        window: snapshot.window,
        elements,
    }
}

async fn drive_surface(op: SurfaceOp, cx: &mut gpui::AsyncApp) -> Result<OpResult, OpError> {
    let warmed = cx.update(|cx| {
        crate::kagan::warm_surface(&op, cx).map(|task| cx.spawn(async move |_| task.await))
    });
    let warmed = match warmed {
        Some(task) => Some(task.await),
        None => None,
    };
    cx.update(|cx| {
        let Some((handle, kagan)) = crate::kagan::front(cx) else {
            return Err(OpError::Failed(UI_UNAVAILABLE.into()));
        };
        match cx.update_window(handle, |_, window, cx| {
            let step = kagan.update(cx, |kagan, cx| kagan.commit(op, None, window, cx, warmed))?;
            match step {
                crate::kagan::SurfaceCommit::Ready(result) => Ok(*result),
                crate::kagan::SurfaceCommit::Paint => {
                    crate::kagan::paint_then_settle(&kagan, window, cx)
                }
            }
        }) {
            Ok(inner) => inner,
            Err(_) => Err(closed()),
        }
    })
}

#[cfg(not(target_os = "macos"))]
fn publish(
    claimed: &AtomicBool,
    sender: &async_channel::Sender<Result<(Target, bool), OpError>>,
    window: &gpui::Window,
) {
    if claimed.swap(true, Ordering::SeqCst) {
        return;
    }
    let target = window_target(window).map(|target| (target, true));
    let _ = sender.try_send(target); // The caller may have stopped waiting; then no one reads the result.
}

// A covered, minimized, or sleeping window stops its display link, so
// `on_next_frame` never runs. Capture the last presented buffer instead of
// waiting for a frame that will not come. If a visible window still does not
// present, capture that buffer rather than failing the screenshot.
#[cfg(not(target_os = "macos"))]
async fn capture_after_present(
    index: u32,
    path: PathBuf,
    cx: &mut gpui::AsyncApp,
) -> Result<OpResult, OpError> {
    let handle = cx.update(|cx| window_at(cx, index).ok_or_else(|| missing_window(cx, index)))?;
    let visible = cx
        .update_window(handle, |_, window, cx| {
            window.refresh();
            crate::ui_dispatch::render_frame(window, cx);
            window.is_visible()
        })
        .map_err(|_| closed())?;
    if !visible {
        let target = target_in(handle, cx)?;
        let (pages, scale) = pages_in(handle, cx)?;
        return shoot(target, path, false, pages, scale, cx).await;
    }
    let (sender, receiver) = async_channel::bounded(1);
    let claimed = Arc::new(AtomicBool::new(false));
    cx.update_window(handle, {
        let sender = sender.clone();
        let claimed = Arc::clone(&claimed);
        move |_, window, _| {
            window.refresh();
            window.on_next_frame(move |window, _| {
                window.refresh();
                let sender = sender.clone();
                let claimed = Arc::clone(&claimed);
                window.on_next_frame(move |window, _| publish(&claimed, &sender, window));
            });
        }
    })
    .map_err(|_| closed())?;
    cx.spawn({
        let sender = sender.clone();
        let claimed = Arc::clone(&claimed);
        async move |cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if claimed.swap(true, Ordering::SeqCst) {
                return;
            }
            let target = target_in(handle, cx).map(|target| (target, false));
            let _ = sender.try_send(target); // The caller may have stopped waiting; then no one reads the result.
        }
    })
    .detach();
    let (target, current) = receiver
        .recv()
        .await
        .map_err(|_| OpError::Failed("screenshot cancelled".into()))??;
    let (pages, scale) = pages_in(handle, cx)?;
    shoot(target, path, current, pages, scale, cx).await
}

struct PageCapture {
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    image: Task<Result<kg_webview::Image, kg_webview::CaptureError>>,
}

struct PagePixels {
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    image: kg_webview::Image,
}

fn start_pages(handle: AnyWindowHandle, cx: &mut App) -> Vec<PageCapture> {
    crate::web_page::visible_views(cx, handle)
        .into_iter()
        .map(|view| {
            let view = view.read(cx);
            PageCapture {
                bounds: view.bounds(),
                clip: view.clip(),
                image: view.capture(),
            }
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn pages_in(
    handle: AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(Vec<PageCapture>, f32), OpError> {
    cx.update_window(handle, |_, window, cx| {
        Ok((start_pages(handle, cx), window.scale_factor()))
    })
    .map_err(|_| closed())?
}

async fn collect_pages(pages: Vec<PageCapture>) -> Result<Vec<PagePixels>, OpError> {
    let mut pixels = Vec::with_capacity(pages.len());
    for page in pages {
        let image = page
            .image
            .await
            .map_err(|error| OpError::Failed(error.to_string()))?;
        pixels.push(PagePixels {
            bounds: page.bounds,
            clip: page.clip,
            image,
        });
    }
    Ok(pixels)
}

fn composite_pages(scene: &mut image::RgbaImage, pages: &[PagePixels], scale: f32) {
    for page in pages {
        kg_webview::composite(scene, &page.image, page.bounds, page.clip, scale);
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClientCrop {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

// `PrintWindow` paints the whole window rect, frame included; page bounds are client coordinates.
#[cfg(any(target_os = "windows", test))]
fn client_crop(
    window: WindowRect,
    client_origin: (i32, i32),
    client_size: (i32, i32),
) -> Option<ClientCrop> {
    let window_width = i64::from(window.right) - i64::from(window.left);
    let window_height = i64::from(window.bottom) - i64::from(window.top);
    let x = i64::from(client_origin.0) - i64::from(window.left);
    let y = i64::from(client_origin.1) - i64::from(window.top);
    let width = i64::from(client_size.0);
    let height = i64::from(client_size.1);
    if x < 0
        || y < 0
        || width <= 0
        || height <= 0
        || x + width > window_width
        || y + height > window_height
    {
        return None;
    }
    Some(ClientCrop {
        x: u32::try_from(x).ok()?,
        y: u32::try_from(y).ok()?,
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
    })
}

// The native id is read on the window's thread; the capture itself runs off it.
#[cfg(not(target_os = "macos"))]
fn target_in(handle: AnyWindowHandle, cx: &mut gpui::AsyncApp) -> Result<Target, OpError> {
    cx.update_window(handle, |_, window, _| window_target(window))
        .map_err(|_| closed())?
}

#[cfg(not(target_os = "macos"))]
async fn shoot(
    target: Target,
    path: PathBuf,
    current: bool,
    pages: Vec<PageCapture>,
    scale: f32,
    cx: &mut gpui::AsyncApp,
) -> Result<OpResult, OpError> {
    let pages = collect_pages(pages).await?;
    if pages.is_empty() {
        return cx
            .background_executor()
            .spawn(async move { captured(target, &path, current) })
            .await;
    }
    cx.background_executor()
        .spawn(async move {
            capture_target(target, &path)?;
            let mut scene = image::open(&path)
                .map_err(|error| OpError::Failed(error.to_string()))?
                .to_rgba8();
            composite_pages(&mut scene, &pages, scale);
            write_png(&scene, &path)?;
            Ok(OpResult::Capture {
                path: path.display().to_string(),
                current,
            })
        })
        .await
}

#[cfg(not(target_os = "macos"))]
fn captured(target: Target, path: &Path, current: bool) -> Result<OpResult, OpError> {
    capture_target(target, path).map(|()| OpResult::Capture {
        path: path.display().to_string(),
        current,
    })
}

// The window renders its own scene to an image: a visible window needs no Screen Recording permission, and an offscreen one needs no present.
#[cfg(target_os = "macos")]
async fn capture_scene(
    index: u32,
    path: PathBuf,
    cx: &mut gpui::AsyncApp,
) -> Result<OpResult, OpError> {
    let handle = cx.update(|cx| window_at(cx, index).ok_or_else(|| missing_window(cx, index)))?;
    let captured = cx
        .update_window(handle, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
            let image = window
                .render_to_image()
                .map_err(|error| OpError::Failed(error.to_string()))?;
            let pages = start_pages(handle, cx);
            Ok::<_, OpError>((image, pages, window.scale_factor()))
        })
        .map_err(|_| closed())?;
    let (mut image, pages, scale) = captured?;
    let pages = collect_pages(pages).await?;
    composite_pages(&mut image, &pages, scale);
    write_png(&image, &path)?;
    Ok(OpResult::Capture {
        path: path.display().to_string(),
        current: true,
    })
}

// The image is staged beside the destination and renamed over it only once it is written, as the
// window capture does, so an older file is never reported as the new capture.
pub(crate) fn write_png(image: &image::RgbaImage, path: &Path) -> Result<(), OpError> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(folder)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let staged = folder.join(format!("kg-capture-{}-{nanos}.png", std::process::id()));
    let written = image
        .save_with_format(&staged, image::ImageFormat::Png)
        .map_err(|error| OpError::Failed(error.to_string()));
    if written.is_err() {
        let _ = std::fs::remove_file(&staged); // Best effort: the error to report is `written`.
        return written;
    }
    std::fs::rename(&staged, path).map_err(OpError::from)
}

fn window_index(op: &UiOp) -> u32 {
    match op {
        UiOp::Snapshot { window }
        | UiOp::Click { window, .. }
        | UiOp::Fill { window, .. }
        | UiOp::Type { window, .. }
        | UiOp::Press { window, .. }
        | UiOp::Select { window, .. }
        | UiOp::Key { window, .. }
        | UiOp::Attach { window, .. }
        | UiOp::Scroll { window, .. }
        | UiOp::Drag { window, .. }
        | UiOp::Drop { window }
        | UiOp::Screenshot { window, .. }
        | UiOp::Resize { window, .. } => *window,
        // Design opens the front window itself, before `drive` runs.
        UiOp::Design => 0,
    }
}

fn window_at(cx: &App, index: u32) -> Option<AnyWindowHandle> {
    crate::kagan::kagan_windows(cx).get(index as usize).copied()
}

fn missing_window(cx: &App, index: u32) -> OpError {
    OpError::NotFound(no_window_message(
        index,
        crate::kagan::kagan_windows(cx).len(),
    ))
}

// An offscreen app starts with no window until `kg open` makes one, so say that when there is none.
fn no_window_message(index: u32, open: usize) -> String {
    match open {
        0 => "no window yet: run kg open".into(),
        open => format!(
            "no window {index}; the open windows are numbered 0 to {}",
            open - 1
        ),
    }
}

#[cfg(test)]
mod tests;

fn run_op(op: UiOp, window: &mut gpui::Window, cx: &mut App) -> Result<OpResult, OpError> {
    crate::ui_dispatch::render_frame(window, cx);
    match op {
        UiOp::Snapshot { window: index } => {
            Ok(OpResult::Ui(crate::ui_dispatch::snapshot(window, index)))
        }
        UiOp::Click {
            element_id, within, ..
        } => {
            let element_id = ElementId::from(element_id);
            let within = within.map(ElementId::from);
            crate::ui_dispatch::click_within(window, &element_id, within.as_ref(), cx)?;
            flush(window, cx);
            Ok(OpResult::Done)
        }
        UiOp::Type { text, .. } => {
            crate::ui_dispatch::input(window, &text, cx)?;
            Ok(OpResult::Done)
        }
        UiOp::Key { keystroke, .. } => {
            crate::ui_dispatch::press(window, &keystroke, cx)?;
            flush(window, cx);
            Ok(OpResult::Done)
        }
        UiOp::Attach { path, .. } => {
            crate::kagan::chat::attach_file(path, window, cx)?;
            flush(window, cx);
            Ok(OpResult::Done)
        }
        UiOp::Scroll {
            element_id,
            within,
            dy,
            ..
        } => {
            let delta = ScrollDelta::Pixels(point(px(0.), px(dy)));
            let element_id = ElementId::from(element_id);
            let within = within.map(ElementId::from);
            crate::ui_dispatch::scroll_within(window, &element_id, within.as_ref(), delta, cx)?;
            Ok(OpResult::Done)
        }
        UiOp::Drag {
            from,
            to,
            at,
            within,
            hold,
            ..
        } => {
            let within = within.map(ElementId::from);
            crate::ui_dispatch::drag_within(
                window,
                &ElementId::from(from),
                &ElementId::from(to),
                within.as_ref(),
                at,
                hold,
                cx,
            )?;
            flush(window, cx);
            Ok(OpResult::Done)
        }
        UiOp::Drop { .. } => {
            crate::ui_dispatch::drop_held(window, cx)?;
            flush(window, cx);
            Ok(OpResult::Done)
        }
        // A person's window keeps its size: a proof that needs a narrow state runs offscreen.
        UiOp::Resize { width, height, .. } => {
            if !crate::presentation::is_offscreen(cx) {
                return Err(OpError::Invalid(kg_domain::UI_RESIZE_VISIBLE.into()));
            }
            window.resize(gpui::size(px(f32::from(width)), px(f32::from(height))));
            window.refresh();
            flush(window, cx);
            Ok(OpResult::Done)
        }
        UiOp::Fill { .. } | UiOp::Press { .. } | UiOp::Select { .. } => {
            Err(OpError::Invalid("these verbs drive a web page ref".into()))
        }
        UiOp::Screenshot { .. } | UiOp::Design => Err(OpError::Failed(UI_UNAVAILABLE.into())),
    }
}

fn flush(window: &mut gpui::Window, cx: &mut App) {
    for _ in 0..8 {
        crate::ui_dispatch::render_frame(window, cx);
    }
}

#[cfg(not(target_os = "macos"))]
type Target = isize;

#[cfg(not(target_os = "macos"))]
fn window_target(window: &gpui::Window) -> Result<Target, OpError> {
    #[cfg(target_os = "windows")]
    {
        windows::hwnd(window)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        Err(OpError::Failed(kg_domain::UI_SCREENSHOT_UNAVAILABLE.into()))
    }
}

#[cfg(not(target_os = "macos"))]
fn capture_target(target: Target, path: &Path) -> Result<(), OpError> {
    #[cfg(target_os = "windows")]
    {
        windows::capture(target, path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (target, path);
        Err(OpError::Failed(kg_domain::UI_SCREENSHOT_UNAVAILABLE.into()))
    }
}

#[cfg(target_os = "windows")]
mod windows;
