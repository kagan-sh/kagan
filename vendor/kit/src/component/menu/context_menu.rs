use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, DismissEvent, Element, ElementId, Entity,
    FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId,
    InteractiveElement, IntoElement, KeyBinding, LayoutId, LongPressEvent, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Position, Render, Style, StyleRefinement, Styled,
    Subscription, TouchPhase, Window, actions, anchored, deferred, div, point,
    prelude::FluentBuilder as _, px,
};

use crate::base::input::{NativeMenu, NativeMenuItem};
use crate::component::menu::{PopupMenu, PopupMenuItem};
use crate::component::{input::AnyInputState, root::WindowState};

actions!(menu, [ShowContextMenu]);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("shift-f10", ShowContextMenu, None)]);
}

pub(crate) type KeyboardTrigger = Rc<RefCell<Option<Rc<Trigger>>>>;

pub(crate) fn open_from_keyboard(
    trigger: &KeyboardTrigger,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(trigger) = trigger.borrow().clone() else {
        return false;
    };
    let bounds = trigger.hitbox.bounds;
    let x = if crate::base::LayoutDirection::global(cx).is_rtl() {
        (bounds.right() - px(1.)).max(bounds.left())
    } else {
        bounds.left()
    };
    let at = point(x, (bounds.bottom() - px(1.)).max(bounds.top()));
    open_menu(&trigger, at, window, cx);
    true
}

pub trait ContextMenuExt: InteractiveElement + ParentElement + Styled {
    #[track_caller]
    fn context_menu(
        mut self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> ContextMenu<Self>
    where
        Self: Sized,
    {
        let keyboard = KeyboardTrigger::default();
        self.interactivity().on_action({
            let keyboard = keyboard.clone();
            move |_: &ShowContextMenu, window, cx| {
                if !open_from_keyboard(&keyboard, window, cx) {
                    cx.propagate();
                }
            }
        });
        let caller = std::panic::Location::caller();
        let id = self
            .interactivity()
            .element_id
            .clone()
            .map(|id| ElementId::Name(format!("context-menu-{:?}", id).into()))
            .unwrap_or_else(|| ElementId::CodeLocation(*caller));
        let mut menu = ContextMenu::new(id, self).menu(f);
        menu.keyboard = keyboard;
        menu
    }
}

impl<E: InteractiveElement + ParentElement + Styled> ContextMenuExt for E {}

pub struct ContextMenu<E: ParentElement + Styled + Sized> {
    id: ElementId,
    element: Option<E>,
    menu: Option<Rc<MenuBuilder>>,
    _ignore_style: StyleRefinement,
    anchor: Anchor,
    occlude: bool,
    keyboard: KeyboardTrigger,
}

impl<E: ParentElement + Styled> ContextMenu<E> {
    pub fn new(id: impl Into<ElementId>, element: E) -> Self {
        Self {
            id: id.into(),
            element: Some(element),
            menu: None,
            anchor: Anchor::TopLeft,
            occlude: false,
            _ignore_style: StyleRefinement::default(),
            keyboard: KeyboardTrigger::default(),
        }
    }

    #[must_use]
    pub fn occlude(mut self, occlude: bool) -> Self {
        self.occlude = occlude;
        self
    }

    #[must_use]
    fn menu<F>(mut self, builder: F) -> Self
    where
        F: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    {
        self.menu = Some(Rc::new(builder));
        self
    }

    fn with_element_state<R>(
        &mut self,
        id: &GlobalElementId,
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(&mut Self, &mut ContextMenuState, &mut Window, &mut App) -> R,
    ) -> R {
        window.with_optional_element_state::<ContextMenuState, _>(
            Some(id),
            |element_state, window| {
                let mut element_state = element_state.unwrap().unwrap_or_default();
                let result = f(self, &mut element_state, window, cx);
                (result, Some(element_state))
            },
        )
    }
}

impl<E: ParentElement + Styled> ParentElement for ContextMenu<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        if let Some(element) = &mut self.element {
            element.extend(elements);
        }
    }
}

