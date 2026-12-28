use crate::base::{TextSelection, TextSelectionScopeId};
use crate::component::{
    ActiveTheme, input::AnyInputState, menu::ContextMenuOverlay, tooltip::tooltip_renderer,
};
use gpui::{
    App, AppContext, Context, DispatchPhase, Entity, IntoElement, MouseDownEvent,
    ParentElement as _, Render, Styled, Subscription, WeakEntity, Window, canvas, div,
};

pub(crate) fn init(cx: &mut App) {
    crate::base::Root::register_plugin::<WindowStateHost>(cx, WindowStateHost::new);
}

struct WindowStateHost {
    state: Entity<WindowState>,
    _observe: Subscription,
    _release: Subscription,
}

impl WindowStateHost {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| WindowState::new(cx));
        let _observe = cx.observe(&state, |_, _, cx| cx.notify());
        let window_id = window.window_handle().window_id();
        cx.default_global::<WindowStates>()
            .0
            .insert(window_id, state.downgrade());
        let _release = cx.on_release(move |_, cx| {
            if cx.has_global::<WindowStates>() {
                cx.global_mut::<WindowStates>().0.remove(&window_id);
            }
        });
        Self {
            state,
            _observe,
            _release,
        }
    }
}

#[derive(Default)]
struct WindowStates(std::collections::HashMap<gpui::WindowId, WeakEntity<WindowState>>);

impl gpui::Global for WindowStates {}

impl Render for WindowStateHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.state.clone()
    }
}

pub(crate) struct WindowState {
    pub(super) focused_input: Option<AnyInputState>,
    pub(crate) tooltip_overlay: Entity<crate::base::TooltipOverlay>,
    context_menu_overlay: Entity<ContextMenuOverlay>,
    selection_scope: TextSelectionScopeId,
}

impl WindowState {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focused_input: None,
            tooltip_overlay: cx
                .new(|_| crate::base::TooltipOverlay::new().render_with(tooltip_renderer())),
            context_menu_overlay: cx.new(|_| ContextMenuOverlay::new()),
            selection_scope: TextSelectionScopeId::default(),
        }
    }

    pub(crate) fn entity(window: &Window, cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<WindowStates>()?
            .0
            .get(&window.window_handle().window_id())?
            .upgrade()
    }

    pub(crate) fn active_text_selection_scope(&self) -> TextSelectionScopeId {
        self.selection_scope
    }

    pub(crate) fn try_read<'a>(window: &Window, cx: &'a App) -> Option<&'a Self> {
        Self::entity(window, cx).map(|root| root.read(cx))
    }

    pub(crate) fn try_update<F, R>(window: &mut Window, cx: &mut App, f: F) -> Option<R>
    where
        F: FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    {
        let root = Self::entity(window, cx)?;
        Some(root.update(cx, |root, cx| f(root, window, cx)))
    }

    pub(crate) fn tooltip_overlay(
        window: &Window,
        cx: &App,
    ) -> Option<Entity<crate::base::TooltipOverlay>> {
        let root = Self::entity(window, cx)?;
        Some(root.read(cx).tooltip_overlay.clone())
    }

    pub(crate) fn context_menu_overlay(
        window: &Window,
        cx: &App,
    ) -> Option<Entity<ContextMenuOverlay>> {
        let root = Self::entity(window, cx)?;
        Some(root.read(cx).context_menu_overlay.clone())
    }

    fn tooltip_press_listener(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let press_state = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let Some(state) = press_state.upgrade() else {
                        return;
                    };
                    let overlay = state.read(cx).tooltip_overlay.clone();
                    overlay.update(cx, |overlay, cx| overlay.hide(cx));
                });
            },
        )
    }
}

impl crate::base::RootPlugin for WindowStateHost {
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_rem_size(cx.theme().font_size);
        let scope = self.state.read(cx).active_text_selection_scope();
        TextSelection::activate_scope(scope, window, cx);
    }

    fn style(&self, surface: &mut gpui::Stateful<gpui::Div>, _window: &mut Window, cx: &mut App) {
        use gpui::{Refineable as _, Styled as _};
        surface.style().refine(
            &gpui::StyleRefinement::default()
                .font_family(cx.theme().font_family.clone())
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground),
        );
        if crate::base::LayoutDirection::global(cx).is_rtl() {
            surface.style().text.text_align = Some(gpui::TextAlign::Right);
        }
    }
}

impl Render for WindowState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .child(self.tooltip_overlay.clone())
            .child(self.tooltip_press_listener(cx))
            .child(self.context_menu_overlay.clone())
    }
}
