use std::cell::Cell;

use gpui::{
    AnyWindowHandle, App, Bounds, ContentMask, DismissEvent, Element, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior,
    InteractiveElement, IntoElement, LayoutId, ParentElement as _, Pixels, Render, Size, Style,
    Styled as _, Window, canvas, div,
};

use crate::{CaptureError, Error, Image, Platform, Theme, WebViewBuilder};

pub(crate) fn apply_zoom(
    current: &Cell<f64>,
    zoom: f64,
    apply: impl FnOnce(f64) -> Result<(), Error>,
) -> Result<(), Error> {
    if !zoom.is_finite() || zoom <= 0.0 {
        return Err(Error::io("the page zoom must be positive"));
    }
    apply(zoom)?;
    current.set(zoom);
    Ok(())
}

impl std::fmt::Debug for WebView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebView")
            .field("visible", &self.visible.get())
            .field("zoom", &self.zoom.get())
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    document: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    scale: f32,
}

pub struct WebView {
    focus_handle: FocusHandle,
    platform: Platform,
    visible: Cell<bool>,
    bounds: Bounds<Pixels>,
    clip: Cell<Bounds<Pixels>>,
    window: AnyWindowHandle,
    zoom: Cell<f64>,
    geometry_failed: Cell<bool>,
    applied: Cell<Option<Geometry>>,
}

impl WebView {
    /// Builds a page in the window.
    ///
    /// # Errors
    /// The platform web engine rejected the page.
    pub fn build(
        builder: WebViewBuilder,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self, Error> {
        let focus_handle = cx.focus_handle();
        let handle = window.window_handle();
        crate::request::set_dispatcher(cx.to_async());
        let platform = Platform::build(builder, focus_handle.clone(), window, cx)?;
        Ok(Self {
            focus_handle,
            platform,
            visible: Cell::new(true),
            bounds: Bounds::default(),
            clip: Cell::new(Bounds::default()),
            window: handle,
            zoom: Cell::new(1.0),
            geometry_failed: Cell::new(false),
            applied: Cell::new(None),
        })
    }

    pub fn load_url(&mut self, url: &str) {
        self.platform.load_url(url);
    }

    pub fn load_html(&mut self, html: &str) {
        self.platform.load_html(html);
    }

    /// Runs a script in the page.
    ///
    /// # Errors
    /// The platform web engine could not run the script.
    pub fn evaluate_script(&mut self, script: &str) -> Result<(), Error> {
        self.platform.eval(script, None)
    }

    /// Runs a script and sends its JSON result to the callback.
    ///
    /// # Errors
    /// The platform web engine could not run the script.
    pub fn evaluate_script_with_callback(
        &self,
        script: &str,
        callback: impl FnOnce(String) + Send + 'static,
    ) -> Result<(), Error> {
        self.platform.eval(script, Some(Box::new(callback)))
    }

    #[must_use]
    pub fn url(&self) -> String {
        self.platform.url()
    }

    /** Sets the page colour scheme.

    # Errors
    The platform web engine could not change the theme. */
    pub fn set_theme(&self, theme: Theme) -> Result<(), Error> {
        #[cfg(target_os = "linux")]
        return crate::linux::set_theme(theme);
        #[cfg(not(target_os = "linux"))]
        self.platform.set_theme(theme)
    }

    /** Sets the background color painted before the page renders.

    # Errors
    The platform web engine could not change the background color. */
    pub fn set_background_color(&self, color: [u8; 4]) -> Result<(), Error> {
        self.platform.set_background_color(color)
    }

    /// Sets the page zoom factor.
    ///
    /// # Errors
    /// The platform web engine could not change the zoom.
    pub fn set_zoom(&self, zoom: f64) -> Result<(), Error> {
        #[cfg(target_os = "windows")]
        return apply_zoom(&self.zoom, zoom, |zoom| self.platform.set_zoom(zoom));
        #[cfg(not(target_os = "windows"))]
        apply_zoom(&self.zoom, zoom, |zoom| {
            self.platform.set_zoom(zoom);
            Ok(())
        })
    }

    #[must_use]
    pub fn zoom(&self) -> f64 {
        self.zoom.get()
    }

    pub fn capture(&self) -> gpui::Task<Result<Image, CaptureError>> {
        self.platform.capture()
    }

    #[must_use]
    pub fn clip(&self) -> Bounds<Pixels> {
        self.clip.get()
    }

    #[must_use]
    pub fn window_handle(&self) -> AnyWindowHandle {
        self.window
    }

    /// Gives the page keyboard focus.
    ///
    /// # Errors
    /// The platform web engine could not focus the page.
    pub fn focus(&self) -> Result<(), Error> {
        self.platform.focus()
    }

    pub fn release_keyboard(&self) {
        if let Err(error) = self.platform.release_keyboard() {
            crate::log::error(format_args!(
                "a web panel could not give keyboard focus back: {error}"
            ));
        }
    }

    /// Moves back in the page history.
    ///
    /// # Errors
    /// The platform web engine could not move.
    pub fn back(&mut self) -> Result<(), Error> {
        self.platform.go_back()
    }

    /// Moves forward in the page history.
    ///
    /// # Errors
    /// The platform web engine could not move.
    pub fn forward(&mut self) -> Result<(), Error> {
        self.platform.go_forward()
    }

    /// Reloads the page.
    ///
    /// # Errors
    /// The platform web engine could not reload the page.
    pub fn reload(&self) -> Result<(), Error> {
        self.platform.reload()
    }

    /** Clears the page's browsing data.

    # Errors
    The platform web engine could not clear the data. */
    pub fn clear_all_browsing_data(&self) -> Result<(), Error> {
        self.platform.clear_all_browsing_data()
    }

    /** Clears browsing data and stops the page with a blank session state.

    # Errors
    The platform web engine could not clear the data. */
    #[cfg(target_os = "linux")]
    pub fn reset_session(&self) -> Result<(), Error> {
        self.platform.reset_session()
    }

    pub fn show(&mut self) {
        let _ = self.set_visible(true);
    }

    pub fn hide(&mut self) {
        let _ = self.set_visible(false);
    }

    #[must_use]
    pub fn visible(&self) -> bool {
        self.visible.get()
    }

    #[must_use]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    #[must_use]
    pub fn is_loading(&self) -> bool {
        self.platform.is_loading()
    }

    /// Turns off script dialogs.
    ///
    /// # Errors
    /// The platform web engine could not change the dialog setting.
    #[cfg(target_os = "windows")]
    pub fn quiet_dialogs(&self) -> Result<(), Error> {
        self.platform.quiet_dialogs()
    }

    #[cfg(target_os = "windows")]
    pub fn remove_user_data_when_closed(&mut self, path: std::path::PathBuf) {
        self.platform.remove_user_data_when_closed(path);
    }

    fn set_visible(&self, visible: bool) -> Result<(), Error> {
        self.applied.set(None);
        let focus_result = if !visible && self.visible.get() {
            self.platform.release_keyboard()
        } else {
            Ok(())
        };
        self.platform.set_visible(visible)?;
        self.visible.set(visible);
        focus_result
    }

    fn apply_geometry(
        &self,
        document: Bounds<Pixels>,
        visible: Bounds<Pixels>,
        scale: f32,
    ) -> Result<(), Error> {
        let next = Geometry {
            document,
            visible,
            scale,
        };
        if self.applied.get() == Some(next) {
            return Ok(());
        }
        match self.platform.set_geometry(document, visible, scale) {
            Ok(()) => {
                self.applied.set(Some(next));
                Ok(())
            }
            Err(error) => {
                self.applied.set(None);
                Err(error)
            }
        }
    }

    fn render_element(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();

        let root = div().track_focus(&self.focus_handle);
        #[cfg(target_os = "macos")]
        let root = root
            .on_action(cx.listener(|this, _: &kg_kit::base::input::Cut, _, _| {
                this.platform.perform_edit_command(objc2::sel!(cut:));
            }))
            .on_action(cx.listener(|this, _: &kg_kit::base::input::Copy, _, _| {
                this.platform.perform_edit_command(objc2::sel!(copy:));
            }))
            .on_action(cx.listener(|this, _: &kg_kit::base::input::Paste, _, _| {
                this.platform.perform_edit_command(objc2::sel!(paste:));
            }))
            .on_action(
                cx.listener(|this, _: &kg_kit::base::input::SelectAll, _, _| {
                    this.platform.perform_edit_command(objc2::sel!(selectAll:));
                }),
            );

        root.size_full()
            .child({
                let view = cx.entity();
                canvas(
                    move |bounds, _, cx| view.update(cx, |this, _| this.bounds = bounds),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full()
            })
            .child(WebViewElement::new(view, window, cx))
    }
}

impl Focusable for WebView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<DismissEvent> for WebView {}

impl Render for WebView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        self.render_element(window, cx)
    }
}

