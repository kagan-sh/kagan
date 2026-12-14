use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui_kit::AsyncApp;
use kg_domain::{OpError, OpResult, SAVED_ICON_MAX_BYTES, SavedProgram, saved_name, split_program};

use crate::Requester;
use crate::host::database::{Database, Result};
use crate::workspace::missing;

// Each change is one database call, so a name is never taken twice and a rename is all or nothing.

pub(crate) async fn save(
    database: Database,
    name: String,
    line: String,
    acp: bool,
    icon: Option<PathBuf>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let name = saved_name(&name).map_err(OpError::Invalid)?;
    let trimmed = line.trim().to_owned();
    split_program(&trimmed).map_err(|error| OpError::Invalid(error.to_string()))?;
    let icon = match icon {
        Some(path) => {
            let validated = cx
                .background_executor()
                .spawn(async move { validate_icon(&path) })
                .await;
            Some(validated?)
        }
        None => None,
    };
    let program = SavedProgram {
        name,
        line: trimmed,
        pinned: false,
        acp,
        icon,
    };
    database
        .call(move |store| store.upsert_saved_program(&program))
        .await?;
    Ok(OpResult::Done)
}

enum Renamed {
    Missing(String),
    Taken,
    Done,
}

pub(crate) async fn rename(database: Database, name: String, to: String) -> Result<OpResult> {
    let to = saved_name(&to).map_err(OpError::Invalid)?;
    let from = name.trim().to_owned();
    let target = to.clone();
    // The same name in another case is this program, so renaming to it only changes the case.
    let outcome = database
        .call(move |store| {
            if store.saved_program(&from)?.is_none() {
                return Ok(Renamed::Missing(from));
            }
            if !target.eq_ignore_ascii_case(&from) && store.saved_program(&target)?.is_some() {
                return Ok(Renamed::Taken);
            }
            store.rename_saved_program(&from, &target)?;
            Ok(Renamed::Done)
        })
        .await?;
    match outcome {
        Renamed::Missing(from) => Err(missing("saved program", &from)),
        Renamed::Taken => Err(OpError::Invalid(format!(
            "a saved program named {to} already exists"
        ))),
        Renamed::Done => Ok(OpResult::Done),
    }
}

// A name that is not saved is refused before anyone is asked; the person approves the delete in the app.
pub(crate) async fn remove(
    database: Database,
    requester: Option<Requester>,
    name: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let name = name.trim().to_owned();
    let lookup = name.clone();
    if database
        .call(move |store| store.saved_program(&lookup))
        .await?
        .is_none()
    {
        return Err(missing("saved program", &name));
    }
    crate::workspace::approve(
        None,
        requester,
        format!("Delete the saved program “{name}”?"),
        "Delete",
        cx,
    )
    .await?;
    database
        .call(move |store| store.delete_saved_program(&name))
        .await?;
    Ok(OpResult::Done)
}

pub(crate) async fn pin(database: Database, name: String, pinned: bool) -> Result<OpResult> {
    let name = name.trim().to_owned();
    database
        .call(move |store| store.set_saved_program_pinned(&name, pinned))
        .await?;
    Ok(OpResult::Done)
}

pub(crate) fn validate_icon(path: &Path) -> Result<PathBuf> {
    read_validated_icon(path).map(|(canonical, _)| canonical)
}

pub(crate) fn read_validated_icon(path: &Path) -> Result<(PathBuf, Vec<u8>)> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(OpError::Invalid("icon path must be absolute".into()));
    }
    let canonical =
        dunce::canonicalize(path).map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    if !canonical.is_file() {
        return Err(OpError::Invalid("icon file is missing".into()));
    }
    if !canonical
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return Err(OpError::Invalid("icon must be an .svg file".into()));
    }
    read_icon_bytes(&canonical).map(|bytes| (canonical, bytes))
}

fn read_icon_bytes(canonical: &Path) -> Result<Vec<u8>> {
    let file = std::fs::File::open(canonical)
        .map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    let mut take = file.take((SAVED_ICON_MAX_BYTES + 1) as u64);
    let mut bytes = Vec::new();
    take.read_to_end(&mut bytes)
        .map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    if bytes.is_empty() {
        return Err(OpError::Invalid("icon file is empty".into()));
    }
    if bytes.len() > SAVED_ICON_MAX_BYTES {
        return Err(OpError::Invalid("icon is larger than 64 KiB".into()));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| OpError::Invalid("icon is not valid SVG".into()))?;
    check_svg(text)?;
    Ok(bytes)
}

