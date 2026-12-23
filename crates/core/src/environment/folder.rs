use std::path::{Path, PathBuf};

use kg_domain::Environment;

use crate::host::database::{Database, Result};

pub(super) async fn reserve_path(
    database: &Database,
    mut environment: Environment,
) -> Result<Environment> {
    database
        .call(move |store| {
            let mut occupied = Vec::new();
            for project in store.projects()? {
                occupied.extend(
                    store
                        .environments(&project.id)?
                        .into_iter()
                        .map(|env| env.path),
                );
            }
            environment.path = available_path(&environment.path, &occupied);
            store.put_environment(&environment)?;
            Ok(environment)
        })
        .await
}

pub(super) fn slug(value: &str, fallback: &str) -> String {
    let slug: String = value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(80)
        .collect();
    let slug = slug.trim_matches('-');
    let reserved = matches!(slug, "con" | "prn" | "aux" | "nul")
        || (slug.len() == 4
            && (slug.starts_with("com") || slug.starts_with("lpt"))
            && slug.ends_with(|c: char| ('1'..='9').contains(&c)));
    if slug.is_empty() || reserved {
        fallback.to_owned()
    } else {
        slug.to_owned()
    }
}

pub(super) fn available_path(path: &Path, occupied: &[PathBuf]) -> PathBuf {
    let mut candidate = path.to_path_buf();
    let mut suffix = 2;
    while candidate.exists() || occupied.contains(&candidate) {
        candidate = path.with_file_name(format!(
            "{}-{suffix}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        suffix += 1;
    }
    candidate
}
