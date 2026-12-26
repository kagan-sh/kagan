pub(crate) mod command;
pub(crate) mod contributions;
pub(crate) mod development;
pub(crate) mod discover;
pub(crate) mod icon;
pub(crate) mod manifest;
pub(crate) mod script;
pub(crate) mod share;

use std::path::Path;

use crate::module::HostModule;

pub(crate) fn gated_modules(root: &Path) -> Vec<(crate::runtime::modules::Gate, HostModule)> {
    let jobs = crate::jobs::Jobs::new();
    crate::runtime::modules::modules(
        &kg_domain::PluginId("dev.kagan.types".into()),
        crate::runtime::modules::Values {
            settings: std::sync::Arc::default(),
            secrets: crate::secret::Store::new(None, root.to_path_buf()),
            status: None,
            generation: 0,
        },
        &jobs,
        None,
        root,
    )
}

pub(crate) fn type_modules(root: &Path) -> Vec<HostModule> {
    gated_modules(root)
        .into_iter()
        .map(|(_, module)| module)
        .collect()
}
