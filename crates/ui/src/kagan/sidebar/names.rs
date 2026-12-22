use kg_domain::{Project, ProjectId};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Component;

// When no suffix tells same-named projects apart, the group gets none.
pub(in crate::kagan) fn parent_suffixes(projects: &[Project]) -> BTreeMap<ProjectId, String> {
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, project) in projects.iter().enumerate() {
        groups.entry(project.name.as_str()).or_default().push(index);
    }
    let mut suffixes = BTreeMap::new();
    for indexes in groups.values() {
        if indexes.len() < 2 {
            continue;
        }
        let parents: Vec<Vec<String>> = indexes
            .iter()
            .map(|index| parent_parts(&projects[*index].path))
            .collect();
        let longest = parents.iter().map(Vec::len).max().unwrap_or(0);
        let Some(length) = (1..=longest).find(|length| {
            let mut seen = BTreeSet::new();
            parents.iter().all(|parts| {
                let suffix = suffix_of(parts, *length);
                !suffix.is_empty() && seen.insert(suffix)
            })
        }) else {
            continue;
        };
        for (index, parts) in indexes.iter().zip(parents) {
            suffixes.insert(projects[*index].id.clone(), suffix_of(&parts, length));
        }
    }
    suffixes
}

pub(in crate::kagan) fn project_name(
    projects: &[Project],
    suffixes: &BTreeMap<ProjectId, String>,
    id: &ProjectId,
) -> String {
    let Some(project) = projects.iter().find(|project| &project.id == id) else {
        return id.0.clone();
    };
    match suffixes.get(id) {
        Some(suffix) => format!("{} · {suffix}", project.name),
        None => project.name.clone(),
    }
}

pub(super) fn parent_parts(path: &std::path::Path) -> Vec<String> {
    let mut parts: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => None,
        })
        .collect();
    parts.pop();
    parts
}

pub(super) fn suffix_of(parts: &[String], length: usize) -> String {
    if length == 0 || parts.len() < length {
        return String::new();
    }
    parts[parts.len() - length..].join("/")
}
