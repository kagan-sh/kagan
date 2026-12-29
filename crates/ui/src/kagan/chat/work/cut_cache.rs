use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use gpui::SharedString;

pub(super) struct CutKey {
    pub(super) title: String,
    pub(super) label: Option<String>,
    pub(super) badge: Option<String>,
    pub(super) state: Option<&'static str>,
    pub(super) meta: Option<String>,
    pub(super) dims: (bool, [u32; 6]),
    pub(super) family: SharedString,
    pub(super) ui_family: SharedString,
}

pub(super) struct CutProbe<'a> {
    pub(super) title: &'a str,
    pub(super) label: Option<&'a str>,
    pub(super) badge: Option<&'a str>,
    pub(super) state: Option<&'static str>,
    pub(super) meta: Option<&'a str>,
    pub(super) dims: (bool, [u32; 6]),
    pub(super) family: &'a str,
    pub(super) ui_family: &'a str,
}

impl CutProbe<'_> {
    pub(super) fn hash(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.title.hash(&mut hasher);
        self.label.hash(&mut hasher);
        self.badge.hash(&mut hasher);
        self.state.hash(&mut hasher);
        self.meta.hash(&mut hasher);
        self.dims.hash(&mut hasher);
        self.family.hash(&mut hasher);
        self.ui_family.hash(&mut hasher);
        hasher.finish()
    }
}

impl CutKey {
    fn matches(&self, probe: &CutProbe<'_>) -> bool {
        self.title == probe.title
            && self.label.as_deref() == probe.label
            && self.badge.as_deref() == probe.badge
            && self.state == probe.state
            && self.meta.as_deref() == probe.meta
            && self.dims == probe.dims
            && self.family.as_ref() == probe.family
            && self.ui_family.as_ref() == probe.ui_family
    }
}

const CUT_CACHE_CAP: usize = 256;

struct CutCache {
    entries: HashMap<u64, (CutKey, String)>,
    order: VecDeque<u64>,
}

impl CutCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, hash: u64, probe: &CutProbe<'_>) -> Option<String> {
        let hit = self
            .entries
            .get(&hash)
            .filter(|(key, _)| key.matches(probe))
            .map(|(_, shown)| shown.clone())?;
        self.touch(hash);
        Some(hit)
    }

    fn touch(&mut self, hash: u64) {
        if let Some(at) = self.order.iter().position(|key| *key == hash) {
            self.order.remove(at);
        }
        self.order.push_back(hash);
    }

    fn insert(&mut self, hash: u64, key: CutKey, shown: String) {
        if self.entries.len() >= CUT_CACHE_CAP && !self.entries.contains_key(&hash) {
            while let Some(oldest) = self.order.pop_front() {
                if self.entries.remove(&oldest).is_some() {
                    break;
                }
            }
        }
        self.entries.insert(hash, (key, shown));
        self.touch(hash);
    }
}

thread_local! {
    static CUT_CACHE: RefCell<CutCache> = RefCell::new(CutCache::new());
}

pub(super) fn get(hash: u64, probe: &CutProbe<'_>) -> Option<String> {
    CUT_CACHE.with(|cache| cache.borrow_mut().get(hash, probe))
}

pub(super) fn insert(hash: u64, key: CutKey, shown: String) {
    CUT_CACHE.with(|cache| cache.borrow_mut().insert(hash, key, shown));
}
