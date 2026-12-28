use std::{ops::Range, time::Duration};

use crate::base::motion::{Transition, transition};
use gpui::{
    AnyElement, App, Context, ElementId, Entity, FollowMode, Hsla, InteractiveElement as _,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _, Pixels, RenderOnce,
    Role, StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div, linear_color_stop,
    linear_gradient, list, prelude::FluentBuilder as _, px, rems,
};

use crate::component::{StyledExt as _, scroll::ScrollableElement as _};

const LIST_OVERDRAW: gpui::Pixels = px(400.);
const BOTTOM_FADE_TRANSITION: Duration = Duration::from_millis(200);

pub struct MessageScrollerState {
    list_state: ListState,
    entity: gpui::WeakEntity<Self>,
    uniform_item_height: Option<Pixels>,
    uniform_item_height_pending: bool,
}

impl MessageScrollerState {
    pub fn new(item_count: usize, cx: &mut Context<Self>) -> Self {
        let entity = cx.weak_entity();
        Self {
            list_state: Self::list_state(item_count, ListAlignment::Top, &entity),
            entity,
            uniform_item_height: None,
            uniform_item_height_pending: false,
        }
    }

    fn list_state(
        item_count: usize,
        alignment: ListAlignment,
        entity: &gpui::WeakEntity<Self>,
    ) -> ListState {
        let list_state = ListState::new(item_count, alignment, LIST_OVERDRAW);
        list_state.set_follow_mode(FollowMode::Tail);

        let weak_state = entity.clone();
        list_state.set_scroll_handler(move |_, _, cx| {
            let weak_state = weak_state.clone();

            cx.defer(move |cx| {
                let _ = weak_state.update(cx, |_, cx| cx.notify());
            });
        });

        list_state
    }

    pub fn with_uniform_item_height(mut self, height: Pixels) -> Self {
        self.uniform_item_height = Some(height);
        self.uniform_item_height_pending = true;
        self
    }

    pub fn with_alignment(mut self, alignment: ListAlignment) -> Self {
        let item_count = self.list_state.item_count();
        self.list_state = Self::list_state(item_count, alignment, &self.entity);
        self
    }

    pub fn item_count(&self) -> usize {
        self.list_state.item_count()
    }

    pub fn is_scrolled_up(&self) -> bool {
        self.list_state.max_offset_for_scrollbar().y > px(0.)
            && !self.list_state.is_following_tail()
            && !self.list_state.is_scrolled_to_end().unwrap_or(false)
    }

    pub fn is_following_tail(&self) -> bool {
        self.list_state.is_following_tail()
    }

    pub fn logical_scroll_top(&self) -> ListOffset {
        self.list_state.logical_scroll_top()
    }

