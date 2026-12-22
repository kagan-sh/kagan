use std::collections::BTreeSet;
use std::path::Path;

use gpui::{AsyncApp, Entity};
use kg_domain::{IndexOp, OpError, OpResult, is_git_source};

use crate::index::{locations, read, save, shown};
use crate::{PluginHost, Result};

fn already(location: &str) -> OpError {
    OpError::Invalid(format!("index {} is already added", shown(location)))
}

pub(in crate::runtime::ops) async fn run(
    host: &Entity<PluginHost>,
    op: IndexOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let saved = host.read_with(cx, |host, _| locations(&host.indexes))?;
    if let IndexOp::Add { location } = &op {
        if saved.contains(location) {
            return Err(already(location));
        }
        let (location, saved) = (location.clone(), saved.clone());
        cx.update(|cx| crate::runtime::app_runtime(cx))
            .spawn_blocking(move || {
                if !is_git_source(&location) && !Path::new(&location).exists() {
                    return Err(OpError::Invalid(format!(
                        "{location} is not a folder, a file, or a git address"
                    )));
                }
                let (_keep, never) = async_channel::bounded::<()>(1);
                let (name, _) = read(&location, &never)?;
                for known in &saved {
                    if read(known, &never).is_ok_and(|(other, _)| other == name) {
                        return Err(OpError::Invalid(format!(
                            "index {} is already named {name}; two indexes cannot share a name",
                            shown(known)
                        )));
                    }
                }
                Ok(())
            })
            .await?;
    }
    host.update(cx, |host, cx| {
        let mut saved = locations(&host.indexes)?;
        match op {
            IndexOp::List => {}
            IndexOp::Add { location } if saved.contains(&location) => {
                return Err(already(&location));
            }
            IndexOp::Add { location } => saved.push(location),
            IndexOp::Remove { location } => {
                let at = saved
                    .iter()
                    .position(|known| *known == location || shown(known) == location)
                    .ok_or_else(|| {
                        OpError::NotFound(format!("index {} is not added", shown(&location)))
                    })?;
                saved.remove(at);
            }
        }
        if host.indexes.as_ref().ok().map(Vec::as_slice) != Some(saved.as_slice()) {
            save(&host.data_dir, &saved)?;
            host.indexes = Ok(saved.clone());
            cx.notify();
        }
        Ok(OpResult::Indexes(
            saved.iter().map(|known| shown(known)).collect(),
        ))
    })
}

pub(in crate::runtime::ops) async fn search(
    host: &Entity<PluginHost>,
    text: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let saved = host.read_with(cx, |host, _| locations(&host.indexes))?;
    let text = text.to_lowercase();
    let (listings, warnings) = cx
        .update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || {
            let (_keep, never) = async_channel::bounded::<()>(1);
            let mut names = BTreeSet::new();
            let mut listings = Vec::new();
            let mut warnings = Vec::new();
            for location in &saved {
                match read(location, &never) {
                    Ok((name, _)) if !names.insert(name.clone()) => warnings.push(format!(
                        "index {} is also named {name}; only the first is used",
                        shown(location)
                    )),
                    Ok((_, found)) => listings.extend(found.into_iter().filter(|listing| {
                        listing.name.to_lowercase().contains(&text)
                            || listing.description.to_lowercase().contains(&text)
                    })),
                    Err(error) => {
                        warnings.push(format!("could not read index {}: {error}", shown(location)));
                    }
                }
            }
            (listings, warnings)
        })
        .await;
    Ok(OpResult::Listings { listings, warnings })
}
