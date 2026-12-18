use std::{rc::Rc, sync::Arc};

use crate::component::{ActiveTheme, Sizable, Size};
pub use crate::icons::{IconName, IconNamed};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, Hsla, IntoElement, Pixels, Radians,
    Render, RenderOnce, SharedString, StyleRefinement, Styled, Svg, Transformation, Window,
    prelude::FluentBuilder as _, svg,
};

impl IconName {
    /// Return the icon as an Entity<Icon>.
    pub fn view(self, cx: &mut App) -> Entity<Icon> {
        Icon::build(self).view(cx)
    }
}

impl<T: IconNamed> From<T> for Icon {
    fn from(value: T) -> Self {
        Icon::build(value)
    }
}

/// Component view construction for the shared `crate::icons::IconName`.
pub trait IconNameExt {
    fn view(self, cx: &mut App) -> Entity<Icon>;
}

impl IconNameExt for crate::icons::IconName {
    fn view(self, cx: &mut App) -> Entity<Icon> {
        Icon::build(self).view(cx)
    }
}

struct IconResolver(Rc<dyn Fn(&str, &App) -> Option<SharedString>>);

impl Global for IconResolver {}

/// Set the hook every [`Icon`] drawn from an asset path asks for the path to draw,
/// including the icons components draw inside their own controls.
///
/// The resolver receives the icon's path (for example `icons/check.svg`) and returns
/// the path to draw in its place, or `None` to keep it. GPUI caches a rendered SVG by
/// its path, so returning a new path is how an application switches icon styles at
/// runtime; the application's [`gpui::AssetSource`] must load the returned path.
/// Icons created with [`Icon::data`] are not resolved.
///
/// The resolver runs every time an icon is drawn and should be cheap. Call
/// [`App::refresh_windows`] after changing what it returns.
pub fn set_icon_resolver(
    cx: &mut App,
    resolver: impl Fn(&str, &App) -> Option<SharedString> + 'static,
) {
    cx.set_global(IconResolver(Rc::new(resolver)));
}

/// Return the path to draw for the icon at `path`: the answer of the resolver set with
/// [`set_icon_resolver`], or `path` itself.
pub fn resolve_icon_path(path: SharedString, cx: &App) -> SharedString {
    match cx.try_global::<IconResolver>() {
        Some(resolver) if !path.is_empty() => (resolver.0)(&path, cx).unwrap_or(path),
        _ => path,
    }
}

/// Warn once per path when the application's asset source cannot load an icon.
///
/// GPUI draws nothing for an SVG path its asset source does not resolve, and does
/// not log it, so a missing `.with_assets(gpui_kit::assets::Assets)` or an
/// incomplete custom source otherwise shows up as blank space. The check runs only
/// for icons that are actually drawn, so applications that draw no icons never pay
/// for it or see it, and only in debug builds, so release rendering is unchanged.
#[cfg(debug_assertions)]
fn warn_missing_icon(path: &SharedString, cx: &App) {
    use std::{cell::RefCell, collections::HashSet};

    thread_local! {
        static CHECKED: RefCell<HashSet<SharedString>> = RefCell::default();
    }

    if path.is_empty() || !CHECKED.with(|checked| checked.borrow_mut().insert(path.clone())) {
        return;
    }
    if let Ok(None) = cx.asset_source().load(path) {
        tracing::warn!(
            "icon `{path}` renders blank: the asset source does not load it. \
             Add `.with_assets(gpui_kit::assets::Assets)` to `gpui_kit::application()`, \
             or make your own `AssetSource` serve this path."
        );
    }
}

#[derive(Clone)]
pub(crate) enum IconSource {
    Path(SharedString),
    Data(Arc<[u8]>),
}

#[derive(Clone, IntoElement)]
pub struct Icon {
    style: StyleRefinement,
    source: IconSource,
    text_color: Option<Hsla>,
    size: Option<Size>,
    transformation: Option<Transformation>,
}

impl Default for Icon {
    fn default() -> Self {
        Self {
            style: StyleRefinement::default(),
            source: IconSource::Path("".into()),
            text_color: None,
            size: None,
            transformation: None,
        }
    }
}

