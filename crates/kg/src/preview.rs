use kg_domain::{OpError, PreviewFile, PreviewKind};

use crate::out;

pub(crate) fn file(file: &PreviewFile) -> Result<(), OpError> {
    let text = match &file.kind {
        PreviewKind::Text { text, .. } | PreviewKind::Markdown { text, .. } => text.clone(),
        PreviewKind::Csv { rows, .. } => rows
            .iter()
            .map(|row| row.join("\t"))
            .collect::<Vec<_>>()
            .join("\n"),
        PreviewKind::Image {
            format,
            width,
            height,
        } => format!(
            "{} ({width}×{height} {})",
            file.absolute.display(),
            format.name()
        ),
        PreviewKind::Unavailable { reason } => reason.clone(),
    };
    out::line(text)?;
    if let Some(note) = kg_core::preview_note(&file.kind) {
        eprintln!("{note}");
    }
    Ok(())
}
