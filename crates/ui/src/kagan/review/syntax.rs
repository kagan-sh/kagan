use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;

use gpui::{HighlightStyle, Hsla, StyledText};
use kg_domain::{DiffFileView, DiffHunk, DiffLine, DiffLineKind, DiffSide};
use kg_kit::component::theme::HighlightTheme;

mod languages;
mod tokenizer;

const MAX_LINE: usize = 1000;

type Captures = Vec<(Range<usize>, &'static str)>;
type Tokens = Vec<(Range<usize>, &'static str)>;
type LineRuns = Vec<(Range<usize>, HighlightStyle)>;

#[derive(Default)]
pub(super) struct Syntax {
    lines: BTreeMap<(u8, u32), Captures>,
    resolved: RefCell<Resolved>,
}

#[derive(Default)]
struct Resolved {
    revision: String,
    theme: String,
    lines: BTreeMap<(u8, u32), LineRuns>,
}

pub(super) struct Paint<'a> {
    pub(super) theme: &'a HighlightTheme,
    pub(super) revision: &'a str,
    pub(super) theme_key: &'a str,
}

impl Syntax {
    pub(super) fn clear(&mut self) {
        self.lines.clear();
        *self.resolved.borrow_mut() = Resolved::default();
    }

    pub(super) fn spans(&self, side: DiffSide, line: u32) -> &[(Range<usize>, &'static str)] {
        self.lines.get(&key(side, line)).map_or(&[], Vec::as_slice)
    }

    pub(super) fn styled_line(
        &self,
        side: DiffSide,
        number: u32,
        text: &str,
        changed: Option<&Range<usize>>,
        tint: Option<Hsla>,
        paint: &Paint<'_>,
    ) -> StyledText {
        let mut cache = self.resolved.borrow_mut();
        if cache.revision != paint.revision || cache.theme != paint.theme_key {
            cache.lines.clear();
            paint.revision.clone_into(&mut cache.revision);
            paint.theme_key.clone_into(&mut cache.theme);
        }
        let highlights = cache
            .lines
            .entry(key(side, number))
            .or_insert_with(|| runs(text, self.spans(side, number), changed, tint, paint.theme));
        StyledText::new(text.to_owned()).with_highlights(highlights.iter().cloned())
    }
}

// The new side is the file text when we have it, so a string or comment that
// opens outside a hunk still colors the line. The old side is that file with
// the hunks reversed. Without the file, each hunk side is highlighted alone.
pub(super) fn captures(view: &DiffFileView, path: &str, old_path: Option<&str>) -> Syntax {
    if view.binary || view.truncated || view.too_large {
        return Syntax::default();
    }
    let mut syntax = Syntax::default();
    let old_path = old_path.unwrap_or(path);
    if let Some(file) = view.file.as_deref() {
        paint_document(&mut syntax, DiffSide::New, language_of(path), file);
        let old = old_text(file, &view.hunks);
        paint_document(&mut syntax, DiffSide::Old, language_of(old_path), &old);
    } else {
        paint_hunks(&mut syntax, DiffSide::New, language_of(path), &view.hunks);
        paint_hunks(
            &mut syntax,
            DiffSide::Old,
            language_of(old_path),
            &view.hunks,
        );
    }
    syntax
}

fn runs(
    text: &str,
    spans: &[(Range<usize>, &'static str)],
    changed: Option<&Range<usize>>,
    tint: Option<Hsla>,
    theme: &HighlightTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let syntax = resolve(text, spans, theme);
    match changed_word(text, changed, tint) {
        Some((range, background)) => with_background(text, &syntax, range, background),
        None => syntax,
    }
}

fn paint_document(syntax: &mut Syntax, side: DiffSide, language: &str, source: &str) {
    let lines = numbered(source);
    if lines.is_empty() {
        return;
    }
    place(syntax, side, &lines, &highlight(language, source));
}

fn paint_hunks(syntax: &mut Syntax, side: DiffSide, language: &str, hunks: &[DiffHunk]) {
    for hunk in hunks {
        paint_lines(syntax, side, language, &hunk.lines);
    }
}

fn paint_lines(syntax: &mut Syntax, side: DiffSide, language: &str, lines: &[DiffLine]) {
    let mut source = String::new();
    let mut numbered = Vec::new();
    for line in lines {
        let Some(number) = line_number(line, side) else {
            continue;
        };
        if !source.is_empty() {
            source.push('\n');
        }
        let start = source.len();
        source.push_str(&line.text);
        if line.text.len() <= MAX_LINE {
            numbered.push((number, start..source.len()));
        }
    }
    if numbered.is_empty() {
        return;
    }
    place(syntax, side, &numbered, &highlight(language, &source));
}

fn line_number(line: &DiffLine, side: DiffSide) -> Option<u32> {
    match side {
        DiffSide::Old => line.old,
        DiffSide::New => line.new,
    }
}

fn numbered(source: &str) -> Vec<(u32, Range<usize>)> {
    let mut lines = Vec::new();
    for (index, range) in line_ranges(source).into_iter().enumerate() {
        if range.len() > MAX_LINE {
            continue;
        }
        let Ok(number) = u32::try_from(index + 1) else {
            continue;
        };
        lines.push((number, range));
    }
    lines
}

fn line_ranges(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'\n' {
            index += 1;
            continue;
        }
        let end = if index > start && bytes[index - 1] == b'\r' {
            index - 1
        } else {
            index
        };
        ranges.push(start..end);
        index += 1;
        start = index;
    }
    if start < bytes.len() {
        ranges.push(start..bytes.len());
    }
    ranges
}

fn old_text(file: &str, hunks: &[DiffHunk]) -> String {
    let lines = line_ranges(file);
    let mut parts = Vec::new();
    let mut at = 0usize;
    for hunk in hunks {
        let start = usize::try_from(hunk.new_start.saturating_sub(1)).unwrap_or(at);
        let end = start.min(lines.len());
        for range in lines.get(at..end).unwrap_or_default() {
            parts.push(&file[range.clone()]);
        }
        at = at.max(end);
        for line in &hunk.lines {
            match line.kind {
                DiffLineKind::Remove => parts.push(&line.text),
                DiffLineKind::Add => at += 1,
                DiffLineKind::Context => {
                    parts.push(&line.text);
                    at += 1;
                }
            }
        }
    }
    for range in lines.get(at..).unwrap_or_default() {
        parts.push(&file[range.clone()]);
    }
    parts.join("\n")
}

fn place(syntax: &mut Syntax, side: DiffSide, lines: &[(u32, Range<usize>)], tokens: &Tokens) {
    for (token, name) in tokens {
        let mut index = lines.partition_point(|(_, line)| line.end <= token.start);
        while let Some((number, line)) = lines.get(index) {
            if line.start >= token.end {
                break;
            }
            let start = token.start.max(line.start);
            let end = token.end.min(line.end);
            if start < end {
                syntax
                    .lines
                    .entry(key(side, *number))
                    .or_default()
                    .push((start - line.start..end - line.start, *name));
            }
            index += 1;
        }
    }
}

fn key(side: DiffSide, line: u32) -> (u8, u32) {
    let side = match side {
        DiffSide::Old => 0,
        DiffSide::New => 1,
    };
    (side, line)
}

fn language_of(path: &str) -> &'static str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("");
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" => return "make",
        "cmakelists.txt" => return "cmake",
        _ => {}
    }
    let Some(extension) = name.rsplit_once('.').map(|(_, extension)| extension) else {
        return "text";
    };
    extension_language(extension)
}

fn extension_language(extension: &str) -> &'static str {
    const LANGUAGES: &[(&str, &str)] = &[
        ("astro", "astro"),
        ("bash", "bash"),
        ("c", "c"),
        ("cc", "cpp"),
        ("cjs", "javascript"),
        ("cmake", "cmake"),
        ("cpp", "cpp"),
        ("cs", "csharp"),
        ("css", "css"),
        ("cts", "typescript"),
        ("cxx", "cpp"),
        ("diff", "diff"),
        ("ejs", "ejs"),
        ("erb", "erb"),
        ("ex", "elixir"),
        ("exs", "elixir"),
        ("go", "go"),
        ("gql", "graphql"),
        ("graphql", "graphql"),
        ("h", "c"),
        ("htm", "html"),
        ("html", "html"),
        ("hpp", "cpp"),
        ("hxx", "cpp"),
        ("java", "java"),
        ("js", "javascript"),
        ("json", "json"),
        ("jsonc", "json"),
        ("jsx", "jsx"),
        ("kt", "kotlin"),
        ("kts", "kotlin"),
        ("lua", "lua"),
        ("md", "markdown"),
        ("mdx", "markdown"),
        ("mjs", "javascript"),
        ("mts", "typescript"),
        ("php", "php"),
        ("php3", "php"),
        ("php4", "php"),
        ("php5", "php"),
        ("phtml", "php"),
        ("proto", "proto"),
        ("py", "python"),
        ("pyi", "python"),
        ("rb", "ruby"),
        ("rs", "rust"),
        ("scala", "scala"),
        ("scss", "css"),
        ("sh", "bash"),
        ("sql", "sql"),
        ("svelte", "svelte"),
        ("svg", "html"),
        ("swift", "swift"),
        ("toml", "toml"),
        ("ts", "typescript"),
        ("tsx", "tsx"),
        ("xml", "html"),
        ("yaml", "yaml"),
        ("yml", "yaml"),
        ("zig", "zig"),
        ("zsh", "bash"),
    ];
    LANGUAGES
        .iter()
        .find(|(name, _)| *name == extension)
        .map_or("text", |(_, language)| *language)
}

