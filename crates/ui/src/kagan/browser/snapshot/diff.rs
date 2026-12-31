use std::collections::{BTreeMap, BTreeSet};

use kg_domain::{BrowserControl, BrowserSnapshot};

pub(crate) const DIFF_MAX: usize = 4 * 1024;

fn same_control(previous: &BrowserControl, current: &BrowserControl) -> bool {
    previous.role == current.role
        && previous.name == current.name
        && previous.context == current.context
        && previous.value == current.value
        && previous.focused == current.focused
        && previous.disabled == current.disabled
        && previous.checked == current.checked
}

fn describe(control: &BrowserControl) -> String {
    match &control.value {
        Some(value) => format!("{} {:?} value={value:?}", control.role, control.name),
        None => format!("{} {:?}", control.role, control.name),
    }
}

fn candidate(previous: &BrowserSnapshot, current: &BrowserSnapshot) -> BrowserSnapshot {
    let old: BTreeMap<u32, &BrowserControl> = previous
        .controls
        .iter()
        .map(|control| (control.ref_id, control))
        .collect();
    let mut seen = BTreeSet::new();
    let mut unchanged = 0usize;
    let mut kept: BTreeMap<u32, BrowserControl> = BTreeMap::new();
    let mut markers: BTreeMap<u32, String> = BTreeMap::new();
    for control in &current.controls {
        seen.insert(control.ref_id);
        match old.get(&control.ref_id) {
            Some(prior) if same_control(prior, control) => unchanged += 1,
            Some(_) => {
                kept.insert(control.ref_id, control.clone());
                markers.insert(
                    control.ref_id,
                    format!("~ [{}] {}", control.ref_id, describe(control)),
                );
            }
            None => {
                kept.insert(control.ref_id, control.clone());
                markers.insert(
                    control.ref_id,
                    format!("+ [{}] {}", control.ref_id, describe(control)),
                );
            }
        }
    }
    for prior in &previous.controls {
        if !seen.contains(&prior.ref_id) {
            markers.insert(
                prior.ref_id,
                format!("- [{}] {}", prior.ref_id, describe(prior)),
            );
        }
    }
    let mut lines = Vec::new();
    if unchanged > 0 {
        lines.push(format!("... {unchanged} unchanged controls"));
    }
    lines.extend(markers.into_values());
    if current.text == previous.text {
        if !current.text.is_empty() {
            lines.push("... text unchanged".into());
        }
    } else if !current.text.is_empty() {
        lines.push(current.text.clone());
    }
    if lines.is_empty() {
        lines.push("... no changes".into());
    }
    BrowserSnapshot {
        url: current.url.clone(),
        title: current.title.clone(),
        controls: kept.into_values().collect(),
        text: lines.join("\n"),
        truncated: current.truncated,
    }
}

pub(crate) fn incremental(
    previous: Option<&BrowserSnapshot>,
    current: &BrowserSnapshot,
) -> BrowserSnapshot {
    let Some(previous) = previous else {
        return current.clone();
    };
    if previous.url != current.url {
        return current.clone();
    }
    let candidate = candidate(previous, current);
    let diff_size = serde_json::to_vec(&candidate).map_or(usize::MAX, |bytes| bytes.len());
    let full_size = serde_json::to_vec(current).map_or(0, |bytes| bytes.len());
    if diff_size > DIFF_MAX || diff_size >= full_size {
        return current.clone();
    }
    candidate
}
