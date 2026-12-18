use std::{collections::BTreeMap, ops::Range, rc::Rc};

use gpui::{App, Context, Hsla, SharedString, WeakEntity};

use super::{EditorMode, InputBaseState};

/// A decoration of one whole buffer row: a background band, a gutter icon, or both.
#[derive(Clone, Debug, PartialEq)]
pub struct LineDecoration {
    row: usize,
    background: Option<Hsla>,
    gutter_icon: Option<(SharedString, Hsla)>,
}

impl LineDecoration {
    /// Create an empty decoration for a zero-based buffer row.
    pub fn new(row: usize) -> Self {
        Self {
            row,
            background: None,
            gutter_icon: None,
        }
    }

    /// The zero-based buffer row this decoration covers.
    pub fn row(&self) -> usize {
        self.row
    }

    /// The color of the background band, if any.
    pub fn background(&self) -> Option<Hsla> {
        self.background
    }

    /// The SVG asset path and color of the gutter icon, if any.
    pub fn gutter_icon(&self) -> Option<(&SharedString, Hsla)> {
        self.gutter_icon
            .as_ref()
            .map(|(icon, color)| (icon, *color))
    }

    /// Paint a band of `color` across the whole row.
    pub fn with_background(mut self, color: Hsla) -> Self {
        self.background = Some(color);
        self
    }

    /// Paint the SVG asset at `icon`, for example `icons/plus.svg`, in `color`
    /// in the row's gutter.
    ///
    /// The icon is painted only if the provider returns `true` from
    /// [`LineDecorationProvider::has_gutter_icons`].
    pub fn with_gutter_icon(mut self, icon: impl Into<SharedString>, color: Hsla) -> Self {
        self.gutter_icon = Some((icon.into(), color));
        self
    }
}

/// Supplies the line decorations of the rows an editor paints.
///
/// The editor asks on every frame with the visible buffer rows and ignores
/// decorations outside them, so an implementation must be cheap. Colors may be
/// read from `cx`, so they follow theme changes.
pub trait LineDecorationProvider {
    /// Return the decorations for rows within `rows`.
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration>;

    /// Whether this provider's decorations have gutter icons. Default is false.
    ///
    /// While a provider says it has them and the line numbers are shown, the
    /// gutter reserves the column of the gutter icons for every row, so the
    /// gutter keeps its width as rows with an icon scroll in and out of view.
    /// The gutter icons of other providers are not painted.
    fn has_gutter_icons(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct LineDecorationCollectionId(usize);

/// An independently managed collection of line decorations, supplied by a
/// [`LineDecorationProvider`].
///
/// Clones address the same collection. Dropping a handle does not clear it; use
/// [`Self::clear`] to stop painting it or [`Self::dispose`] to release it permanently.
/// Operations on a disposed collection or a dropped editor are harmless no-ops.
#[derive(Clone, Debug)]
pub struct LineDecorationCollection {
    state: WeakEntity<InputBaseState<EditorMode>>,
    id: LineDecorationCollectionId,
}

impl LineDecorationCollection {
    /// Replace this collection's provider. The next frame asks the new one.
    pub fn set_provider(&self, provider: Rc<dyn LineDecorationProvider>, cx: &mut App) {
        self.update(Some(provider), cx);
    }

    /// Stop painting this collection without invalidating its handles.
    pub fn clear(&self, cx: &mut App) {
        self.update(None, cx);
    }

    /// Release this collection, invalidating all of its cloned handles.
    pub fn dispose(&self, cx: &mut App) {
        let _ = self.state.update(cx, |state, cx| {
            if state.extras.line_decorations.remove(self.id) {
                cx.notify();
            }
        });
    }

    /// Whether this collection has a provider; `false` once cleared, disposed or dropped.
    pub fn has_provider(&self, cx: &App) -> bool {
        self.state
            .read_with(cx, |state, _| {
                state.extras.line_decorations.has_provider(self.id)
            })
            .unwrap_or(false)
    }

    fn update(&self, provider: Option<Rc<dyn LineDecorationProvider>>, cx: &mut App) {
        let _ = self.state.update(cx, |state, cx| {
            if state.extras.line_decorations.set(self.id, provider) {
                cx.notify();
            }
        });
    }
}

/// The line decoration providers of one editor, in creation order.
#[derive(Default)]
pub(crate) struct LineDecorationProviders {
    entries: BTreeMap<LineDecorationCollectionId, Option<Rc<dyn LineDecorationProvider>>>,
    next_id: usize,
}

impl LineDecorationProviders {
    fn create(&mut self, provider: Rc<dyn LineDecorationProvider>) -> LineDecorationCollectionId {
        let id = LineDecorationCollectionId(self.next_id);
        self.next_id += 1;
        self.entries.insert(id, Some(provider));
        id
    }

    fn set(
        &mut self,
        id: LineDecorationCollectionId,
        provider: Option<Rc<dyn LineDecorationProvider>>,
    ) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        *entry = provider;
        true
    }

    fn remove(&mut self, id: LineDecorationCollectionId) -> bool {
        self.entries.remove(&id).is_some()
    }

    fn has_provider(&self, id: LineDecorationCollectionId) -> bool {
        self.entries.get(&id).is_some_and(Option::is_some)
    }

    pub(crate) fn has_any_provider(&self) -> bool {
        self.entries.values().any(Option::is_some)
    }

    pub(crate) fn has_gutter_icons(&self) -> bool {
        self.entries
            .values()
            .flatten()
            .any(|provider| provider.has_gutter_icons())
    }

    /// Ask every provider about `rows`, in creation order, keeping only the
    /// decorations that fall within `rows`, and their gutter icons only from a
    /// provider that has gutter icons.
    pub(crate) fn query(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        if rows.is_empty() {
            return Vec::new();
        }
        let mut decorations = Vec::new();
        for provider in self.entries.values().flatten() {
            let gutter_icons = provider.has_gutter_icons();
            decorations.extend(
                provider
                    .line_decorations(rows.clone(), cx)
                    .into_iter()
                    .filter(|decoration| rows.contains(&decoration.row))
                    .map(|mut decoration| {
                        if !gutter_icons {
                            decoration.gutter_icon = None;
                        }
                        decoration
                    }),
            );
        }
        decorations
    }
}

impl InputBaseState<EditorMode> {
    /// Create an independently owned collection of line decorations, supplied by
    /// `provider`.
    ///
    /// The provider is asked for the visible rows on every frame. Unlike text and
    /// range decorations, rows are not tracked across edits: the provider answers
    /// for the text as it is when asked.
    ///
    /// A background spans the whole row, gutter included, across its soft wraps,
    /// under the active line, indent guides, selections and text. A gutter icon
    /// is painted in a column of its own, [`GutterColumn::Icons`](crate::base::input::GutterColumn::Icons),
    /// only while the line numbers are shown and its provider says it has
    /// gutter icons: square, sized from the line height and centred on its row.
    /// In the default order the column sits between the line numbers and the
    /// outer edge of the gutter; [`InputBaseState::gutter_order`] can move it
    /// nearer the text. Later collections paint over earlier ones. Neither
    /// affects hit testing or focus. Collections live until explicitly disposed
    /// or the editor is dropped.
    pub fn create_line_decorations_collection(
        &mut self,
        provider: Rc<dyn LineDecorationProvider>,
        cx: &mut Context<Self>,
    ) -> LineDecorationCollection {
        let id = self.extras.line_decorations.create(provider);
        cx.notify();
        LineDecorationCollection {
            state: cx.entity().downgrade(),
            id,
        }
    }
}