fn highlight(language: &str, source: &str) -> Tokens {
    if language == "text" || source.is_empty() {
        return Vec::new();
    }
    tokenizer::highlight(language, source)
}

fn resolve(text: &str, spans: &[(Range<usize>, &'static str)], theme: &HighlightTheme) -> LineRuns {
    let mut runs: LineRuns = spans
        .iter()
        .filter_map(|(range, name)| {
            let range = fit(text, range)?;
            theme.style(name).map(|style| (range, style))
        })
        .collect();
    runs.sort_by_key(|(range, _)| range.start);
    runs
}

fn changed_word(
    text: &str,
    changed: Option<&Range<usize>>,
    tint: Option<Hsla>,
) -> Option<(Range<usize>, Hsla)> {
    let tint = tint?;
    let changed = fit(text, changed?)?;
    if text.get(changed.clone())?.trim().is_empty() {
        return None;
    }
    Some((changed, tint.opacity(crate::design::alpha::WORD_TINT)))
}

fn with_background(
    text: &str,
    syntax: &[(Range<usize>, HighlightStyle)],
    changed: Range<usize>,
    background: Hsla,
) -> LineRuns {
    let mut runs = Vec::new();
    let mut cursor = 0;
    let mut index = 0;
    while cursor < text.len() {
        while syntax
            .get(index)
            .is_some_and(|(range, _)| range.end <= cursor)
        {
            index += 1;
        }
        let span = syntax
            .get(index)
            .filter(|(range, _)| range.start <= cursor && cursor < range.end);
        let mut next = text.len();
        if let Some((range, _)) = syntax.get(index) {
            if range.start > cursor {
                next = next.min(range.start);
            } else if range.end > cursor {
                next = next.min(range.end);
            }
        }
        if cursor < changed.start {
            next = next.min(changed.start);
        } else if cursor < changed.end {
            next = next.min(changed.end);
        }
        if next <= cursor {
            next = cursor + 1;
        }
        let mut style = span.map_or_default(|(_, style)| *style);
        if changed.start <= cursor && next <= changed.end {
            style.background_color = Some(background);
        }
        if style != HighlightStyle::default() {
            runs.push((cursor..next, style));
        }
        cursor = next;
    }
    runs
}

fn fit(text: &str, range: &Range<usize>) -> Option<Range<usize>> {
    if range.end > text.len()
        || range.start >= range.end
        || !text.is_char_boundary(range.start)
        || !text.is_char_boundary(range.end)
    {
        return None;
    }
    Some(range.clone())
}

#[cfg(test)]
mod tests;
