use std::collections::HashSet;

use gpui::{AnyWindowHandle, App, AppContext as _, Entity, WindowId};

#[derive(Default)]
struct Views(Vec<gpui::WeakEntity<kg_webview::WebView>>);

impl gpui::Global for Views {}

#[derive(Default)]
struct Covered(HashSet<WindowId>);

impl gpui::Global for Covered {}

pub(crate) fn set_covered(window: WindowId, covered: bool, cx: &mut App) {
    let current = cx
        .try_global::<Covered>()
        .is_some_and(|cover| cover.0.contains(&window));
    if current != covered {
        let windows = &mut cx.default_global::<Covered>().0;
        if covered {
            windows.insert(window);
        } else {
            windows.remove(&window);
        }
    }
}

pub(crate) fn window_covered(window: WindowId, cx: &App) -> bool {
    cx.try_global::<Covered>()
        .is_some_and(|cover| cover.0.contains(&window))
}

pub(crate) fn new_view(mut view: kg_webview::WebView, cx: &mut App) -> Entity<kg_webview::WebView> {
    if window_covered(view.window_handle().window_id(), cx) {
        view.hide();
    }
    let entity = cx.new(|_| view);
    let views = cx.default_global::<Views>();
    views.0.retain(|weak| weak.upgrade().is_some());
    views.0.push(entity.downgrade());
    entity
}

pub(crate) fn visible_views(cx: &App, window: AnyWindowHandle) -> Vec<Entity<kg_webview::WebView>> {
    let Some(views) = cx.try_global::<Views>() else {
        return Vec::new();
    };
    views
        .0
        .iter()
        .filter_map(gpui::WeakEntity::upgrade)
        .filter(|view| {
            let view = view.read(cx);
            view.visible() && view.window_handle() == window && !view.clip().is_empty()
        })
        .collect()
}

pub(crate) enum SyncAction {
    Keep { visible: bool },
    Evict,
}

pub(crate) enum WebSurfaceState {
    Live {
        view: Entity<kg_webview::WebView>,
        note: Option<String>,
        retried: bool,
    },
    Failed {
        note: String,
        retried: bool,
    },
    Stopped {
        note: String,
        retried: bool,
    },
    #[cfg(test)]
    Simulated {
        retried: bool,
    },
}

impl WebSurfaceState {
    pub(crate) fn live(view: Entity<kg_webview::WebView>, note: Option<String>) -> Self {
        Self::Live {
            view,
            note,
            retried: false,
        }
    }

    pub(crate) fn with_retried(self, retried: bool) -> Self {
        match self {
            Self::Live { view, note, .. } => Self::Live {
                view,
                note,
                retried,
            },
            Self::Failed { note, .. } => Self::Failed { note, retried },
            Self::Stopped { note, .. } => Self::Stopped { note, retried },
            #[cfg(test)]
            Self::Simulated { .. } => Self::Simulated { retried },
        }
    }

    pub(crate) fn failed(note: String, retried: bool) -> Self {
        Self::Failed { note, retried }
    }

    pub(crate) fn built(view: Option<Entity<kg_webview::WebView>>, note: Option<String>) -> Self {
        match (view, note) {
            (Some(view), note) => Self::live(view, note),
            (None, Some(note)) => Self::failed(note, false),
            (None, None) => {
                #[cfg(test)]
                {
                    Self::Simulated { retried: false }
                }
                #[cfg(not(test))]
                {
                    unreachable!("a surface build yields a view or a note")
                }
            }
        }
    }

    pub(crate) fn stop(&mut self, note: String) {
        let retried = self.retried();
        *self = Self::Stopped { note, retried };
    }

    #[cfg(test)]
    pub(crate) fn simulated(retried: bool) -> Self {
        Self::Simulated { retried }
    }

    pub(crate) fn view(&self) -> Option<&Entity<kg_webview::WebView>> {
        match self {
            Self::Live { view, .. } => Some(view),
            Self::Failed { .. } | Self::Stopped { .. } => None,
            #[cfg(test)]
            Self::Simulated { .. } => None,
        }
    }

    pub(crate) fn view_cloned(&self) -> Option<Entity<kg_webview::WebView>> {
        self.view().cloned()
    }

    pub(crate) fn note(&self) -> Option<&str> {
        match self {
            Self::Live { note, .. } => note.as_deref(),
            Self::Failed { note, .. } | Self::Stopped { note, .. } => Some(note),
            #[cfg(test)]
            Self::Simulated { .. } => None,
        }
    }

