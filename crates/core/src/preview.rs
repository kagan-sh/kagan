use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use kg_domain::{
    OpError, OpResult, PreviewCut, PreviewFile, PreviewImageFormat, PreviewKind, PreviewOp,
};

use crate::host::database::{Database, Result};
use crate::runtime::Runtime;

mod csv;

const TEXT_LIMIT: u64 = 1024 * 1024;
const IMAGE_LIMIT: u64 = kg_domain::ATTACHMENT_MAX_BYTES;
const PIXEL_LIMIT: u64 = 40_000_000;
const LINE_LIMIT: usize = 2_000;
const LINE_BYTES: usize = 4_000;
const BINARY_SNIFF: usize = 8 * 1024;
const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG: [u8; 3] = [0xff, 0xd8, 0xff];

pub(crate) async fn run(database: Database, op: PreviewOp, runtime: &Runtime) -> Result<OpResult> {
    let thread_id = match &op {
        PreviewOp::Show { thread_id, .. } | PreviewOp::Image { thread_id, .. } => thread_id.clone(),
    };
    let root = match thread_id {
        Some(id) => Some(database.ready_environment(&id).await?.path),
        None => None,
    };
    runtime
        .spawn_blocking(move || match op {
            PreviewOp::Show { path, .. } => read(root.as_deref(), &path).map(OpResult::Preview),
            PreviewOp::Image { path, .. } => read_image(root.as_deref(), &path)
                .map(|(format, bytes)| OpResult::PreviewImage { format, bytes }),
        })
        .await
}

fn resolve(root: Option<&Path>, named: &str) -> Result<(PathBuf, String)> {
    let root = root
        .map(dunce::canonicalize)
        .transpose()
        .map_err(|_| OpError::Failed("the thread's folder is gone".into()))?;
    let requested = Path::new(named);
    let absolute = match &root {
        Some(root) => {
            let joined = if requested.is_absolute() {
                requested.to_path_buf()
            } else {
                root.join(requested)
            };
            let absolute = dunce::canonicalize(&joined).map_err(|_| not_found(named))?;
            if !absolute.starts_with(root) {
                return Err(OpError::Invalid(format!(
                    "{named} is outside this thread's folder"
                )));
            }
            absolute
        }
        None if requested.is_absolute() => {
            dunce::canonicalize(requested).map_err(|_| not_found(named))?
        }
        None => {
            return Err(OpError::Invalid(
                "a relative path needs a thread; name an absolute path or set KG_THREAD_ID".into(),
            ));
        }
    };
    let metadata = std::fs::metadata(&absolute)?;
    if metadata.is_dir() {
        return Err(OpError::Invalid(format!("{named} is a folder")));
    }
    if !metadata.is_file() {
        return Err(OpError::Invalid(format!("{named} is not a regular file")));
    }
    let shown = shown(root.as_deref(), &absolute, named);
    Ok((absolute, shown))
}

fn read(root: Option<&Path>, named: &str) -> Result<PreviewFile> {
    let (absolute, path) = resolve(root, named)?;
    let metadata = std::fs::metadata(&absolute)?;
    let size = metadata.len();
    let kind = kind(&absolute, size)?;
    Ok(PreviewFile {
        path,
        absolute,
        bytes: size,
        kind,
    })
}

fn read_image(root: Option<&Path>, named: &str) -> Result<(PreviewImageFormat, Vec<u8>)> {
    let (absolute, _) = resolve(root, named)?;
    let metadata = std::fs::metadata(&absolute)?;
    let size = metadata.len();
    if size > IMAGE_LIMIT {
        return Err(OpError::Invalid(format!(
            "{named} is larger than {} MiB",
            IMAGE_LIMIT >> 20
        )));
    }
    let bytes = head(&absolute, IMAGE_LIMIT + 1)?;
    if bytes.len() as u64 > IMAGE_LIMIT {
        return Err(OpError::Invalid(format!(
            "{named} is larger than {} MiB",
            IMAGE_LIMIT >> 20
        )));
    }
    let format = image_format(&bytes)
        .ok_or_else(|| OpError::Invalid(format!("{named} is not a PNG or JPEG image")))?;
    let (width, height) = image_size(&bytes)
        .ok_or_else(|| OpError::Invalid(format!("{named} could not be read as an image")))?;
    if u64::from(width) * u64::from(height) > PIXEL_LIMIT {
        return Err(OpError::Invalid(format!(
            "{width}×{height} is too many pixels to preview."
        )));
    }
    Ok((format, bytes))
}