    pub fn reset(&mut self, item_count: usize, cx: &mut Context<Self>) {
        match self.uniform_item_height {
            Some(height) if !self.uniform_item_height_pending => {
                self.list_state
                    .reset_with_uniform_height(item_count, height);
            }
            _ => self.list_state.reset(item_count),
        }
        self.list_state.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    pub fn splice(
        &mut self,
        old_range: Range<usize>,
        count: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.valid_range(&old_range) {
            return false;
        }

        let neighbor = old_range.start.checked_sub(1);
        let touches_start = old_range.start == 0;
        let hint = self.hint_for_rows_added_out_of_view(&old_range, count);
        self.list_state.splice(old_range, count);

        if let Some(height) = hint {
            let _ = self.list_state.clone().with_uniform_item_height(height);
        }

        if let Some(last) = self.list_state.item_count().checked_sub(1) {
            self.list_state.remeasure_items(last..last + 1);
            if let Some(neighbor) = neighbor.filter(|neighbor| *neighbor != last) {
                self.list_state.remeasure_items(neighbor..neighbor + 1);
            }
        }

        if touches_start {
            for index in [0, count] {
                if index < self.list_state.item_count() {
                    self.list_state.remeasure_items(index..index + 1);
                }
            }
        }

        cx.notify();
        true
    }

    pub fn append(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        let item_count = self.list_state.item_count();
        self.splice(item_count..item_count, count, cx)
    }

    pub fn prepend(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        self.splice(0..0, count, cx)
    }

    pub fn remeasure(&mut self, cx: &mut Context<Self>) {
        self.list_state.remeasure();
        cx.notify();
    }

    pub fn remeasure_items(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> bool {
        if !self.valid_range(&range) {
            return false;
        }

        self.list_state.remeasure_items(range);
        cx.notify();
        true
    }

    pub fn scroll_to_item(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        self.scroll_to_offset(
            ListOffset {
                item_ix: index,
                offset_in_item: px(0.),
            },
            cx,
        )
    }

    pub fn scroll_to_offset(&mut self, offset: ListOffset, cx: &mut Context<Self>) -> bool {
        if offset.item_ix >= self.list_state.item_count() {
            return false;
        }

        self.list_state.scroll_to(offset);
        cx.notify();
        true
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.list_state.set_follow_mode(FollowMode::Tail);
        self.list_state.scroll_to_end();
        cx.notify();
    }

    fn hint_for_rows_added_out_of_view(
        &self,
        old_range: &Range<usize>,
        count: usize,
    ) -> Option<Pixels> {
        let height = self
            .uniform_item_height
            .filter(|_| !self.uniform_item_height_pending)?;
        if count <= old_range.len() {
            return None;
        }
        let item_count = self.list_state.item_count();
        let shows_end = self.list_state.is_following_tail() && old_range.start == item_count;
        if shows_end || self.list_state.logical_scroll_top().item_ix >= item_count {
            let rows = (count + (item_count - old_range.end)) as f32;
            let fits = height * rows <= self.list_state.viewport_bounds().size.height;
            return (!fits).then_some(height);
        }
        let above = old_range.end <= self.list_state.logical_scroll_top().item_ix;
        let below = old_range
            .start
            .checked_sub(1)
            .is_some_and(|before| self.list_state.item_is_below_viewport(before) != Some(false));
        (above || below).then_some(height)
    }

    fn apply_pending_uniform_item_height(&mut self, cx: &mut Context<Self>) {
        if !self.uniform_item_height_pending {
            return;
        }
        let Some(height) = self.uniform_item_height else {
            return;
        };
        if self.list_state.viewport_bounds().size.width <= px(0.) {
            return;
        }

        self.uniform_item_height_pending = false;
        let _ = self.list_state.clone().with_uniform_item_height(height);
        cx.notify();
    }

    fn valid_range(&self, range: &Range<usize>) -> bool {
        range.start <= range.end && range.end <= self.list_state.item_count()
    }
}

#[derive(IntoElement)]
pub struct MessageScroller {
    id: ElementId,
    state: Entity<MessageScrollerState>,
    renderer: Box<dyn FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static>,
    style: StyleRefinement,
    content_style: StyleRefinement,
    list_style: StyleRefinement,
    row_style: StyleRefinement,
    bottom_fade: Option<Hsla>,
    scrollbar: bool,
}

impl MessageScroller {
    pub fn new<E>(
        id: impl Into<ElementId>,
        state: Entity<MessageScrollerState>,
        renderer: impl FnMut(usize, &mut Window, &mut App) -> E + 'static,
    ) -> Self
    where
        E: IntoElement,
    {
        let mut renderer = renderer;
        Self {
            id: id.into(),
            state,
            renderer: Box::new(move |index, window, cx| {
                renderer(index, window, cx).into_any_element()
            }),
            style: StyleRefinement::default(),
            content_style: StyleRefinement::default(),
            list_style: StyleRefinement::default(),
            row_style: StyleRefinement::default(),
            bottom_fade: None,
            scrollbar: true,
        }
    }

    pub fn scrollbar(mut self, scrollbar: bool) -> Self {
        self.scrollbar = scrollbar;
        self
    }

    pub fn with_content_style(mut self, style: StyleRefinement) -> Self {
        self.content_style = style;
        self
    }

    pub fn with_list_style(mut self, style: StyleRefinement) -> Self {
        self.list_style = style;
        self
    }

    pub fn with_row_style(mut self, style: StyleRefinement) -> Self {
        self.row_style = style;
        self
    }

    pub fn with_bottom_fade(mut self, color: impl Into<Hsla>) -> Self {
        self.bottom_fade = Some(color.into());
        self
    }
}

impl Styled for MessageScroller {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MessageScroller {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let root_id = self.id.clone();
        let (list_state, scrolled_up, hint_pending) = {
            let state = self.state.read(cx);
            (
                state.list_state.clone(),
                state.is_scrolled_up(),
                state.uniform_item_height_pending,
            )
        };
        if hint_pending {
            let state = self.state.clone();
            window.defer(cx, move |_, cx| {
                state.update(cx, |state, cx| state.apply_pending_uniform_item_height(cx));
            });
        }
        let bottom_fade_visibility = if self.bottom_fade.is_some() {
            transition(
                (root_id.clone(), "bottom-fade-visibility"),
                if scrolled_up { 1. } else { 0. },
                Transition::new(BOTTOM_FADE_TRANSITION),
                window,
                cx,
            )
        } else {
            0.
        };
        let row_style = self.row_style;
        let mut renderer = self.renderer;

        let mut list_style = self.list_style;
        let row_inset_left = list_style.padding.left.take();
        let row_inset_right = list_style.padding.right.take();
        let row_inset_top = list_style.padding.top.take();
        let row_inset_bottom = list_style.padding.bottom.take();

        let item_count = list_state.item_count();
        let list = list(list_state.clone(), move |index, window, cx| {
            div()
                .w_full()
                .when(index == 0, |this| match row_inset_top {
                    Some(top) => this.pt(top),
                    None => this.pt_2(),
                })
                .when(index + 1 == item_count, |this| match row_inset_bottom {
                    Some(bottom) => this.pb(bottom),
                    None => this.pb_2(),
                })
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px_3()
                        .when(index + 1 < item_count, |this| this.pb_8())
                        .when_some(row_inset_left, |this, left| this.pl(left))
                        .when_some(row_inset_right, |this, right| this.pr(right))
                        .refine_style(&row_style)
                        .child(renderer(index, window, cx)),
                )
                .into_any_element()
        })
        .size_full()
        .min_h_0()
        .refine_style(&list_style);

        let viewport = div()
            .id((root_id.clone(), "viewport"))
            .role(Role::Log)
            .size_full()
            .min_h_0()
            .min_w_0()
            .child(list)
            .when_some(
                self.bottom_fade.filter(|_| bottom_fade_visibility > 0.),
                |this, color| {
                    this.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(rems(3.))
                            .opacity(bottom_fade_visibility)
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(color.opacity(0.), 0.),
                                linear_color_stop(color, 1.),
                            )),
                    )
                },
            )
            .when(self.scrollbar, |this| this.vertical_scrollbar(&list_state))
            .refine_style(&self.content_style);

        div()
            .id(root_id.clone())
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(viewport)
            .refine_style(&self.style)
    }
}
