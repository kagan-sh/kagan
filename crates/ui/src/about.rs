use std::path::Path;
use std::time::Duration;

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, ClipboardItem, Context, FocusHandle,
    Global, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    TitlebarOptions, Window, WindowBounds, WindowOptions, actions, div, point, px, size,
};
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};

use crate::kagan::actions::Close;
use crate::theme::{SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::{FrameBounds, UiObserveExt as _, frame_scope};
use crate::ui_registry::Facts;

const CONTEXT: &str = "About";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMIT: Option<&str> = option_env!("KG_COMMIT");
const TAGLINE: &str = "An agentic IDE for coding agents.";
const FOOTER: &str = "© 2026 Altynbek Orumbayev (MakerX). Apache-2.0 License.";
// Broken where the 360-wide window cuts it, so no single word is left on a line of its own.
const FOOTER_LINES: [&str; 2] = ["© 2026 Altynbek Orumbayev (MakerX).", "Apache-2.0 License."];
pub(crate) const REPO: &str = "https://github.com/kagan-sh/kagan";
pub(crate) const DOCS: &str = "https://docs.kagan.sh/";
pub(crate) const LICENSE: &str = "https://github.com/kagan-sh/kagan/blob/main/LICENSE";
pub(crate) const NOTICES_ONLINE: &str =
    "https://github.com/kagan-sh/kagan/blob/main/assets/THIRD-PARTY-NOTICES.txt";
const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";
const COPIED_FOR: Duration = Duration::from_millis(1500);

actions!(about, [Dismiss]);

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new("escape", Dismiss, Some(CONTEXT))]
}

enum Shown {
    Opening {
        waiters: Vec<async_channel::Sender<gpui::Result<()>>>,
    },
    Open(AnyWindowHandle),
}
impl Global for Shown {}

pub(crate) fn show(cx: &mut App) -> Task<gpui::Result<()>> {
    match cx.try_global::<Shown>() {
        Some(Shown::Open(handle)) => {
            let handle = *handle;
            if cx
                .update_window(handle, |_, window, cx| {
                    crate::presentation::activate_window(window, cx);
                })
                .is_ok()
            {
                return Task::ready(Ok(()));
            }
            cx.remove_global::<Shown>();
        }
        Some(Shown::Opening { .. }) => {
            let (sender, receiver) = async_channel::bounded(1);
            let Shown::Opening { waiters } = cx.global_mut::<Shown>() else {
                unreachable!("checked Opening above");
            };
            waiters.push(sender);
            return cx.spawn(async move |_| receiver.recv().await.unwrap_or(Ok(())));
        }
        None => {}
    }
    cx.set_global(Shown::Opening {
        waiters: Vec::new(),
    });
    let (starter, receiver) = async_channel::bounded(1);
    {
        let Shown::Opening { waiters } = cx.global_mut::<Shown>() else {
            unreachable!("set Opening above");
        };
        waiters.push(starter);
    }
    let opening = crate::presentation::open_root_window(options(cx), cx, |window, cx| {
        cx.new(|cx| AboutWindow::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let settled: gpui::Result<()> = match opening.await {
            Ok((handle, _)) => {
                let waiters = cx.update(|cx| {
                    let waiters = if cx.has_global::<Shown>() {
                        match cx.remove_global::<Shown>() {
                            Shown::Opening { waiters } => waiters,
                            Shown::Open(_) => Vec::new(),
                        }
                    } else {
                        Vec::new()
                    };
                    cx.set_global(Shown::Open(handle));
                    waiters
                });
                for sender in waiters {
                    let _ = sender.try_send(Ok(()));
                }
                Ok(())
            }
            Err(error) => {
                let message = format!("{error:#}");
                let waiters = cx.update(|cx| {
                    if cx.has_global::<Shown>() {
                        match cx.remove_global::<Shown>() {
                            Shown::Opening { waiters } => waiters,
                            Shown::Open(_) => Vec::new(),
                        }
                    } else {
                        Vec::new()
                    }
                });
                for sender in waiters {
                    let _ = sender.try_send(Err(std::io::Error::other(message.clone()).into()));
                }
                kg_core::log::error(format_args!("the About window could not open: {message}"));
                Err(std::io::Error::other(message).into())
            }
        };
        let _ = settled;
    })
    .detach();
    cx.spawn(async move |_| receiver.recv().await.unwrap_or(Ok(())))
}

pub(crate) fn shown(cx: &App) -> Option<AnyWindowHandle> {
    match cx.try_global::<Shown>() {
        Some(Shown::Open(handle)) => Some(*handle),
        Some(Shown::Opening { .. }) | None => None,
    }
}

pub(crate) fn options(cx: &mut App) -> WindowOptions {
    crate::prepare_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(fixed::ABOUT_WIDTH), px(fixed::ABOUT_HEIGHT)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("About kagan".into()),
                appears_transparent: cfg!(target_os = "macos"),
                traffic_light_position: Some(point(
                    px(crate::design::geometry::shell::ABOUT_TRAFFIC_LIGHT_INSET),
                    px(crate::design::geometry::shell::ABOUT_TRAFFIC_LIGHT_INSET),
                )),
            }),
            is_resizable: false,
            is_minimizable: false,
            ..WindowOptions::default()
        },
        cx,
    )
}