pub struct WebViewElement {
    parent: Entity<WebView>,
}

impl std::fmt::Debug for WebViewElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebViewElement").finish_non_exhaustive()
    }
}

impl WebViewElement {
    pub fn new(parent: Entity<WebView>, _window: &mut Window, _cx: &mut App) -> Self {
        Self { parent }
    }
}

pub(crate) fn visible_bounds(bounds: Bounds<Pixels>, clip: Bounds<Pixels>) -> Bounds<Pixels> {
    bounds.intersect(&clip)
}

impl Element for WebViewElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            size: Size::full(),
            flex_shrink: 1.,
            ..Default::default()
        };
        let id = window.request_layout(style, [], cx);
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if !self.parent.read(cx).visible() {
            self.parent.read(cx).clip.set(Bounds::default());
            return None;
        }

        let parent = self.parent.read(cx);
        let scale = window.scale_factor();
        parent.platform.prepare(bounds, scale, window);
        let clip = window.surface_clip();
        let visible = visible_bounds(bounds, clip);
        if visible.is_empty() {
            parent.clip.set(Bounds::default());
            if !bounds.is_empty() {
                let _ = parent.apply_geometry(bounds, bounds, scale);
            }
            let _ = parent.platform.release_keyboard();
            let _ = parent.platform.set_visible(false);
            parent.applied.set(None);
            return None;
        }
        if let Err(error) = parent.apply_geometry(bounds, visible, scale) {
            parent.clip.set(Bounds::default());
            if !parent.geometry_failed.replace(true) {
                crate::log::error(format_args!("WebView geometry update failed: {error}"));
            }
            let _ = parent.platform.release_keyboard();
            let _ = parent.platform.set_visible(false);
            parent.applied.set(None);
            return None;
        }
        parent.geometry_failed.set(false);
        parent.clip.set(visible);

        let hitbox = window.insert_hitbox(visible, HitboxBehavior::BlockMouse);
        parent.platform.after_geometry(visible, window);
        Some(hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let parent = self.parent.read(cx);
        if hitbox.is_some() {
            parent.platform.paint(
                hitbox.as_ref().map_or(bounds, |hitbox| hitbox.bounds),
                window,
            );
        }
        let bounds = hitbox.clone().map_or(bounds, |hitbox| hitbox.bounds);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            parent.platform.on_mouse_down_outside(bounds, window);
        });
    }
}
