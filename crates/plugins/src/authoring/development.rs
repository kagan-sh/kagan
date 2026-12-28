use std::fmt::Write as _;
use std::io::{Read as _, Seek as _};
use std::path::{Path, PathBuf};

use kg_domain::{OpError, OpResult};

use crate::{Result, discover};

fn folder_error(path: &Path, error: std::io::Error) -> OpError {
    match error.kind() {
        std::io::ErrorKind::InvalidFilename => {
            OpError::Invalid("the plugin name is too long".into())
        }
        std::io::ErrorKind::AlreadyExists => OpError::Invalid(format!(
            "{} already exists; pick another name or folder",
            path.display()
        )),
        _ => error.into(),
    }
}

pub(crate) fn new(name: &str, dir: Option<PathBuf>) -> Result<OpResult> {
    if name.is_empty()
        || !name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
    {
        return Err(OpError::Invalid(
            "plugin name must be lowercase and hyphenated".into(),
        ));
    }
    let root = dir.unwrap_or_else(|| PathBuf::from(name));
    if let Some(parent) = root.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|error| folder_error(parent, error))?;
    }
    std::fs::create_dir(&root).map_err(|error| folder_error(&root, error))?;
    let manifest = include_str!("../../assets/starter/kagan.json")
        .replace("__NAME__", name)
        .replace("__VERSION__", env!("CARGO_PKG_VERSION"));
    std::fs::write(root.join("kagan.json"), manifest)?;
    std::fs::write(
        root.join("main.js"),
        include_str!("../../assets/starter/main.js"),
    )?;
    std::fs::write(
        root.join("jsconfig.json"),
        include_str!("../../assets/starter/jsconfig.json"),
    )?;
    std::fs::create_dir(root.join("ui"))?;
    std::fs::write(
        root.join("ui/index.html"),
        include_str!("../../assets/starter/ui/index.html"),
    )?;
    std::fs::write(
        root.join("ui/app.js"),
        include_str!("../../assets/starter/ui/app.js"),
    )?;
    std::fs::write(
        root.join("README.md"),
        include_str!("../../assets/starter/README.md").replace("__NAME__", name),
    )?;
    let mut files = types(&root)?;
    files.extend([
        root.join("kagan.json"),
        root.join("main.js"),
        root.join("jsconfig.json"),
        root.join("README.md"),
        root.join("ui/index.html"),
        root.join("ui/app.js"),
    ]);
    Ok(OpResult::Files(files))
}

/// Writes the `kagan/*` declarations a plugin type-checks against.
pub(crate) fn types(root: &Path) -> Result<Vec<PathBuf>> {
    if !root.is_dir() {
        return Err(OpError::Invalid(format!(
            "{} is not a folder",
            root.display()
        )));
    }
    let mut files = Vec::new();
    let mut declarations = String::new();
    for module in super::type_modules(root) {
        let body = module
            .declared()
            .ok_or_else(|| OpError::Failed(format!("{} has no declarations", module.name())))?;
        write!(
            declarations,
            "declare module {:?} {{\n{body}\n}}\n",
            module.name()
        )
        .map_err(|error| OpError::Failed(error.to_string()))?;
    }
    declarations.push_str(include_str!("../../assets/standard.d.ts"));
    let path = root.join("kagan.d.ts");
    std::fs::write(&path, declarations)?;
    files.push(path);
    let page = root.join("kagan-page.d.ts");
    std::fs::write(&page, include_str!("../../assets/page.d.ts"))?;
    files.push(page);
    Ok(files)
}

/// Checks a plugin's manifest and pages and returns the problems that do not stop it from loading.
pub(crate) fn check(root: &Path, data_dir: &Path) -> Result<Vec<String>> {
    let discovered = discover(root, data_dir)?;
    let mut warnings = Vec::new();
    for panel in &discovered.manifest.ui.panels {
        let Some(web) = panel.web.as_deref() else {
            continue;
        };
        let html = crate::page::read_plugin_file(root, web).unwrap_or_default();
        let html = String::from_utf8_lossy(&html).to_ascii_lowercase();
        if html.contains("<iframe") {
            warnings.push(format!(
                "{web} contains an <iframe>; kagan's page policy blocks frames"
            ));
        }
        if html.contains("<form") {
            warnings.push(format!(
                "{web} contains a <form>; kagan's page policy blocks forms"
            ));
        }
    }
    Ok(warnings)
}

pub(crate) fn logs(path: &Path, after: u64) -> Result<OpResult> {
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(OpResult::Logs {
                text: String::new(),
                after: 0,
                reset: after != 0,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let reset = after > file.metadata()?.len();
    let after = if reset { 0 } else { after };
    file.seek(std::io::SeekFrom::Start(after))?;
    let mut bytes = Vec::new();
    file.take(crate::log::LIMIT).read_to_end(&mut bytes)?;
    let length = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |ix| ix + 1);
    let text = String::from_utf8(bytes[..length].to_owned())
        .map_err(|error| OpError::Failed(error.to_string()))?;
    Ok(OpResult::Logs {
        text,
        after: after + u64::try_from(length).map_err(|error| OpError::Failed(error.to_string()))?,
        reset,
    })
}