pub(crate) fn version(commit: Option<&str>) -> String {
    match commit {
        Some(commit) => format!("{VERSION} ({commit})"),
        None => VERSION.to_owned(),
    }
}

// A macOS bundle keeps the notices in Contents/Resources; other builds keep them beside `exe`.
pub(crate) fn notices(exe: &Path) -> SharedString {
    let folder = exe.parent();
    folder
        .and_then(Path::parent)
        .map(|contents| contents.join("Resources").join(NOTICES))
        .into_iter()
        .chain(folder.map(|folder| folder.join(NOTICES)))
        .find(|path| path.is_file())
        .and_then(|path| url::Url::from_file_path(path).ok())
        .map_or(NOTICES_ONLINE.into(), |url| String::from(url).into())
}

struct AboutWindow {
    frame: FrameBounds,
    focus: FocusHandle,
    notices: SharedString,
    copied: Option<Task<()>>,
    // The widths and heights the card has been sized to, so each frame measures what it asked for.
    width: Option<f32>,
    fitted: Option<gpui::Pixels>,
    was_active: bool,
    _activation: Subscription,
    _appearance: Subscription,
    _theme_paint: Subscription,
}

impl AboutWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let notices =
            std::env::current_exe().map_or_else(|_| NOTICES_ONLINE.into(), |exe| notices(&exe));
        Self {
            frame: FrameBounds::default(),
            focus,
            notices,
            copied: None,
            width: None,
            fitted: None,
            was_active: window.is_window_active(),
            _activation: cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active() {
                    this.was_active = true;
                } else if this.was_active {
                    window.remove_window();
                }
            }),
            _appearance: crate::theme::watch_system(window, cx),
            _theme_paint: cx.observe(&crate::theme::ThemeState::global(cx), |_, _, cx| {
                cx.notify();
            }),
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(format!(
            "kagan {}",
            version(COMMIT)
        )));
        self.copied = Some(cx.spawn(async |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            _ = this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    // The card is one column of rows, so the footer's bottom is everything it draws and the
    // widest row is how wide it wants to be. A fixed 360 by 368 cut the last line and the links
    // once a theme's type scale grew; the painted rows now set both sides.
    fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(width) = self.row_width() else {
            // The frame that paints the rows is the one that measures them.
            cx.notify();
            return;
        };
        let current = window.viewport_size();
        if (width - f32::from(current.width)).abs() >= 0.5 {
            window.resize(size(px(width), current.height));
            window.bounds_changed(cx);
            cx.notify();
            return;
        }
        // The bounds above were painted at the old width, so the height must wait for the frame
        // that lays the card out at this one.
        if self.width != Some(width) {
            self.width = Some(width);
            cx.notify();
            return;
        }
        let Some(footer) = self.frame.bounds("about-footer") else {
            cx.notify();
            return;
        };
        let wanted = footer.bottom() + px(fixed::ABOUT_PAD);
        if self.fitted == Some(wanted) {
            return;
        }
        self.fitted = Some(wanted);
        window.resize(size(current.width, wanted));
        // The platform reads the new size through this on macOS; the test window has no callback.
        window.bounds_changed(cx);
        cx.notify();
    }

    fn link(
        id: &'static str,
        name: &'static str,
        target: SharedString,
        cx: &App,
    ) -> impl IntoElement {
        crate::design::Button::link(id, name)
            .role(Role::Link)
            .value(target.clone())
            .content(div().type_caption(cx).child(name))
            .on_click(move |_, _, cx| cx.open_url(&target))
    }
}