fn shown(root: Option<&Path>, absolute: &Path, named: &str) -> String {
    let shown = root
        .and_then(|root| absolute.strip_prefix(root).ok())
        .map_or_else(
            || absolute.display().to_string(),
            |relative| relative.display().to_string(),
        );
    if shown.is_empty() {
        named.to_owned()
    } else {
        shown
    }
}

fn image_format(prefix: &[u8]) -> Option<PreviewImageFormat> {
    if prefix.starts_with(&PNG) {
        Some(PreviewImageFormat::Png)
    } else if prefix.starts_with(&JPEG) {
        Some(PreviewImageFormat::Jpeg)
    } else {
        None
    }
}

fn extension(absolute: &Path) -> String {
    absolute
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn kind(absolute: &Path, size: u64) -> Result<PreviewKind> {
    let prefix = head(absolute, 16)?;
    if let Some(format) = image_format(&prefix) {
        if size > IMAGE_LIMIT {
            return Ok(too_big(size, "images"));
        }
        let bytes = head(absolute, IMAGE_LIMIT + 1)?;
        let Some((width, height)) = image_size(&bytes) else {
            return Ok(unavailable("This image could not be read."));
        };
        if u64::from(width) * u64::from(height) > PIXEL_LIMIT {
            return Ok(unavailable(format!(
                "{width}×{height} is too many pixels to preview."
            )));
        }
        return Ok(PreviewKind::Image {
            format,
            width,
            height,
        });
    }
    let extension = extension(absolute);
    if extension == "pdf" {
        return Ok(unavailable("PDF is not previewed yet."));
    }
    let noun = if matches!(extension.as_str(), "csv" | "tsv") {
        "CSV"
    } else {
        "text"
    };
    if size > TEXT_LIMIT {
        return Ok(too_big(size, noun));
    }
    let bytes = head(absolute, TEXT_LIMIT + 1)?;
    if bytes.len() as u64 > TEXT_LIMIT {
        return Ok(too_big(size, noun));
    }
    if bytes[..bytes.len().min(BINARY_SNIFF)].contains(&0) {
        return Ok(unavailable(
            "Not text. Preview shows text, Markdown, images and CSV.",
        ));
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(unavailable("Not UTF-8. kagan does not guess an encoding."));
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let text = text.replace("\r\n", "\n");
    if text.is_empty() {
        return Ok(unavailable("Empty file."));
    }
    Ok(match extension.as_str() {
        "md" | "markdown" => text_kind(&text, false),
        "csv" => csv_kind(&text, ','),
        "tsv" => csv_kind(&text, '\t'),
        _ => text_kind(&text, true),
    })
}

fn text_kind(text: &str, plain: bool) -> PreviewKind {
    let total = text.lines().count();
    let mut shown = String::new();
    for (index, line) in text.lines().take(LINE_LIMIT).enumerate() {
        if index > 0 {
            shown.push('\n');
        }
        shown.push_str(cut_line(line));
    }
    let cut = (total > LINE_LIMIT).then_some(PreviewCut {
        shown: LINE_LIMIT,
        total,
    });
    if plain {
        PreviewKind::Text { text: shown, cut }
    } else {
        PreviewKind::Markdown { text: shown, cut }
    }
}

fn csv_kind(text: &str, delimiter: char) -> PreviewKind {
    let table = csv::parse(text, delimiter);
    PreviewKind::Csv {
        rows: table.rows,
        rows_total: table.rows_total,
        columns_total: table.columns_total,
        truncated: table.truncated,
    }
}

fn cut_line(line: &str) -> &str {
    if line.len() <= LINE_BYTES {
        return line;
    }
    let mut end = LINE_BYTES;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

fn too_big(size: u64, noun: &str) -> PreviewKind {
    let limit = if noun == "images" {
        IMAGE_LIMIT >> 20
    } else {
        TEXT_LIMIT >> 20
    };
    unavailable(format!(
        "{}. Preview shows {noun} up to {limit} MB.",
        human_size(size)
    ))
}

fn unavailable(reason: impl Into<String>) -> PreviewKind {
    PreviewKind::Unavailable {
        reason: reason.into(),
    }
}

fn not_found(named: &str) -> OpError {
    OpError::NotFound(format!("no file at {named}"))
}

fn head(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whether Preview can show `path` as text, Markdown, CSV or an image, without a full read.
#[must_use]
pub fn preview_supports(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && supports(path, metadata.len())
}

fn supports(absolute: &Path, size: u64) -> bool {
    let Ok(prefix) = head(absolute, 16) else {
        return false;
    };
    if image_format(&prefix).is_some() {
        return size <= IMAGE_LIMIT
            && std::fs::File::open(absolute)
                .ok()
                .and_then(dimensions)
                .is_some_and(|(width, height)| {
                    u64::from(width) * u64::from(height) <= PIXEL_LIMIT
                });
    }
    if extension(absolute) == "pdf" || size > TEXT_LIMIT {
        return false;
    }
    let Ok(sniff) = head(absolute, BINARY_SNIFF as u64) else {
        return false;
    };
    sniff_supports(&sniff, size <= BINARY_SNIFF as u64)
}

fn sniff_supports(sniff: &[u8], complete: bool) -> bool {
    if sniff.contains(&0) {
        return false;
    }
    let text = match std::str::from_utf8(sniff) {
        Ok(text) => text,
        Err(error) if !complete && error.error_len().is_none() => {
            std::str::from_utf8(&sniff[..error.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    !complete || !text.is_empty()
}

/// One sentence for each dimension that was cut, or `None` when nothing was.
#[must_use]
pub fn preview_note(kind: &PreviewKind) -> Option<String> {
    match kind {
        PreviewKind::Text { cut, .. } | PreviewKind::Markdown { cut, .. } => {
            cut.as_ref().map(|cut| {
                format!(
                    "Showing the first {} of {} lines.",
                    grouped(cut.shown),
                    grouped(cut.total)
                )
            })
        }
        PreviewKind::Csv {
            rows,
            rows_total,
            columns_total,
            ..
        } => {
            let rows_shown = rows.len();
            let columns_shown = rows.iter().map(Vec::len).max().unwrap_or(0);
            let mut parts = Vec::new();
            if rows_shown < *rows_total {
                parts.push(format!(
                    "Showing the first {} of {} rows.",
                    grouped(rows_shown),
                    grouped(*rows_total)
                ));
            }
            if columns_shown < *columns_total {
                parts.push(format!(
                    "Showing the first {} of {} columns.",
                    grouped(columns_shown),
                    grouped(*columns_total)
                ));
            }
            (!parts.is_empty()).then(|| parts.join(" "))
        }
        PreviewKind::Image { .. } | PreviewKind::Unavailable { .. } => None,
    }
}

#[must_use]
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Bytes as a person reads them: `8 B`, `1.4 KB` or `2.3 MB`.
#[must_use]
pub fn human_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{}.{} KB", bytes / KB, bytes % KB * 10 / KB)
    } else {
        format!("{}.{} MB", bytes / MB, bytes % MB * 10 / MB)
    }
}

fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    dimensions(std::io::Cursor::new(bytes))
}

fn dimensions<R: Read + Seek>(mut reader: R) -> Option<(u32, u32)> {
    let mut png = [0u8; 24];
    reader.read_exact(&mut png[..8]).ok()?;
    if png[..8] == PNG {
        reader.read_exact(&mut png[8..24]).ok()?;
        if &png[12..16] != b"IHDR" {
            return None;
        }
        let width = u32::from_be_bytes(png[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(png[20..24].try_into().ok()?);
        return (width > 0 && height > 0).then_some((width, height));
    }
    if png[..3] != JPEG {
        return None;
    }
    reader.seek(SeekFrom::Start(2)).ok()?;
    loop {
        let mut byte = [0u8; 1];
        loop {
            reader.read_exact(&mut byte).ok()?;
            if byte[0] == 0xff {
                break;
            }
        }
        loop {
            reader.read_exact(&mut byte).ok()?;
            if byte[0] != 0xff {
                break;
            }
        }
        let marker = byte[0];
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
            continue;
        }
        let mut length = [0u8; 2];
        reader.read_exact(&mut length).ok()?;
        let length = usize::from(u16::from_be_bytes(length));
        if length < 2 {
            return None;
        }
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let mut sof = [0u8; 5];
            reader.read_exact(&mut sof).ok()?;
            let height = u32::from(u16::from_be_bytes([sof[1], sof[2]]));
            let width = u32::from(u16::from_be_bytes([sof[3], sof[4]]));
            return (width > 0 && height > 0).then_some((width, height));
        }
        let skip = i64::try_from(length - 2).ok()?;
        reader.seek(SeekFrom::Current(skip)).ok()?;
    }
}
