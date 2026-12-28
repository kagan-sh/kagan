use std::collections::HashMap;
use std::io::Read as _;
use std::path::Path;

mod xml;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("icon file is missing")]
    Missing,
    #[error("icon file cannot be read")]
    Unreadable,
    #[error("icon is empty")]
    Empty,
    #[error("icon is larger than 64 KiB")]
    TooLarge,
    #[error("icon must be an .svg file")]
    Extension,
    #[error("icon is not valid SVG")]
    Invalid,
    #[error("icon is not safe SVG")]
    Unsafe,
}

/// Loads a safe SVG icon file of at most 64 KiB.
///
/// # Errors
/// When the path is missing, not `.svg`, empty, too large, not valid SVG, or unsafe.
pub fn load(path: &Path) -> Result<Vec<u8>, Error> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(Error::Missing),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(Error::Missing),
        Err(_) => return Err(Error::Unreadable),
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return Err(Error::Extension);
    }
    let file = std::fs::File::open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::Missing
        } else {
            Error::Unreadable
        }
    })?;
    let mut take = file.take((kg_domain::SAVED_ICON_MAX_BYTES + 1) as u64);
    let mut bytes = Vec::new();
    take.read_to_end(&mut bytes)
        .map_err(|_| Error::Unreadable)?;
    if bytes.is_empty() {
        return Err(Error::Empty);
    }
    if bytes.len() > kg_domain::SAVED_ICON_MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::Invalid)?;
    check(text)?;
    Ok(bytes)
}

const SVG_ELEMENT_MAX: usize = 5000;
const SVG_USE_MAX: usize = 200;
const SVG_USE_DEPTH_MAX: usize = 16;

/// Checks SVG text against the shared safe icon rules.
///
/// # Errors
/// When the text is not valid SVG or contains unsafe elements, attributes, or URLs.
pub fn check(text: &str) -> Result<(), Error> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err(Error::Unsafe);
    }
    let document = xml::parse(text).map_err(|()| Error::Invalid)?;
    if !document.root.name().eq_ignore_ascii_case("svg") {
        return Err(Error::Invalid);
    }
    let mut elements = 0;
    let mut uses = 0;
    for node in document.elements() {
        elements += 1;
        if elements > SVG_ELEMENT_MAX {
            return Err(Error::Unsafe);
        }
        let name = node.name().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "script" | "foreignobject" | "image" | "feimage"
        ) {
            return Err(Error::Unsafe);
        }
        if name == "use" {
            uses += 1;
            if uses > SVG_USE_MAX {
                return Err(Error::Unsafe);
            }
        }
        if name == "style" {
            let raw = node.text();
            let style = css_text(&raw)?;
            if style.to_ascii_lowercase().contains("@import") {
                return Err(Error::Unsafe);
            }
            check_urls(&style)?;
        }
        for attribute in &node.attributes {
            check_attribute(attribute)?;
        }
    }
    check_use_depth(&document)
}

fn css_text(text: &str) -> Result<String, Error> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("*/") else {
            return Err(Error::Unsafe);
        };
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if out.contains('\\') {
        return Err(Error::Unsafe);
    }
    Ok(out)
}

fn check_use_depth(document: &xml::Document<'_>) -> Result<(), Error> {
    let nodes = document.elements();
    let mut ids: HashMap<&str, &xml::Element<'_>> = HashMap::new();
    for node in &nodes {
        if let Some(id) = node
            .attributes
            .iter()
            .find(|attribute| attribute.name == "id")
        {
            ids.insert(id.value.as_str(), *node);
        }
    }
    for node in &nodes {
        if !node.name().eq_ignore_ascii_case("use") {
            continue;
        }
        let mut target = node
            .attributes
            .iter()
            .find(|attribute| attribute.name == "href")
            .map(|attribute| attribute.value.as_str());
        let mut depth = 0;
        while let Some(fragment) = target.and_then(|href| href.strip_prefix('#')) {
            depth += 1;
            if depth > SVG_USE_DEPTH_MAX {
                return Err(Error::Unsafe);
            }
            target = ids.get(fragment).and_then(|next| {
                next.name()
                    .eq_ignore_ascii_case("use")
                    .then(|| {
                        next.attributes
                            .iter()
                            .find(|attribute| attribute.name == "href")
                            .map(|attribute| attribute.value.as_str())
                    })
                    .flatten()
            });
        }
    }
    Ok(())
}

fn check_attribute(attribute: &xml::Attribute<'_>) -> Result<(), Error> {
    let name = attribute.name.to_ascii_lowercase();
    if name.starts_with("on") {
        return Err(Error::Unsafe);
    }
    let value = css_text(&attribute.value)?;
    if name == "href" && !value.trim_start().starts_with('#') {
        return Err(Error::Unsafe);
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("javascript:") || lower.contains("data:text/html") {
        return Err(Error::Unsafe);
    }
    check_urls(&value)
}

fn check_urls(value: &str) -> Result<(), Error> {
    let lower = value.to_ascii_lowercase();
    let mut from = 0;
    while let Some(offset) = lower[from..].find("url(") {
        let start = from + offset + 4;
        let target = lower[start..].trim_start().trim_start_matches(['\'', '"']);
        if !target.starts_with('#') {
            return Err(Error::Unsafe);
        }
        from = start;
    }
    Ok(())
}