impl<E: ParentElement + Styled> Styled for ContextMenu<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        if let Some(element) = &mut self.element {
            element.style()
        } else {
            &mut self._ignore_style
        }
    }
}

struct ContextMenuSharedState {
    menu_view: Option<Entity<PopupMenu>>,
    selection_input: Option<AnyInputState>,
    open: bool,
    position: Point<Pixels>,
    trigger_focus_handle: Option<FocusHandle>,
    _subscription: Option<Subscription>,
}

pub struct ContextMenuState {
    element: Option<AnyElement>,
    draws_menu: Rc<Cell<bool>>,
    shared_state: Rc<RefCell<ContextMenuSharedState>>,
}

impl Default for ContextMenuState {
    fn default() -> Self {
        Self {
            element: None,
            draws_menu: Rc::default(),
            shared_state: Rc::new(RefCell::new(ContextMenuSharedState {
                menu_view: None,
                selection_input: None,
                open: false,
                position: Default::default(),
                trigger_focus_handle: None,
                _subscription: None,
            })),
        }
    }
}

struct DeferredMenu {
    draws: Rc<Cell<bool>>,
    menu_view: Entity<PopupMenu>,
    position: Point<Pixels>,
    anchor: Anchor,
    occlude: bool,
    menu: Option<AnyElement>,
}

impl DeferredMenu {
    #[cfg(not(feature = "gpui-fast"))]
    fn build_menu(&self, window: &mut Window, _: &App) -> AnyElement {
        deferred(anchored().child(self.scroll_blocker(window).child(self.menu())))
            .with_priority(crate::base::POPUP_PRIORITY)
            .into_any()
    }

    #[cfg(feature = "gpui-fast")]
    fn build_menu(&self, window: &mut Window, cx: &App) -> AnyElement {
        use crate::component::beyond_window::ExtendBeyondWindow as _;

        div()
            .child(
                deferred(anchored().child(self.scroll_blocker(window)))
                    .with_priority(crate::base::POPUP_PRIORITY),
            )
            .child(
                deferred(self.menu())
                    .with_priority(crate::base::POPUP_PRIORITY)
                    .extend_beyond_window(cx),
            )
            .into_any_element()
    }

    fn menu(&self) -> impl IntoElement + use<> {
        anchored()
            .position(self.position)
            .snap_to_window_with_margin(px(8.))
            .anchor(self.anchor)
            .child(self.menu_view.clone())
    }

    fn scroll_blocker(&self, window: &Window) -> gpui::Div {
        div()
            .w(window.bounds().size.width)
            .h(window.bounds().size.height)
            .when(self.occlude, |this| this.occlude())
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
    }
}

impl Element for DeferredMenu {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.draws.get() {
            return;
        }
        let mut menu = self.build_menu(window, cx);
        menu.prepaint_as_root(bounds.origin, window.viewport_size().into(), window, cx);
        self.menu = Some(menu);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(menu) = &mut self.menu {
            menu.paint(window, cx);
        }
    }
}