fn label(text: impl Into<SharedString>) -> Facts {
    Facts {
        role: Role::Label,
        ..Facts::button(text)
    }
}

impl AboutWindow {
    fn row_width(&self) -> Option<f32> {
        ["about-name", "about-version", "about-copy", "about-links"]
            .into_iter()
            .filter_map(|name| self.frame.bounds(name))
            .map(|row| f32::from(row.size.width))
            .reduce(f32::max)
            .map(|widest| (widest + 2. * fixed::ABOUT_PAD).max(fixed::ABOUT_WIDTH))
    }

    fn build(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let version = format!("Version {VERSION}");
        let copy_label = if self.copied.is_some() {
            "Copied"
        } else {
            "Copy diagnostics"
        };
        v_flex()
            .items_center()
            .child({
                let line = div()
                    .id("about-version")
                    .mt(px(space(SpaceStep::Xs, cx)))
                    .type_caption(cx)
                    .text_color(theme.muted_foreground)
                    .child(version.clone());
                let line = match COMMIT {
                    Some(commit) => line.tooltip(move |window, cx| {
                        Tooltip::new(format!("Commit {commit}")).build(window, cx)
                    }),
                    None => line,
                };
                line.ui_observe_as(label(version))
            })
            .child(div().mt(px(space(SpaceStep::Xs, cx))).child({
                let button = crate::design::Button::link("about-copy", copy_label)
                    .accessible_name("Copy diagnostics")
                    .content(div().type_caption(cx).child(copy_label))
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
                if self.copied.is_some() {
                    button.value("Copied")
                } else {
                    button
                }
            }))
            .into_any_element()
    }
}

impl Render for AboutWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit(window, cx);
        let build = self.build(cx);
        let theme = cx.theme();
        let separator = || div().text_color(theme.muted_foreground).child("·");
        let root = v_flex()
            .id("about")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(|_: &Dismiss, window, _| window.remove_window())
            .on_action(|_: &Close, window, _| window.remove_window())
            .size_full()
            .items_center()
            .pt(px(space(SpaceStep::Xxl, cx)))
            .pb(px(fixed::ABOUT_PAD))
            .px(px(fixed::ABOUT_PAD))
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .id("about-icon")
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(
                        fixed::ABOUT_ICON * crate::design::geometry::shell::ABOUT_ICON_RADIUS
                    ))
                    .child(crate::brand::app_icon(fixed::ABOUT_ICON))
                    .ui_observe_as(Facts {
                        role: Role::Image,
                        ..Facts::button("kagan")
                    }),
            )
            .child(
                crate::design::display_serif(cx)
                    .id("about-name")
                    .mt(px(space(SpaceStep::Lg, cx)))
                    .child("kagan")
                    .ui_observe_as(label("kagan")),
            )
            .child(build)
            .child(
                div()
                    .id("about-tagline")
                    .mt(px(space(SpaceStep::Md, cx)))
                    .type_caption(cx)
                    .text_color(theme.muted_foreground)
                    .child(TAGLINE)
                    .ui_observe_as(label(TAGLINE)),
            )
            .child(
                h_flex()
                    .id("about-links")
                    .mt(px(crate::design::geometry::shell::ABOUT_LINKS_MT))
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .type_caption(cx)
                    .child(Self::link("about-github", "GitHub", REPO.into(), cx))
                    .child(separator())
                    .child(Self::link("about-docs", "Docs", DOCS.into(), cx))
                    .child(separator())
                    .child(Self::link("about-license", "License", LICENSE.into(), cx))
                    .child(separator())
                    .child(Self::link(
                        "about-acknowledgements",
                        "Acknowledgements",
                        self.notices.clone(),
                        cx,
                    ))
                    .ui_container(),
            )
            .child(
                v_flex()
                    .id("about-footer")
                    .mt(px(space(SpaceStep::Sm, cx)))
                    .w_full()
                    .items_center()
                    .type_caption(cx)
                    .text_color(theme.muted_foreground)
                    .children(FOOTER_LINES.map(|line| div().text_center().child(line)))
                    .ui_observe_as(label(FOOTER)),
            )
            .ui_container();
        frame_scope(root, &self.frame)
    }
}
