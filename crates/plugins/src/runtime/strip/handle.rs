use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::runtime::changes::notify_strip_changed;
use crate::runtime::ui_host::UiCx;
use kg_domain::PluginId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    #[default]
    Quiet,
    Busy,
    Needs,
    Failed,
}

impl StatusTone {
    #[must_use]
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "quiet" => Some(Self::Quiet),
            "busy" => Some(Self::Busy),
            "needs" => Some(Self::Needs),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusItem {
    pub id: PluginId,
    pub title: String,
    pub text: String,
    pub tone: StatusTone,
    pub tooltip: Option<String>,
    pub command: Option<String>,
    pub icon: Option<String>,
}

#[derive(Clone)]
pub struct PluginStrip {
    shared: Arc<Mutex<StripState>>,
}

pub struct StripState {
    items: BTreeMap<PluginId, StatusItem>,
}

impl std::fmt::Debug for PluginStrip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginStrip").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for StripState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripState").finish_non_exhaustive()
    }
}

pub struct StripRead<'a> {
    guard: MutexGuard<'a, StripState>,
}

impl std::fmt::Debug for StripRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripRead").finish_non_exhaustive()
    }
}

impl Deref for StripRead<'_> {
    type Target = StripState;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

fn registry() -> &'static Mutex<Option<PluginStrip>> {
    static CURRENT: OnceLock<Mutex<Option<PluginStrip>>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(None))
}

impl PluginStrip {
    pub(crate) fn init() {
        let strip = Self {
            shared: Arc::new(Mutex::new(StripState {
                items: BTreeMap::new(),
            })),
        };
        *kg_process::lock(registry()) = Some(strip);
    }

    #[must_use]
    pub fn global<C: ?Sized>(_cx: &C) -> Option<Self> {
        kg_process::lock(registry()).clone()
    }

    pub fn read<C: ?Sized>(&self, _cx: &C) -> StripRead<'_> {
        StripRead {
            guard: kg_process::lock(&self.shared),
        }
    }

    pub fn update<C: ?Sized, R>(
        &self,
        _cx: &C,
        update: impl FnOnce(&mut StripState, &mut UiCx) -> R,
    ) -> R {
        let mut state = kg_process::lock(&self.shared);
        let mut cx = crate::runtime::ui_host::UiCx::new();
        update(&mut state, &mut cx)
    }

    pub(crate) fn clear_id(&self, id: &PluginId) {
        self.update(&(), |strip, _| strip.clear(id, None));
    }
}

impl StripState {
    pub fn items(&self) -> impl Iterator<Item = &StatusItem> {
        self.items.values()
    }

    pub(crate) fn set(&mut self, item: StatusItem, cx: Option<&mut UiCx>) {
        if self.items.get(&item.id) == Some(&item) {
            return;
        }
        self.items.insert(item.id.clone(), item);
        notify_strip_changed();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    pub(crate) fn clear(&mut self, id: &PluginId, cx: Option<&mut UiCx>) {
        if self.items.remove(id).is_some() {
            notify_strip_changed();
            if let Some(cx) = cx {
                cx.notify();
            }
        }
    }
}
