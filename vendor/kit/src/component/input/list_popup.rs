//! The popup behind [`Input::list`](super::Input::list): a [`List`] under the
//! field that searches with the field's text, the counterpart of an HTML
//! `<input list>`.

use std::rc::Rc;

use crate::base::{DeferredPopover, GlobalState};
use gpui::{
    AnyElement, App, Bounds, Context, Edges, Entity, Focusable as _, InteractiveElement,
    IntoElement, Length, MouseDownEvent, ParentElement, Pixels, Styled as _, Subscription, Task,
    Window, deferred, rems,
};

use super::{Enter, Escape, InputEvent, InputState, MoveDown, MoveUp};
use crate::component::beyond_window::ExtendBeyondWindow as _;
use crate::component::{
    ElementExt as _, Sizable as _, Size, StyledExt as _, ThemeStyled as _,
    list::{ItemsHeight, List, ListDelegate, ListEvent, ListState},
    searchable_list::state::{MenuSide, menu_popup},
    sizing::DROPDOWN_LIST_PADDING,
    v_flex,
};

/// [`ListState`] with its delegate type erased, so that `Input` stays
/// non-generic.
pub(super) trait InputList {
    fn id(&self) -> u64;
    fn watch(&self, menu: &mut Context<Menu>, window: &mut Window) -> [Subscription; 2];
    fn search(&self, query: String, window: &mut Window, cx: &mut App);
    fn cancel_search(&self, cx: &mut App);
    fn is_showing(&self, cx: &App) -> bool;
    fn has_items(&self, cx: &App) -> bool;
    fn has_selection(&self, cx: &App) -> bool;
    fn select_first(&self, window: &mut Window, cx: &mut App);
    fn select_next(&self, window: &mut Window, cx: &mut App);
    fn select_prev(&self, window: &mut Window, cx: &mut App);
    fn confirm(&self, window: &mut Window, cx: &mut App);
    fn cancel(&self, window: &mut Window, cx: &mut App);
    fn render(&self, size: Size, max_h: Length) -> AnyElement;
    fn items_height(&self, cx: &App) -> ItemsHeight;
}

impl<D: ListDelegate> InputList for Entity<ListState<D>> {
    fn id(&self) -> u64 {
        self.entity_id().as_u64()
    }

    fn watch(&self, cx: &mut Context<Menu>, window: &mut Window) -> [Subscription; 2] {
        [
            // A search that finishes changes what shows, and re-renders only
            // the list unless the view holding the input hears of it too.
            cx.observe(self, |menu, _, cx| {
                menu.sync_token(cx);
                cx.notify();
            }),
            cx.subscribe_in(self, window, |menu, _, event: &ListEvent, _, cx| {
                match event {
                    ListEvent::Confirm(_) => menu.accept(cx),
                    ListEvent::Cancel => menu.close(cx),
                    ListEvent::Select(_) => {}
                }
                cx.notify();
            }),
        ]
    }

    fn search(&self, query: String, window: &mut Window, cx: &mut App) {
        self.update(cx, |list, cx| list.search_from_input(query, window, cx));
    }

    fn cancel_search(&self, cx: &mut App) {
        self.update(cx, |list, _| list.cancel_search());
    }

    fn is_showing(&self, cx: &App) -> bool {
        self.read(cx).delegate().loading(cx) || self.has_items(cx)
    }

    fn has_items(&self, cx: &App) -> bool {
        self.read(cx).has_items(cx)
    }

    fn has_selection(&self, cx: &App) -> bool {
        self.read(cx).selected_item_exists(cx)
    }

    fn select_first(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |list, cx| list.select_first_item(window, cx));
    }

    fn select_next(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |list, cx| {
            list.on_action_select_next(&crate::component::actions::SelectDown, window, cx)
        });
    }

    fn select_prev(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |list, cx| list.select_prev_or_none(window, cx));
    }

    fn confirm(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |list, cx| {
            list.on_action_confirm(
                &crate::component::actions::Confirm { secondary: false },
                window,
                cx,
            )
        });
    }

    fn cancel(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |list, cx| {
            list.on_action_cancel(&crate::component::actions::Cancel, window, cx)
        });
    }

    fn render(&self, size: Size, max_h: Length) -> AnyElement {
        List::new(self)
            .with_size(size)
            .max_h(max_h)
            .hold_items_height(false)
            .paddings(Edges::all(DROPDOWN_LIST_PADDING))
            .into_any_element()
    }

    fn items_height(&self, cx: &App) -> ItemsHeight {
        self.read(cx).items_height()
    }
}