impl<E: ParentElement + Styled + IntoElement + 'static> Element for ContextMenu<E> {
    type RequestLayoutState = ContextMenuState;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let anchor =
            crate::base::logical_anchor(self.anchor, crate::base::LayoutDirection::global(cx));

        self.with_element_state(
            id.unwrap(),
            window,
            cx,
            |this, state: &mut ContextMenuState, window, cx| {
                let (position, open) = {
                    let shared_state = state.shared_state.borrow();
                    (shared_state.position, shared_state.open)
                };
                state
                    .shared_state
                    .borrow_mut()
                    .trigger_focus_handle
                    .get_or_insert_with(|| cx.focus_handle());
                let menu_view = state.shared_state.borrow().menu_view.clone();
                let draws_menu = Rc::new(Cell::new(false));
                let menu_element = menu_view
                    .filter(|menu| open && !menu.read(cx).is_empty())
                    .map(|menu_view| DeferredMenu {
                        draws: draws_menu.clone(),
                        menu_view,
                        position,
                        anchor,
                        occlude: this.occlude,
                        menu: None,
                    });

                let mut element = this
                    .element
                    .take()
                    .expect("Element should exists.")
                    .children(menu_element)
                    .into_any_element();

                let layout_id = element.request_layout(window, cx);

                (
                    layout_id,
                    ContextMenuState {
                        element: Some(element),
                        draws_menu,
                        shared_state: state.shared_state.clone(),
                    },
                )
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(trigger_focus) = request_layout
            .shared_state
            .borrow()
            .trigger_focus_handle
            .as_ref()
        {
            window.set_focus_handle(trigger_focus, cx);
        }
        let position = request_layout.shared_state.borrow().position;
        request_layout.draws_menu.set(bounds.contains(&position));
        if let Some(element) = &mut request_layout.element {
            element.prepaint(window, cx);
        }
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let trigger = Rc::new(Trigger {
            shared_state: request_layout.shared_state.clone(),
            builder: self.menu.clone(),
            hitbox: hitbox.clone(),
            parent: PAINTING_TRIGGER.with(|current| current.borrow().clone()),
        });

        window.on_mouse_event({
            let trigger = trigger.clone();
            move |event: &LongPressEvent, phase, window, cx| {
                if phase.bubble()
                    && event.phase == TouchPhase::Started
                    && !window.default_prevented()
                    && trigger.hitbox.is_hovered(window)
                    && !crate::base::TextSelection::is_selectable_at(
                        event.start_position,
                        window,
                        cx,
                    )
                {
                    window.prevent_default();
                    open_menu(&trigger, event.start_position, window, cx);
                }
            }
        });

        window.on_mouse_event({
            let trigger = trigger.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && event.button == MouseButton::Right
                    && trigger.hitbox.is_hovered(window)
                {
                    cx.stop_propagation();
                    open_menu(&trigger, event.position, window, cx);
                }
            }
        });

        *self.keyboard.borrow_mut() = Some(trigger.clone());

        let parent = PAINTING_TRIGGER.with(|current| current.replace(Some(trigger)));
        if let Some(element) = &mut request_layout.element {
            element.paint(window, cx);
        }
        PAINTING_TRIGGER.with(|current| *current.borrow_mut() = parent);
    }
}

type MenuBuilder = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

pub(crate) struct Trigger {
    shared_state: Rc<RefCell<ContextMenuSharedState>>,
    builder: Option<Rc<MenuBuilder>>,
    hitbox: Hitbox,
    parent: Option<Rc<Trigger>>,
}

thread_local! {
    static PAINTING_TRIGGER: RefCell<Option<Rc<Trigger>>> = const { RefCell::new(None) };
}

