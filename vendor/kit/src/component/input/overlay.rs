use std::collections::HashMap;

use gpui::{AnyElement, App, Entity, EntityId, Global, IntoElement, WeakEntity, Window};
use ropey::Rope;

use super::InputModeKind;
use super::search::SearchPanel;
use crate::base::input::InputBaseState;

struct InputOverlayRegistry<M: InputModeKind> {
    hosts: HashMap<EntityId, (WeakEntity<InputBaseState<M>>, InputOverlayHost<M>)>,
}

impl<M: InputModeKind> Default for InputOverlayRegistry<M> {
    fn default() -> Self {
        Self {
            hosts: HashMap::default(),
        }
    }
}

impl<M: InputModeKind> Global for InputOverlayRegistry<M> {}

struct InputOverlayHost<M: InputModeKind> {
    search: Entity<SearchPanel<M>>,
    search_signature: SearchSignature,
}

/// Identifies one version of the search session, as the search panel shows it.
///
/// Everything the panel renders from is here, so an unchanged frame compares
/// equal and rebuilds nothing. `activation_revision` is what separates "the
/// session is open" from "the user just asked for search again": re-invoking an
/// open session leaves every other field alone, and without the revision the
/// second request would compare equal and be dropped.
#[derive(PartialEq, Eq, Default)]
struct SearchSignature {
    open: bool,
    replace_mode: bool,
    query: String,
    anchor_offset: Option<usize>,
    activation_revision: u64,
}

#[derive(Default)]
pub(super) struct InputOverlays {
    pub search: Option<AnyElement>,
    pub floating: Vec<AnyElement>,
}

impl InputOverlays {}

impl<M: InputModeKind> InputOverlayHost<M> {
    fn new(state: Entity<InputBaseState<M>>, window: &mut Window, cx: &mut App) -> Self {
        Self {
            search: SearchPanel::new(state, window, cx),
            search_signature: SearchSignature::default(),
        }
    }

    fn sync(
        &mut self,
        state: &Entity<InputBaseState<M>>,
        window: &mut Window,
        cx: &mut App,
    ) -> InputOverlays {
        let (search_open, replace_mode, activation_revision, search_session) = {
            let state = state.read(cx);
            let search = state.search_session();
            (
                search.open,
                search.replace_mode,
                state.search_activation_revision(),
                search.clone(),
            )
        };

        let panel_replace_mode = self.search.read(cx).replace_mode();
        self.search
            .update(cx, |panel, _| panel.sync_session(&search_session));

        let search_signature = SearchSignature {
            open: search_open,
            replace_mode,
            query: search_session.query.clone(),
            anchor_offset: search_session.anchor_offset,
            activation_revision,
        };
        if search_signature != self.search_signature {
            // The panel writes query and replacement-mode changes back into the
            // session. Re-showing it for that echo would select the query or steal
            // focus from replacement, so preserve changes the panel already holds.
            // External mode changes still move focus out of a hidden replace field.
            //
            // `anchor_offset` stays out of this comparison. A changed query records
            // the viewport there in the same write the panel just made, and treating
            // that as a new session selects the field, so the next character
            // replaces the one just typed.
            let was = &self.search_signature;
            let query_echo = search_open
                && was.open
                && (was.replace_mode == search_signature.replace_mode
                    || panel_replace_mode == search_signature.replace_mode)
                && was.activation_revision == search_signature.activation_revision
                && self.search.read(cx).query(cx) == search_session.query;
            self.search_signature = search_signature;
            if !query_echo {
                self.search.update(cx, |panel, cx| {
                    if search_open {
                        let selected = Rope::from(search_session.query.clone());
                        let visible = search_session.anchor_offset.map(|offset| offset..offset);
                        panel.show_with_focus(
                            &selected,
                            replace_mode,
                            visible,
                            !cfg!(test),
                            window,
                            cx,
                        );
                    } else {
                        panel.hide_with_focus(!cfg!(test), window, cx);
                    }
                });
            }
        }

        let search = search_open.then(|| self.search.clone().into_any_element());
        InputOverlays {
            search,
            floating: Vec::new(),
        }
    }
}

pub(super) fn render_overlays<M: InputModeKind>(
    state: &Entity<InputBaseState<M>>,
    window: &mut Window,
    cx: &mut App,
) -> InputOverlays {
    let has_overlay = state.read(cx).search_session().open;
    if !has_overlay {
        if cx.has_global::<InputOverlayRegistry<M>>() {
            let registry = cx.global_mut::<InputOverlayRegistry<M>>();
            registry.hosts.remove(&state.entity_id());
            registry
                .hosts
                .retain(|_, (owner, _)| owner.upgrade().is_some());
        }
        return InputOverlays::default();
    }

    if !cx.has_global::<InputOverlayRegistry<M>>() {
        cx.set_global(InputOverlayRegistry::<M>::default());
    }

    let id = state.entity_id();
    let mut host = cx
        .global_mut::<InputOverlayRegistry<M>>()
        .hosts
        .remove(&id)
        .map(|(_, host)| host)
        .unwrap_or_else(|| InputOverlayHost::new(state.clone(), window, cx));
    let overlays = host.sync(state, window, cx);
    cx.global_mut::<InputOverlayRegistry<M>>()
        .hosts
        .insert(id, (state.downgrade(), host));
    overlays
}

/// The search panel of this input, while it is open in replace mode.
pub(super) fn replace_panel<M: InputModeKind>(
    state: &Entity<InputBaseState<M>>,
    cx: &App,
) -> Option<Entity<SearchPanel<M>>> {
    let session = state.read(cx).search_session();
    if !session.open || !session.replace_mode {
        return None;
    }
    let registry = cx.try_global::<InputOverlayRegistry<M>>()?;
    let (_, host) = registry.hosts.get(&state.entity_id())?;
    Some(host.search.clone())
}
