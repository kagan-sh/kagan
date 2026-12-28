use std::io::Read as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use kg_domain::{Color, Look, Palette, Space, TerminalColors};

/// The largest theme file kagan reads.
pub const MAX_THEME_BYTES: u64 = 64 * 1024;
const MAX_NAME: usize = 64;

/// The syntax colors a theme ships for the review and the Editor, in Zed's theme format.
///
/// kagan keeps them as JSON: GPUI Kit's `HighlightTheme` reads them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Highlight {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<serde_json::Value>,
}

/// A theme file: `<dataDir>/themes/<id>.json`, or a file a plugin declares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeFile {
    pub name: String,
    pub light: Palette,
    pub dark: Palette,
    /// Density and type sizes, the same in both modes.
    #[serde(default)]
    pub look: Look,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Highlight>,
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeFileError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("not a regular file")]
    NotAFile,
    #[error("larger than {} KiB", MAX_THEME_BYTES / 1024)]
    TooBig,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("theme name is empty")]
    BlankName,
    #[error("theme {field} must be {min} to {max}")]
    Look { field: String, min: u16, max: u16 },
    #[error("theme name must be one line of at most {MAX_NAME} characters")]
    BadName,
    #[error("{0}")]
    Highlight(String),
}

impl ThemeFile {
    /// Reads a theme file: a regular file of at most [`MAX_THEME_BYTES`].
    ///
    /// # Errors
    /// When the path is not such a file, or it is not a theme file.
    pub fn read(path: &Path) -> Result<Self, ThemeFileError> {
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() {
            return Err(ThemeFileError::NotAFile);
        }
        if meta.len() > MAX_THEME_BYTES {
            return Err(ThemeFileError::TooBig);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_THEME_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_THEME_BYTES {
            return Err(ThemeFileError::TooBig);
        }
        Self::parse(&bytes)
    }

    /// Reads theme file bytes.
    ///
    /// # Errors
    /// When the bytes are not a theme file, its name is blank, longer than 64 characters or
    /// more than one line, or its `highlight` section is not a Zed theme.
    pub fn parse(bytes: &[u8]) -> Result<Self, ThemeFileError> {
        let file: Self = serde_json::from_slice(bytes)?;
        if file.name.trim().is_empty() {
            return Err(ThemeFileError::BlankName);
        }
        if file.name.chars().count() > MAX_NAME || file.name.chars().any(kg_domain::unsafe_char) {
            return Err(ThemeFileError::BadName);
        }
        check_look(&file.look)?;
        if let Some(highlight) = &file.highlight {
            for (field, value) in [
                ("highlight.light", &highlight.light),
                ("highlight.dark", &highlight.dark),
            ] {
                if let Some(value) = value {
                    check_highlight(field, value)?;
                }
            }
        }
        Ok(file)
    }
}

fn check_look(look: &Look) -> Result<(), ThemeFileError> {
    for (field, value) in [
        ("space.xs", look.space.xs),
        ("space.sm", look.space.sm),
        ("space.md", look.space.md),
        ("space.lg", look.space.lg),
        ("space.xl", look.space.xl),
        ("space.xxl", look.space.xxl),
    ] {
        in_range(field, value, 0..=64)?;
    }
    in_range("radius.radius", look.radius.radius, 0..=32)?;
    for (field, value) in [
        ("type.caption", look.type_sizes.caption),
        ("type.body", look.type_sizes.body),
        ("type.title", look.type_sizes.title),
        ("type.display", look.type_sizes.display),
        ("type.mono", look.type_sizes.mono),
    ] {
        in_range(field, value, 8..=48)?;
    }
    for (field, value) in [("row", look.row), ("control", look.control)] {
        in_range(field, value, 16..=64)?;
    }
    Ok(())
}

fn in_range(
    field: &str,
    value: u16,
    range: std::ops::RangeInclusive<u16>,
) -> Result<(), ThemeFileError> {
    if range.contains(&value) {
        return Ok(());
    }
    Err(ThemeFileError::Look {
        field: format!("look.{field}"),
        min: *range.start(),
        max: *range.end(),
    })
}

fn check_highlight(field: &str, value: &serde_json::Value) -> Result<(), ThemeFileError> {
    const COLOR: &str = "#RGB, #RGBA, #RRGGBB or #RRGGBBAA";
    let bad = ThemeFileError::Highlight;
    let Some(theme) = value.as_object() else {
        return Err(bad(format!("{field} must be an object")));
    };
    if !theme.get("name").is_some_and(serde_json::Value::is_string) {
        return Err(bad(format!("{field}.name must be a string")));
    }
    if let Some(appearance) = theme.get("appearance")
        && !matches!(appearance.as_str(), Some("light" | "dark"))
    {
        return Err(bad(format!(
            "{field}.appearance must be \"light\" or \"dark\""
        )));
    }
    let Some(style) = theme.get("style").and_then(serde_json::Value::as_object) else {
        return Err(bad(format!("{field}.style must be an object")));
    };
    let Some(syntax) = style.get("syntax").and_then(serde_json::Value::as_object) else {
        return Err(bad(format!("{field}.style.syntax must be an object")));
    };
    for (name, token) in syntax {
        let field = format!("{field}.style.syntax.{name}");
        let Some(token) = token.as_object() else {
            return Err(bad(format!("{field} must be an object")));
        };
        if let Some(color) = token.get("color")
            && !color.is_null()
            && !is_hex(color)
        {
            return Err(bad(format!("{field}.color must be a {COLOR} color")));
        }
        if let Some(font) = token.get("font_style")
            && !font.is_null()
            && !matches!(font.as_str(), Some("normal" | "italic" | "underline"))
        {
            return Err(bad(format!(
                "{field}.font_style must be \"normal\", \"italic\" or \"underline\""
            )));
        }
        if let Some(weight) = token.get("font_weight")
            && !weight.is_null()
            && !matches!(
                weight.as_u64(),
                Some(100 | 200 | 300 | 400 | 500 | 600 | 700 | 800 | 900)
            )
        {
            return Err(bad(format!(
                "{field}.font_weight must be 100 to 900 in steps of 100"
            )));
        }
    }
    for (name, color) in style {
        if name != "syntax" && !color.is_null() && !is_hex(color) {
            return Err(bad(format!("{field}.style.{name} must be a {COLOR} color")));
        }
    }
    Ok(())
}

fn is_hex(value: &serde_json::Value) -> bool {
    let Some(hex) = value
        .as_str()
        .map(str::trim)
        .and_then(|text| text.strip_prefix('#'))
    else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}