/// What the popup remembers between frames, keyed to its input and list.
pub(super) struct Menu {
    list: Rc<dyn InputList>,
    open: bool,
    /// The query the list last searched for.
    searched: Option<String>,
    /// The input's text as last seen, so that a change event that leaves the
    /// text as it was starts nothing.
    text: Option<String>,
    /// The search the last change asked for. It starts after the change's
    /// effects are done, so that accepting a row, which writes the text before
    /// the list reports the accept, can drop it.
    pending_search: Task<()>,
    /// Set from accepting a row until its effects are done: a change in that
    /// time is the accepted value being written, wherever it is written from.
    accepting: bool,
    _end_accepting: Task<()>,
    /// The input's bounds as last laid out, which the popup is placed against
    /// and which a press may land in without closing it.
    field: Bounds<Pixels>,
    /// The side the popup is on while it shows, and how tall its list may be.
    side: MenuSide,
    /// Held only while the popup shows, so the input's context menu keeps
    /// working when there is nothing to show.
    _deferred: Option<DeferredPopover>,
    _subscriptions: [Subscription; 3],
}

impl Menu {
    fn new(
        input: &Entity<InputState>,
        list: Rc<dyn InputList>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [observe, events] = list.watch(cx, window);
        Self {
            list,
            open: false,
            searched: None,
            text: None,
            pending_search: Task::ready(()),
            accepting: false,
            _end_accepting: Task::ready(()),
            field: Bounds::default(),
            side: MenuSide::default(),
            _deferred: None,
            _subscriptions: [
                observe,
                events,
                cx.subscribe_in(input, window, Self::on_input_event),
            ],
        }
    }

    fn on_input_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // Only what the user types searches: a change made in code to an
            // input they are not in leaves the list alone.
            InputEvent::Change if input.focus_handle(cx).is_focused(window) => {
                let query = input.read(cx).value().trim().to_string();
                if self.text.as_ref() == Some(&query) {
                    return;
                }
                self.text = Some(query.clone());
                if self.accepting {
                    return;
                }
                self.pending_search = cx.spawn_in(window, async move |menu, cx| {
                    _ = menu.update_in(cx, |menu, window, cx| {
                        menu.open = true;
                        menu.search(query, window, cx);
                        cx.notify();
                    });
                });
                return;
            }
            InputEvent::Blur => self.close(cx),
            _ => return,
        }
        cx.notify();
    }

    /// A row was accepted, by key or click: close, and let the text it writes
    /// start no search. The write may come before this, from the delegate's
    /// `confirm`, or after it, from a `ListEvent::Confirm` subscription.
    fn accept(&mut self, cx: &mut Context<Self>) {
        self.list.cancel_search(cx);
        // The list's rows are for the text before the accept.
        self.searched = None;
        self.accepting = true;
        self._end_accepting = cx.spawn(async move |menu, cx| {
            _ = menu.update(cx, |menu, _| menu.accepting = false);
        });
        self.close(cx);
    }

    fn search(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.searched = Some(query.clone());
        self.list.search(query, window, cx);
        self.sync_token(cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.pending_search = Task::ready(());
        self.sync_token(cx);
    }

    fn is_showing(&self, cx: &App) -> bool {
        self.open && self.list.is_showing(cx)
    }

    fn sync_token(&mut self, cx: &mut Context<Self>) {
        let showing = self.is_showing(cx);
        if showing != self._deferred.is_some() {
            self._deferred = showing.then(|| GlobalState::register_deferred_popover(cx));
            if !showing {
                self.side.reset();
                self.list.items_height(cx).held.set(None);
            }
        }
    }

    /// Down on a closed popup: show results for the current text, searching
    /// first when the list holds results for some other text.
    fn open_with(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.pending_search = Task::ready(());
        if self.searched.as_ref() == Some(&query) {
            self.list.select_first(window, cx);
            self.sync_token(cx);
        } else {
            self.search(query, window, cx);
        }
        cx.notify();
    }
}

/// One input's list popup for one frame.
pub(super) struct ListPopup {
    menu: Entity<Menu>,
    input: Entity<InputState>,
    list: Rc<dyn InputList>,
    visible: bool,
    editable: bool,
    size: Size,
    field: Bounds<Pixels>,
}