impl Icon {
    pub fn new(icon: impl Into<Icon>) -> Self {
        icon.into()
    }

    fn build(name: impl IconNamed) -> Self {
        Self::default().path(name.path())
    }

    /// Set the icon path of the Assets bundle
    ///
    /// For example: `icons/foo.svg`
    /// Replaces any previously set path or SVG data.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.source = IconSource::Path(path.into());
        self
    }

    /// Set raw SVG bytes without registering an asset path.
    ///
    /// Copies the bytes into shared storage; the input need not be static.
    /// Cloning the icon shares those bytes. Replaces any previously set path or data.
    /// Parsing and rendering follow GPUI's SVG behavior.
    ///
    /// ```
    /// use gpui_component::Icon;
    ///
    /// let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
    ///     <path d="M4 12h16" stroke="currentColor"/>
    /// </svg>"#;
    /// let icon = Icon::default().data(bytes);
    /// ```
    pub fn data(mut self, data: &[u8]) -> Self {
        self.source = IconSource::Data(Arc::from(data));
        self
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn source_ref(&self) -> &IconSource {
        &self.source
    }

    /// Whether `other` takes up exactly the same space as this icon. The
    /// source, color and transformation change only what it paints.
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.style == other.style && self.size == other.size
    }

    /// Whether the icon was given a size, through [`Sizable`] or [`Styled`].
    pub(crate) fn has_size(&self) -> bool {
        self.size.is_some() || self.style.size.width.is_some() || self.style.size.height.is_some()
    }

    /// Create a new view for the icon
    pub fn view(self, cx: &mut App) -> Entity<Icon> {
        cx.new(|_| self)
    }

    /// Set the SVG transformation, replacing any previous transformation or rotation.
    pub fn transform(mut self, transformation: gpui::Transformation) -> Self {
        self.transformation = Some(transformation);
        self
    }

    pub fn empty() -> Self {
        Self::default()
    }

    /// Rotate the icon by the given angle
    ///
    /// Replaces any previous transformation or rotation.
    pub fn rotate(mut self, radians: impl Into<Radians>) -> Self {
        self.transformation = Some(Transformation::rotate(radians));
        self
    }

    fn resolved(mut self, cx: &App) -> Self {
        if let IconSource::Path(path) = self.source {
            let path = resolve_icon_path(path, cx);
            #[cfg(debug_assertions)]
            warn_missing_icon(&path, cx);
            self.source = IconSource::Path(path);
        }
        self
    }

    fn into_svg(self, text_size: Pixels, fallback_color: Hsla) -> Svg {
        let text_color = self.text_color.unwrap_or(fallback_color);
        let has_base_size = self.style.size.width.is_some() || self.style.size.height.is_some();

        svg()
            .map(|mut this| {
                *this.style() = self.style;
                this
            })
            .flex_shrink_0()
            .text_color(text_color)
            .when(!has_base_size, |this| this.size(text_size))
            .when_some(self.size, |this, size| match size {
                Size::Size(px) => this.size(px),
                Size::XSmall => this.size_3(),
                Size::Small => this.size_3p5(),
                Size::Medium => this.size_4(),
                Size::Large => this.size_6(),
            })
            .map(|this| match self.source {
                IconSource::Path(path) => this.path(path),
                IconSource::Data(data) => this.data(&data),
            })
            .when_some(self.transformation, |this, transformation| {
                this.with_transformation(transformation)
            })
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }

    fn text_color(mut self, color: impl Into<Hsla>) -> Self {
        self.text_color = Some(color.into());
        self
    }
}

impl Sizable for Icon {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text_size = window.text_style().font_size.to_pixels(window.rem_size());
        self.resolved(cx)
            .into_svg(text_size, window.text_style().color)
    }
}

impl From<Icon> for AnyElement {
    fn from(val: Icon) -> Self {
        val.into_any_element()
    }
}

impl Render for Icon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text_size = window.text_style().font_size.to_pixels(window.rem_size());
        self.clone()
            .resolved(cx)
            .into_svg(text_size, cx.theme().foreground)
    }
}