const SVG_ELEMENT_MAX: usize = 5000;
const SVG_USE_MAX: usize = 200;
const SVG_USE_DEPTH_MAX: usize = 16;

fn check_svg(text: &str) -> Result<()> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err(OpError::Invalid("icon is not safe SVG".into()));
    }
    let document = roxmltree::Document::parse(text)
        .map_err(|_| OpError::Invalid("icon is not valid SVG".into()))?;
    if !document
        .root_element()
        .tag_name()
        .name()
        .eq_ignore_ascii_case("svg")
    {
        return Err(OpError::Invalid("icon is not valid SVG".into()));
    }
    let mut elements = 0;
    let mut uses = 0;
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        elements += 1;
        if elements > SVG_ELEMENT_MAX {
            return Err(OpError::Invalid("icon is not safe SVG".into()));
        }
        let name = node.tag_name().name().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "script" | "foreignobject" | "image" | "feimage"
        ) {
            return Err(OpError::Invalid("icon is not safe SVG".into()));
        }
        if name == "use" {
            uses += 1;
            if uses > SVG_USE_MAX {
                return Err(OpError::Invalid("icon is not safe SVG".into()));
            }
        }
        if name == "style" {
            let raw: String = node.children().filter_map(|child| child.text()).collect();
            let style = css_text(&raw)?;
            if style.to_ascii_lowercase().contains("@import") {
                return Err(OpError::Invalid("icon is not safe SVG".into()));
            }
            check_urls(&style)?;
        }
        for attribute in node.attributes() {
            check_attribute(attribute)?;
        }
    }
    check_use_depth(&document)
}

fn css_text(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("*/") else {
            return Err(OpError::Invalid("icon is not safe SVG".into()));
        };
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if out.contains('\\') {
        return Err(OpError::Invalid("icon is not safe SVG".into()));
    }
    Ok(out)
}

fn check_use_depth(document: &roxmltree::Document<'_>) -> Result<()> {
    use std::collections::HashMap;
    let mut ids: HashMap<&str, roxmltree::Node<'_, '_>> = HashMap::new();
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        if let Some(id) = node.attributes().find(|attribute| attribute.name() == "id") {
            ids.insert(id.value(), node);
        }
    }
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        if !node.tag_name().name().eq_ignore_ascii_case("use") {
            continue;
        }
        let mut target = node
            .attributes()
            .find(|attribute| attribute.name() == "href")
            .map(|attribute| attribute.value());
        let mut depth = 0;
        while let Some(fragment) = target.and_then(|href| href.strip_prefix('#')) {
            depth += 1;
            if depth > SVG_USE_DEPTH_MAX {
                return Err(OpError::Invalid("icon is not safe SVG".into()));
            }
            target = ids.get(fragment).and_then(|next| {
                next.tag_name()
                    .name()
                    .eq_ignore_ascii_case("use")
                    .then(|| {
                        next.attributes()
                            .find(|attribute| attribute.name() == "href")
                            .map(|attribute| attribute.value())
                    })
                    .flatten()
            });
        }
    }
    Ok(())
}

fn check_attribute(attribute: roxmltree::Attribute<'_, '_>) -> Result<()> {
    let name = attribute.name().to_ascii_lowercase();
    if name.starts_with("on") {
        return Err(OpError::Invalid("icon is not safe SVG".into()));
    }
    let value = css_text(attribute.value())?;
    if name == "href" && !value.trim_start().starts_with('#') {
        return Err(OpError::Invalid("icon is not safe SVG".into()));
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("javascript:") || lower.contains("data:text/html") {
        return Err(OpError::Invalid("icon is not safe SVG".into()));
    }
    check_urls(&value)
}

fn check_urls(value: &str) -> Result<()> {
    let mut rest = value.to_ascii_lowercase();
    while let Some(start) = rest.find("url(") {
        let target = rest[start + 4..]
            .trim_start()
            .trim_start_matches(['\'', '"']);
        if !target.starts_with('#') {
            return Err(OpError::Invalid("icon is not safe SVG".into()));
        }
        rest = rest[start + 4..].to_owned();
    }
    Ok(())
}
