use std::fmt::Write as _;

use kg_domain::{
    AnnotationKind, BrowserConsoleEntry, BrowserSnapshot, DiffAnnotation, DiffScope, DiffSide,
    OpResult, UiSnapshot,
};

pub(crate) fn diff_result(result: &OpResult) -> Option<String> {
    match result {
        OpResult::DiffAnnotation(annotation) => Some(diff_annotation(annotation)),
        OpResult::DiffAnnotations(annotations) => {
            Some(annotations.iter().map(diff_annotation).collect())
        }
        _ => None,
    }
}

fn diff_annotation(annotation: &DiffAnnotation) -> String {
    let scope = match annotation.scope {
        DiffScope::Uncommitted => "uncommitted",
        DiffScope::Branch => "branch",
        DiffScope::Commit => "commit",
    };
    let side = match annotation.side {
        DiffSide::Old => "old",
        DiffSide::New => "new",
    };
    let kind = match annotation.kind {
        AnnotationKind::Note => "note",
        AnnotationKind::Warn => "warn",
        AnnotationKind::Issue => "issue",
    };
    let lines = if annotation.start == annotation.end {
        annotation.start.to_string()
    } else {
        format!("{}-{}", annotation.start, annotation.end)
    };
    format!(
        "{}  {}  {}:{}  {}  {}  {}\n",
        annotation.id, scope, annotation.path, lines, side, kind, annotation.body
    )
}

pub(crate) fn browser_snapshot(snapshot: &BrowserSnapshot) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", snapshot.url);
    if !snapshot.title.is_empty() {
        let _ = writeln!(out, "{}", snapshot.title);
    }
    for control in &snapshot.controls {
        let _ = write!(
            out,
            "[{}] {} {:?}",
            control.ref_id, control.role, control.name
        );
        if let Some(context) = &control.context {
            let _ = write!(out, " in={context:?}");
        }
        if let Some(value) = &control.value {
            let _ = write!(out, " value={value:?}");
        }
        out.push('\n');
    }
    if !snapshot.text.is_empty() {
        out.push_str("text:\n");
        out.push_str(&snapshot.text);
        out.push('\n');
    }
    out
}

pub(crate) fn browser_console(entries: &[BrowserConsoleEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let _ = writeln!(out, "[{}] {}", entry.level, entry.message);
    }
    out
}

pub(super) fn ui_snapshot(snapshot: &UiSnapshot) -> String {
    let mut out = String::new();
    for element in &snapshot.elements {
        let _ = writeln!(
            out,
            "{} role={} label={:?} value={:?} bounds=({:.1},{:.1},{:.1},{:.1}) focused={} disabled={} selected={} visible={} hint={:?}",
            element.id,
            element.role.as_deref().unwrap_or("-"),
            element.label,
            element.value,
            element.bounds.x,
            element.bounds.y,
            element.bounds.width,
            element.bounds.height,
            element
                .focused
                .map(|focused| focused.to_string())
                .as_deref()
                .unwrap_or("-"),
            element
                .disabled
                .map(|disabled| disabled.to_string())
                .as_deref()
                .unwrap_or("-"),
            element
                .selected
                .map(|selected| selected.to_string())
                .as_deref()
                .unwrap_or("-"),
            element.visible,
            element.hint,
        );
    }
    out
}
