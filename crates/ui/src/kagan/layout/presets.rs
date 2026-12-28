#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use std::path::{Path, PathBuf};

use gpui::{App, AppContext as _, Entity, Global};
use kg_domain::{LayoutPreset, Op, PluginId, PreferenceOp, Slot, SlotChoice, prefs};
use serde_json::json;

use crate::HostClient;
use crate::kagan::PersonAction;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PresetEntry {
    pub(crate) id: String,
    pub(crate) preset: LayoutPreset,
}

impl PresetEntry {
    pub(crate) fn title(&self) -> String {
        self.preset.display_name(&self.id)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Catalog {
    pub(crate) presets: Vec<PresetEntry>,
    pub(crate) skipped: Vec<String>,
    pub(crate) selected: Option<String>,
}

pub(crate) struct LayoutState {
    catalog: Catalog,
    dir: Option<PathBuf>,
    compact_rows: bool,
    epoch: u64,
}

struct LayoutOwner(Entity<LayoutState>);
impl Global for LayoutOwner {}

fn read_presets(dir: Option<&Path>) -> (Vec<PresetEntry>, Vec<String>) {
    let mut presets = Vec::new();
    let mut skipped = Vec::new();
    let Some(dir) = dir else {
        return (presets, skipped);
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (presets, skipped);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|id| id.to_str()) else {
            continue;
        };
        if !kg_domain::valid_theme_id(id) {
            continue;
        }
        match LayoutPreset::read(&path) {
            Ok(preset) => presets.push(PresetEntry {
                id: id.to_owned(),
                preset,
            }),
            Err(error) => {
                kg_core::log::error(format_args!("layout preset {id} was skipped: {error}"));
                skipped.push(id.to_owned());
            }
        }
    }
    presets.sort_by(|a, b| a.id.cmp(&b.id));
    skipped.sort();
    (presets, skipped)
}

pub(crate) fn init(cx: &mut App) {
    if cx.try_global::<LayoutOwner>().is_some() {
        return;
    }
    let dir = HostClient::global(cx)
        .data_dir(cx)
        .map(|dir| dir.join("layouts"));
    let state = cx.new(|_| LayoutState {
        catalog: Catalog::default(),
        dir,
        compact_rows: false,
        epoch: 0,
    });
    cx.set_global(LayoutOwner(state.clone()));
    reload(state, cx);
}

fn reload(entity: Entity<LayoutState>, cx: &mut App) {
    let epoch = entity.update(cx, |state, _| {
        state.epoch = state.epoch.wrapping_add(1);
        state.epoch
    });
    let dir = entity.read(cx).dir.clone();
    cx.spawn(async move |cx| {
        let (presets, skipped) = cx
            .background_spawn(async move { read_presets(dir.as_deref()) })
            .await;
        entity.update(cx, |state, cx| {
            if state.epoch != epoch {
                return;
            }
            let selected = state
                .catalog
                .selected
                .clone()
                .filter(|id| presets.iter().any(|entry| &entry.id == id));
            if state.catalog.presets == presets
                && state.catalog.skipped == skipped
                && state.catalog.selected == selected
            {
                return;
            }
            state.catalog = Catalog {
                presets,
                skipped,
                selected,
            };
            cx.notify();
        });
    })
    .detach();
}

pub(crate) fn entity(cx: &mut App) -> Entity<LayoutState> {
    init(cx);
    cx.global::<LayoutOwner>().0.clone()
}

fn owner(cx: &App) -> Option<Entity<LayoutState>> {
    cx.try_global::<LayoutOwner>().map(|owner| owner.0.clone())
}

pub(crate) fn refresh(cx: &mut App) {
    if cx.try_global::<LayoutOwner>().is_none() {
        init(cx);
        return;
    }
    if let Some(entity) = owner(cx) {
        reload(entity, cx);
    }
}

pub(crate) fn catalog(cx: &App) -> Catalog {
    owner(cx).map_or_else(Catalog::default, |entity| entity.read(cx).catalog.clone())
}

pub(crate) fn select(id: Option<String>, cx: &mut App) {
    let Some(entity) = owner(cx) else {
        return;
    };
    entity.update(cx, |state, cx| {
        if state.catalog.selected != id {
            state.catalog.selected = id;
            cx.notify();
        }
    });
}

pub(crate) fn set_compact_rows(value: bool, cx: &mut App) {
    let Some(entity) = owner(cx) else {
        return;
    };
    entity.update(cx, |state, cx| {
        if state.compact_rows != value {
            state.compact_rows = value;
            cx.notify();
        }
    });
}

pub(crate) fn compact_rows(cx: &App) -> bool {
    owner(cx).is_some_and(|entity| entity.read(cx).compact_rows)
}

pub(crate) fn thread_row_height(cx: &App) -> f32 {
    let normal = crate::theme::row_height(cx);
    if compact_rows(cx) {
        crate::theme::control_height(cx).min(normal)
    } else {
        normal
    }
}

fn write(key: impl Into<String>, value: serde_json::Value, action: &PersonAction, cx: &mut App) {
    let op = Op::Preference(PreferenceOp::Set {
        key: key.into(),
        value,
    });
    if kg_core::asks_person(&op) {
        crate::kagan::dispatch::logged_person_only(op, action, cx);
    } else {
        crate::kagan::dispatch::logged(op, cx);
    }
}

fn slot_offered(cx: &App, slot: Slot, plugin: &PluginId) -> bool {
    kg_plugins::contributions(cx).is_ok_and(|list| {
        list.iter()
            .any(|(id, ui)| id == plugin && ui.replacement(slot).is_some())
    })
}

pub(crate) fn apply(preset: &LayoutPreset, action: &PersonAction, cx: &mut App) {
    write(
        super::key(prefs::LEFT_SIDEBAR),
        json!(preset.sidebar.default_open),
        action,
        cx,
    );
    write(
        super::key(prefs::LEFT_WIDTH),
        json!(preset.sidebar.width),
        action,
        cx,
    );
    write(
        super::key(prefs::RIGHT_WIDTH),
        json!(preset.drawer.width),
        action,
        cx,
    );
    write(
        prefs::SIDEBAR_COMPACT_ROWS,
        json!(preset.sidebar.compact_rows),
        action,
        cx,
    );
    write(
        prefs::DRAWER_DEFAULT_OPEN,
        json!(preset.drawer.default_open),
        action,
        cx,
    );
    write(
        prefs::ACTIVITY_STRIP_VISIBLE,
        json!(preset.activity_strip.visible),
        action,
        cx,
    );
    write(
        prefs::PLUGIN_STATUS,
        json!(preset.activity_strip.plugin_status),
        action,
        cx,
    );
    write(
        prefs::DENSITY,
        json!(preset.density.preference()),
        action,
        cx,
    );
    let slots: Vec<(Slot, SlotChoice)> = Slot::ALL
        .into_iter()
        .map(|slot| {
            (
                slot,
                preset.slot_choice(slot, |id| slot_offered(cx, slot, id)),
            )
        })
        .collect();
    for (slot, choice) in slots {
        write(slot.preference(), json!(choice.to_string()), action, cx);
    }
}