    pub(crate) fn is_live(&self) -> bool {
        match self {
            Self::Live { .. } => true,
            Self::Failed { .. } | Self::Stopped { .. } => false,
            #[cfg(test)]
            Self::Simulated { .. } => true,
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        matches!(self, Self::Stopped { .. })
    }

    pub(crate) fn retried(&self) -> bool {
        match self {
            Self::Live { retried, .. }
            | Self::Failed { retried, .. }
            | Self::Stopped { retried, .. } => *retried,
            #[cfg(test)]
            Self::Simulated { retried } => *retried,
        }
    }
}

pub(crate) struct Held<K, M> {
    pub(crate) key: K,
    pub(crate) state: WebSurfaceState,
    pub(crate) meta: M,
}

pub(crate) struct WebViewPool<K, M> {
    pub(crate) pages: Vec<Held<K, M>>,
}

impl<K, M> Default for WebViewPool<K, M> {
    fn default() -> Self {
        Self { pages: Vec::new() }
    }
}

impl<K: 'static, M: 'static> gpui::Global for WebViewPool<K, M> {}

impl<K: Eq, M> WebViewPool<K, M> {
    pub(crate) fn find(&self, key: &K) -> Option<usize> {
        self.pages.iter().position(|page| &page.key == key)
    }

    pub(crate) fn save(&mut self, index: Option<usize>, slot: Held<K, M>) {
        if let Some(index) = index {
            self.pages[index] = slot;
        } else {
            self.pages.push(slot);
        }
    }

    // Both pools drain through this one rule: while the counted pages exceed the limit, the
    // oldest evictable page goes.
    pub(crate) fn evict_oldest(
        &mut self,
        limit: usize,
        mut order: impl FnMut(&Held<K, M>) -> u64,
        mut counted: impl FnMut(&Held<K, M>) -> bool,
        mut evictable: impl FnMut(&Held<K, M>) -> bool,
        cx: &mut App,
    ) -> Vec<Held<K, M>> {
        let mut removed = Vec::new();
        while self.pages.iter().filter(|page| counted(page)).count() > limit {
            let Some(index) = self
                .pages
                .iter()
                .enumerate()
                .filter(|(_, page)| evictable(page))
                .min_by_key(|(_, page)| order(page))
                .map(|(index, _)| index)
            else {
                break;
            };
            let page = self.pages.remove(index);
            if let Some(view) = page.state.view_cloned() {
                conceal_view(&view, cx);
            }
            removed.push(page);
        }
        removed
    }

    pub(crate) fn sync_visibility(
        &mut self,
        mut classify: impl FnMut(&mut Held<K, M>) -> SyncAction,
        cx: &mut App,
    ) {
        let mut evict = Vec::new();
        let mut updates = Vec::with_capacity(self.pages.len());
        for (index, page) in self.pages.iter_mut().enumerate() {
            let action = classify(page);
            let want = matches!(action, SyncAction::Keep { visible: true });
            if let Some(view) = page.state.view_cloned() {
                updates.push((view, want));
            }
            if matches!(action, SyncAction::Evict) {
                evict.push(index);
            }
        }
        for (view, want) in updates {
            set_visible(&view, want, cx);
        }
        for index in evict.into_iter().rev() {
            self.pages.remove(index);
        }
    }
}

fn set_visible(view: &Entity<kg_webview::WebView>, want: bool, cx: &mut App) {
    let (visible, window) = {
        let view = view.read(cx);
        (view.visible(), view.window_handle().window_id())
    };
    let want = want && !window_covered(window, cx);
    if visible != want {
        view.update(cx, |view, _| if want { view.show() } else { view.hide() });
    }
}

pub(crate) fn reveal_view(view: &Entity<kg_webview::WebView>, cx: &mut App) {
    set_visible(view, true, cx);
}

pub(crate) fn conceal_view(view: &Entity<kg_webview::WebView>, cx: &mut App) {
    set_visible(view, false, cx);
}

pub(crate) fn conceal_global_at<K: 'static, M: 'static>(cx: &mut App, index: usize) {
    if let Some(view) = cx.default_global::<WebViewPool<K, M>>().pages[index]
        .state
        .view_cloned()
    {
        conceal_view(&view, cx);
    }
}

pub(crate) fn sync_global_visibility<K: Eq + 'static, M: 'static>(
    cx: &mut App,
    classify: impl FnMut(&mut Held<K, M>) -> SyncAction,
) {
    if !cx.has_global::<WebViewPool<K, M>>() {
        return;
    }
    let mut pool = WebViewPool {
        pages: std::mem::take(&mut cx.default_global::<WebViewPool<K, M>>().pages),
    };
    pool.sync_visibility(classify, cx);
    cx.default_global::<WebViewPool<K, M>>().pages = pool.pages;
}
