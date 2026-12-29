use std::path::{Path, PathBuf};

use gpui::{App, AppContext as _, Entity, Global};
use kg_domain::{Op, PreferenceOp, prefs};

use super::preset::{LayoutPreset, LayoutPresetError, MAX_LAYOUT_BYTES};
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

#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local layout preset read"
)]
pub(super) fn read_preset(path: &Path) -> Result<LayoutPreset, LayoutPresetError> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(LayoutPresetError::NotAFile);
    }
    if meta.len() > MAX_LAYOUT_BYTES {
        return Err(LayoutPresetError::TooBig);
    }
    let bytes = std::fs::read(path)?;
    if bytes.len() as u64 > MAX_LAYOUT_BYTES {
        return Err(LayoutPresetError::TooBig);
    }
    LayoutPreset::parse(&bytes)
}

#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local layout presets folder read"
)]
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
        match read_preset(&path) {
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

fn write(
    key: impl Into<String>,
    value: serde_json::Value,
    action: &mut Option<PersonAction>,
    cx: &mut App,
) {
    let op = Op::Preference(PreferenceOp::Set {
        key: key.into(),
        value,
    });
    if kg_core::asks_person(&op) {
        if let Some(action) = action.take() {
            crate::kagan::dispatch::logged_person_only(op, action, cx);
        }
    } else {
        crate::kagan::dispatch::logged(op, cx);
    }
}

pub(crate) fn apply(preset: &LayoutPreset, action: PersonAction, cx: &mut App) {
    let mut action = Some(action);
    write(
        super::key(prefs::LEFT_SIDEBAR),
        json!(preset.sidebar.default_open),
        &mut action,
        cx,
    );
    write(
        super::key(prefs::LEFT_WIDTH),
        json!(preset.sidebar.width),
        &mut action,
        cx,
    );
    write(
        super::key(prefs::RIGHT_WIDTH),
        json!(preset.drawer.width),
        &mut action,
        cx,
    );
    write(
        prefs::SIDEBAR_COMPACT_ROWS,
        json!(preset.sidebar.compact_rows),
        &mut action,
        cx,
    );
    write(
        prefs::DRAWER_DEFAULT_OPEN,
        json!(preset.drawer.default_open),
        &mut action,
        cx,
    );
    write(
        prefs::ACTIVITY_STRIP_VISIBLE,
        json!(preset.activity_strip.visible),
        &mut action,
        cx,
    );
    write(
        prefs::PLUGIN_STATUS,
        json!(preset.activity_strip.plugin_status),
        &mut action,
        cx,
    );
    write(
        prefs::DENSITY,
        json!(preset.density.preference()),
        &mut action,
        cx,
    );
}