fn open_menu(trigger: &Rc<Trigger>, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    if let Some(overlay) = WindowState::tooltip_overlay(window, cx) {
        overlay.update(cx, |overlay, cx| overlay.hide(cx));
    }

    let mut candidates = vec![trigger.clone()];
    let mut parent = trigger.parent.clone();
    while let Some(trigger) = parent {
        if trigger.hitbox.is_hovered(window) {
            candidates.push(trigger.clone());
        }
        parent = trigger.parent.clone();
    }

    let previous_focus_handle = window.focused(cx).and_then(|focused| {
        candidates
            .iter()
            .find_map(|trigger| {
                let shared_state = trigger.shared_state.borrow();
                shared_state
                    .menu_view
                    .as_ref()
                    .filter(|menu| menu.read(cx).focus_handle == focused)
                    .map(|menu| menu.read(cx).previous_focus_handle.clone())
            })
            .unwrap_or(Some(focused))
    });

    let previous_selection_input = candidates.iter().find_map(|trigger| {
        let state = trigger.shared_state.borrow();
        let menu_focused = state.menu_view.as_ref().is_some_and(|menu| {
            let focus = menu.focus_handle(cx);
            focus.is_focused(window) || focus.contains_focused(window, cx)
        });
        state
            .selection_input
            .as_ref()
            .filter(|input| menu_focused || input.focus_handle(cx).is_focused(window))
            .cloned()
    });
    for trigger in &candidates {
        let mut shared_state = trigger.shared_state.borrow_mut();
        shared_state.menu_view = None;
        shared_state.selection_input = None;
        shared_state._subscription = None;
        shared_state.open = false;
    }

    window.defer(cx, {
        move |window, cx| {
            let selection_input =
                WindowState::try_update(window, cx, |state, _, _| state.focused_input.clone())
                    .flatten()
                    .filter(|input| input.focus_handle(cx).is_focused(window))
                    .or(previous_selection_input);
            let Some((shared_state, menu)) = candidates.into_iter().find_map(|trigger| {
                let builder = trigger.builder.clone()?;
                let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                    builder(menu, window, cx)
                });
                (!menu.read(cx).is_empty()).then(|| (trigger.shared_state.clone(), menu))
            }) else {
                return;
            };
            {
                let mut shared_state = shared_state.borrow_mut();
                shared_state.position = position;
                shared_state.open = true;
            }
            let trigger_focus_handle = shared_state.borrow().trigger_focus_handle.clone();
            menu.update(cx, |menu, cx| {
                menu.set_trigger_focus(trigger_focus_handle, cx);
                menu.set_previous_focus(previous_focus_handle, cx);
            });

            let selection_input = selection_input.filter(|input| {
                let Some(bounds) = input.input_bounds(cx) else {
                    return false;
                };
                match menu.read(cx).action_context.as_ref() {
                    Some(target) => target == &input.focus_handle(cx),
                    None => bounds.contains(&position),
                }
            });
            if let Some(input) = selection_input.as_ref() {
                input.set_selection_focus(Some(menu.focus_handle(cx)), cx);
            }

            menu.focus_handle(cx).focus(window, cx);

            let _subscription = window.subscribe(&menu, cx, {
                let shared_state = Rc::downgrade(&shared_state);
                move |_, _: &DismissEvent, window, _cx| {
                    if let Some(shared_state) = shared_state.upgrade() {
                        let mut state = shared_state.borrow_mut();
                        state.open = false;
                        state.selection_input = None;
                        window.refresh();
                    }
                }
            });

            {
                let mut state = shared_state.borrow_mut();
                state.menu_view = Some(menu.clone());
                state.selection_input = selection_input;
                state._subscription = Some(_subscription);
                window.refresh();
            }
        }
    });
}

pub(crate) struct ContextMenuOverlay {
    active: Option<ActiveMenu>,
}

struct ActiveMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    _subscription: Subscription,
}

impl ContextMenuOverlay {
    pub(crate) fn new() -> Self {
        Self { active: None }
    }

    fn show(
        &mut self,
        items: Vec<NativeMenuItem>,
        position: Point<Pixels>,
        action_context: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            if let Some(handle) = action_context {
                menu = menu.action_context(handle);
            }
            for item in items {
                menu = match item {
                    NativeMenuItem::Separator => menu.separator(),
                    NativeMenuItem::Action {
                        label,
                        disabled,
                        action,
                    } => menu.item(PopupMenuItem::new(label).action(action).disabled(disabled)),
                };
            }
            menu
        });
        let subscription = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active = None;
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);
        self.active = Some(ActiveMenu {
            menu,
            position,
            _subscription: subscription,
        });
        cx.notify();
    }
}

impl Render for ContextMenuOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.active.as_ref().map(|active| {
            deferred(
                anchored()
                    .position(active.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(active.menu.clone()),
            )
            .with_priority(crate::base::POPUP_PRIORITY)
        }))
    }
}

pub(crate) fn show_input_menu(
    menu: NativeMenu,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let action_context = window.focused(cx);
    let Some(overlay) = WindowState::context_menu_overlay(window, cx) else {
        return;
    };
    overlay.update(cx, |overlay, cx| {
        overlay.show(menu.items, position, action_context, window, cx);
    });
}