impl ListPopup {
    /// The popup for `input`. A disabled or read-only input offers none, and
    /// the popup shows only while the input has focus.
    pub(super) fn new(
        input: &Entity<InputState>,
        list: Rc<dyn InputList>,
        editable: bool,
        size: Size,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let key = format!("input-list-{}-{}", input.entity_id().as_u64(), list.id());
        let menu = window.use_keyed_state(gpui::ElementId::Name(key.into()), cx, {
            let list = list.clone();
            |window, cx| Menu::new(input, list, window, cx)
        });
        let visible =
            editable && input.focus_handle(cx).is_focused(window) && menu.read(cx).is_showing(cx);
        let field = menu.read(cx).field;
        Self {
            menu,
            input: input.clone(),
            list,
            visible,
            editable,
            size,
            field,
        }
    }

    /// Whether the popup shows in this frame.
    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    /// Add the keys, bounds observer and popup to the input's root.
    ///
    /// The keys are captured, so they reach the list before the input's own
    /// handlers, and only while they have something to do: otherwise Up and
    /// Down move the caret, Escape and Enter reach the input as usual. The
    /// list never takes focus, so its own key bindings do not run.
    pub(super) fn attach<E>(self, element: E, cx: &App) -> E
    where
        E: InteractiveElement + ParentElement,
    {
        let Self {
            menu,
            input,
            list,
            visible,
            editable,
            size,
            field,
        } = self;

        // Read when a key arrives rather than at render: a change or a
        // search may have opened or closed the popup since.
        let showing = {
            let menu = menu.clone();
            move |cx: &App| editable && menu.read(cx).is_showing(cx)
        };

        let mut element = element
            .on_prepaint({
                let menu = menu.clone();
                move |bounds, _, cx| menu.update(cx, |menu, _| menu.field = bounds)
            })
            .capture_action({
                let (menu, input, list) = (menu.clone(), input.clone(), list.clone());
                let showing = showing.clone();
                move |_: &MoveDown, window, cx| {
                    if !editable {
                        return;
                    }
                    if showing(cx) {
                        list.select_next(window, cx);
                    } else {
                        let query = input.read(cx).value().trim().to_string();
                        menu.update(cx, |menu, cx| menu.open_with(query, window, cx));
                        // With nothing to offer, Down is the input's.
                        if !showing(cx) {
                            return;
                        }
                    }
                    cx.stop_propagation();
                }
            })
            .capture_action({
                let (list, showing) = (list.clone(), showing.clone());
                move |_: &MoveUp, window, cx| {
                    if showing(cx) {
                        list.select_prev(window, cx);
                        cx.stop_propagation();
                    }
                }
            })
            .capture_action({
                let (list, showing) = (list.clone(), showing.clone());
                move |_: &Escape, window, cx| {
                    if showing(cx) {
                        list.cancel(window, cx);
                        cx.stop_propagation();
                    }
                }
            })
            .capture_action({
                let (menu, list) = (menu.clone(), list.clone());
                move |_: &Enter, window, cx| {
                    if showing(cx) && list.has_selection(cx) {
                        list.confirm(window, cx);
                        cx.stop_propagation();
                    } else {
                        // The input submits its text. A search the typing
                        // asked for, or results still on their way, must not
                        // open the popup afterwards.
                        menu.update(cx, |menu, cx| {
                            menu.close(cx);
                            cx.notify();
                        });
                    }
                }
            });
        if visible {
            element.extend([popup(&menu, &input, &*list, size, field, cx)]);
        }
        element
    }
}

/// The list under the field, as wide as it, placed and animated as every
/// dropdown is: it flips above or stays inside the window near an edge.
fn popup(
    menu: &Entity<Menu>,
    input: &Entity<InputState>,
    list: &dyn InputList,
    size: Size,
    field: Bounds<Pixels>,
    cx: &App,
) -> AnyElement {
    let side = menu.read(cx).side.clone();
    deferred(menu_popup(
        &side,
        ("input-list", input.entity_id()),
        field,
        list.items_height(cx),
        v_flex()
            .occlude()
            .w(field.size.width)
            .popover_style(cx)
            // Claimed in the capture phase, before the list's focus handle
            // would take focus from the input.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down_out({
                let menu = menu.clone();
                move |event: &MouseDownEvent, _, cx| {
                    menu.update(cx, |menu, cx| {
                        if !menu.field.contains(&event.position) {
                            menu.close(cx);
                            cx.notify();
                        }
                    })
                }
            })
            .child(list.render(size, side.items_max_h(rems(20.).into()))),
        cx,
    ))
    .with_priority(crate::base::POPUP_PRIORITY)
    .extend_beyond_window(cx)
    .into_any_element()
}
