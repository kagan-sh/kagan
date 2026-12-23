use gpui::{Entity, EventEmitter, Subscription};
use kg_domain::PluginId;
use kg_kit::component::input::InputState;
use kg_kit::component::input::TextareaState;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Drafts {
    pub(super) text: BTreeMap<String, Kept>,
    pub(super) secret: BTreeMap<String, Secret>,
    pub(super) fault: BTreeMap<String, Fault>,
    pub(super) lane: BTreeMap<String, Lane>,
}

pub(super) struct Fault {
    pub(super) message: String,
    pub(super) life: Option<u64>,
    pub(super) saved: Value,
}

pub(super) struct Lane {
    pub(super) next: u64,
    pub(super) plugin: PluginId,
    pub(super) key: String,
    pub(super) flight: Option<Save>,
    pub(super) queued: Option<Save>,
}

pub(super) struct Save {
    pub(super) request: u64,
    pub(super) life: Option<u64>,
    pub(super) baseline: Option<String>,
    pub(super) change: Change,
}

pub(in crate::kagan::settings) enum Change {
    Set(Value),
    Clear,
}

// A secret's field starts empty and empties after each save: it never holds a saved value.
pub(in crate::kagan::settings) struct Secret {
    pub(super) input: Entity<InputState>,
    pub(super) _enter: Subscription,
}

pub(super) struct Kept {
    pub(super) field: Entity<TextField>,
    pub(super) _watch: [Subscription; 2],
    pub(super) life: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FieldKind {
    Text,
    Multiline,
    Number,
}

#[derive(Clone)]
pub(super) enum FieldInput {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

pub(super) struct TextField {
    pub(super) input: FieldInput,
    pub(super) kind: FieldKind,
    pub(super) committed: String,
    pub(super) sent: Option<String>,
    pub(super) error: Option<String>,
    pub(super) request: Option<u64>,
    pub(super) plugin: PluginId,
    pub(super) key: String,
    pub(super) _save: Subscription,
}

pub(super) enum FieldEvent {
    Submit { value: Value, baseline: String },
    Revert,
}

impl EventEmitter<FieldEvent> for TextField {}
