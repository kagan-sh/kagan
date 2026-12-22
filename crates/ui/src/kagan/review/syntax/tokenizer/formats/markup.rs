use std::collections::HashMap;

use super::{next_nonspace_pos_within, trim_end_range};
use crate::kagan::review::syntax::tokenizer::lex::{
    Token, block_comment_end, byte, count_work, emit, is_ident_start, line_end, nested_end,
    punctuation_or_step, quoted_end, run_end, starts, step, tag_close,
};
use crate::kagan::review::syntax::tokenizer::scan_nested;

fn fence_indent(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut i = start;
    let mut spaces = 0;
    while i < end && bytes[i] == b' ' && spaces < 4 {
        i += 1;
        spaces += 1;
    }
    (spaces < 4 && i < end).then_some(i)
}

fn fence_start(text: &str, start: usize, end: usize) -> Option<(usize, u8, usize, usize)> {
    let bytes = text.as_bytes();
    let begin = fence_indent(bytes, start, end)?;
    if !matches!(bytes[begin], b'`' | b'~') {
        return None;
    }
    let marker = bytes[begin];
    let mut i = begin;
    while i < end && bytes[i] == marker {
        i += 1;
    }
    let count = i - begin;
    (count >= 3).then_some((begin, marker, count, i))
}

fn fence_close(text: &str, start: usize, end: usize, marker: u8, count: usize) -> bool {
    let bytes = text.as_bytes();
    let Some(mut i) = fence_indent(bytes, start, end) else {
        return false;
    };
    let begin = i;
    while i < end && bytes[i] == marker {
        i += 1;
    }
    if i - begin < count {
        return false;
    }
    while i < end && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i == end
}

fn fence_language(info: &str) -> Option<&'static str> {
    let word = info
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
        .next()?
        .to_ascii_lowercase();
    Some(match word.as_str() {
        "rs" | "rust" => "rust",
        "ts" | "typescript" => "typescript",
        "tsx" => "tsx",
        "js" | "javascript" => "javascript",
        "jsx" => "jsx",
        "py" | "python" => "python",
        "go" => "go",
        "c" => "c",
        "cc" | "cpp" | "c++" | "hpp" => "cpp",
        "cs" | "csharp" => "csharp",
        "java" => "java",
        "kt" | "kotlin" => "kotlin",
        "swift" => "swift",
        "zig" => "zig",
        "rb" | "ruby" => "ruby",
        "php" => "php",
        "sh" | "bash" | "shell" | "zsh" => "bash",
        "sql" => "sql",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" | "markdown" => "markdown",
        "html" | "xml" | "svg" => "html",
        "css" | "scss" => "css",
        "diff" | "patch" => "diff",
        "make" | "makefile" => "make",
        "proto" => "proto",
        "graphql" | "gql" => "graphql",
        "ex" | "elixir" => "elixir",
        "lua" => "lua",
        "scala" => "scala",
        _ => return None,
    })
}

#[derive(Default)]
struct LinkState {
    no_close: bool,
    no_paren: bool,
    skip_until: usize,
}

fn markdown_link(
    text: &str,
    start: usize,
    end: usize,
    base: usize,
    out: &mut Vec<Token>,
    links: &mut LinkState,
) -> Option<usize> {
    if links.no_close || links.no_paren || start < links.skip_until {
        return None;
    }
    count_work(end.saturating_sub(start));
    let Some(close_label) = text.get(start + 1..end)?.find(']') else {
        links.no_close = true;
        return None;
    };
    let label_end = start + 1 + close_label;
    let Some(rest) = text.get(label_end + 1..end) else {
        links.skip_until = label_end + 1;
        return None;
    };
    if !rest.starts_with('(') {
        links.skip_until = label_end + 1;
        return None;
    }
    let open_uri = label_end + 1;
    let Some(close_offset) = text.get(open_uri + 1..end).and_then(|rest| rest.find(')')) else {
        links.no_paren = true;
        return None;
    };
    let close_uri = open_uri + 1 + close_offset;
    emit(out, base, start, start + 1, "punctuation.bracket");
    emit(out, base, start + 1, label_end, "link_text");
    emit(out, base, label_end, label_end + 1, "punctuation.bracket");
    emit(out, base, open_uri, open_uri + 1, "punctuation.bracket");
    emit(out, base, open_uri + 1, close_uri, "link_uri");
    emit(out, base, close_uri, close_uri + 1, "punctuation.bracket");
    Some(close_uri + 1)
}

fn backtick_closes(text: &str, start: usize, end: usize) -> HashMap<usize, usize> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut i = start;
    while i < end {
        count_work(1);
        if bytes[i] == b'`' {
            let begin = i;
            while i < end && bytes[i] == b'`' {
                i += 1;
            }
            runs.push((begin, i - begin));
        } else {
            i += 1;
        }
    }
    let mut last = HashMap::new();
    let mut closes = HashMap::new();
    for &(begin, length) in runs.iter().rev() {
        if let Some(&close) = last.get(&length) {
            closes.insert(begin, close);
        }
        last.insert(length, begin);
    }
    closes
}

fn emphasis(text: &str, start: usize, end: usize) -> Option<(&'static str, usize)> {
    let closed = |marker: &str| {
        count_work(end.saturating_sub(start));
        let from = start + marker.len();
        let offset = text.get(from..end)?.find(marker)?;
        Some(from + offset + marker.len())
    };
    if let Some(marker @ ("**" | "__")) = text.get(start..start + 2)
        && let Some(close) = closed(marker)
    {
        return Some(("emphasis.strong", close));
    }
    closed(text.get(start..=start)?).map(|close| ("emphasis", close))
}

fn markdown_inline(text: &str, start: usize, end: usize, base: usize, out: &mut Vec<Token>) {
    let line = &text.as_bytes()[..end];
    let backticks = backtick_closes(text, start, end);
    let mut links = LinkState::default();
    let mut i = start;
    while i < end {
        count_work(1);
        let token = match line[i] {
            b'\\' if i + 1 < end => Some(("string.escape", step(text, i + 1).min(end))),
            b'`' => {
                let run = run_end(line, i, |b| b == b'`') - i;
                let Some(close) = backticks.get(&i) else {
                    i += run;
                    continue;
                };
                Some(("string", close + run))
            }
            b'<' if starts(text, i, "<!--") => {
                count_work(end.saturating_sub(i));
                let close = block_comment_end(&text[..end], i, "<!--", "-->");
                Some(("comment", close))
            }
            b'[' => {
                if let Some(next) = markdown_link(text, i, end, base, out, &mut links) {
                    i = next;
                    continue;
                }
                None
            }
            b'*' | b'_' => emphasis(text, i, end),
            _ => None,
        };
        i = if let Some((name, close)) = token {
            emit(out, base, i, close, name);
            close
        } else {
            step(text, i)
        };
    }
}

fn heading_marker_end(line: &[u8], start: usize) -> Option<usize> {
    let end = run_end(line, start, |b| b == b'#');
    let closed = line.get(end).is_none_or(|b| *b == b' ');
    ((1..=6).contains(&(end - start)) && closed).then_some(end)
}

fn is_thematic_break(line: &[u8]) -> bool {
    line.len() >= 3
        && line.iter().all(|b| matches!(b, b'-' | b'*' | b'_' | b' '))
        && line.iter().any(|b| *b != b' ')
}

fn list_marker_end(line: &[u8], start: usize) -> Option<usize> {
    let digits = run_end(line, start, |b| b.is_ascii_digit());
    let marked = if digits > start {
        matches!(line.get(digits), Some(b'.' | b')'))
    } else {
        matches!(line.get(start), Some(b'-' | b'*' | b'+'))
    };
    (marked && line.get(digits + 1).is_none_or(|b| *b == b' ')).then_some(digits + 1)
}

fn scan_markdown_line(text: &str, start: usize, end: usize, base: usize, out: &mut Vec<Token>) {
    let line = &text.as_bytes()[..end];
    let mut i = run_end(line, start, |b| b == b' ');
    if let Some(marker) = heading_marker_end(line, i) {
        emit(out, base, i, marker, "punctuation.special");
        let title = next_nonspace_pos_within(text, marker, end);
        emit(out, base, title, end, "title");
        return;
    }
    let trimmed = trim_end_range(line, i, end);
    if is_thematic_break(&line[i..trimmed]) {
        emit(out, base, i, trimmed, "punctuation.list_marker");
        return;
    }
    while line.get(i) == Some(&b'>') {
        emit(out, base, i, i + 1, "punctuation.special");
        i += 1;
        if line.get(i) == Some(&b' ') {
            i += 1;
        }
    }
    if let Some(marker) = list_marker_end(line, i) {
        emit(out, base, i, marker, "punctuation.list_marker");
        i = next_nonspace_pos_within(text, marker, end);
    }
    markdown_inline(text, i, end, base, out);
}

pub(crate) fn scan_markdown(text: &str, base: usize, out: &mut Vec<Token>, depth: u8) {
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < text.len() {
        let end = line_end(text, pos);
        if let Some((marker_pos, marker, count, info_start)) = fence_start(text, pos, end) {
            emit(
                out,
                base,
                marker_pos,
                marker_pos + count,
                "punctuation.delimiter",
            );
            let info = text.get(info_start..end).unwrap_or("").trim();
            if !info.is_empty() {
                emit(out, base, info_start, end, "attribute");
            }
            let content_start = (end + 1).min(text.len());
            let mut scan_pos = content_start;
            let mut close_line = None;
            while scan_pos < text.len() {
                let line_stop = line_end(text, scan_pos);
                if fence_close(text, scan_pos, line_stop, marker, count) {
                    close_line = Some((scan_pos, line_stop));
                    break;
                }
                scan_pos = (line_stop + 1).min(text.len());
            }
            let content_end = close_line.map_or(text.len(), |(start, _)| start);
            if content_start < content_end
                && let Some(language) = fence_language(info)
            {
                scan_nested(
                    language,
                    &text[content_start..content_end],
                    base + content_start,
                    out,
                    depth,
                );
            }
            if let Some((close_start, close_end)) = close_line {
                let mut p = close_start;
                while p < close_end && bytes[p] == b' ' {
                    p += 1;
                }
                emit(out, base, p, p + count, "punctuation.delimiter");
                pos = (close_end + 1).min(text.len());
            } else {
                pos = text.len();
            }
            continue;
        }
        scan_markdown_line(text, pos, end, base, out);
        pos = (end + 1).min(text.len());
    }
}

fn scan_html_text(text: &str, start: usize, end: usize, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end {
        count_work(1);
        if bytes[i] == b'&' {
            let limit = (i + 13).min(end);
            count_work(limit.saturating_sub(i));
            if let Some(j) = (i + 1..limit).find(|&j| bytes[j] == b';') {
                emit(out, base, i, j + 1, "string.special");
                i = j + 1;
                continue;
            }
        }
        i = step(text, i);
    }
}

fn html_attrs(text: &str, start: usize, base: usize, out: &mut Vec<Token>) -> (usize, bool) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        if let Some(end) = tag_close(text, i, base, out) {
            return (end, bytes[i] == b'/');
        }
        let (name, end) = match bytes[i] {
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            quote @ (b'"' | b'\'') => ("string", quoted_end(text, i, quote, true)),
            b'=' => ("operator", i + 1),
            b'{' => ("punctuation.bracket", nested_end(text, i, "{", "}")),
            b if is_ident_start(b) || matches!(b, b'@' | b':' | b'.' | b'-' | b'#') => {
                let name_byte = |b: u8| {
                    b.is_ascii_alphanumeric()
                        || b >= 0x80
                        || matches!(b, b'-' | b'_' | b':' | b'.' | b'@' | b'#')
                };
                ("attribute", run_end(bytes, i, name_byte))
            }
            b => {
                i = punctuation_or_step(text, i, b, base, out);
                continue;
            }
        };
        emit(out, base, i, end, name);
        i = end;
    }
    (bytes.len(), false)
}

fn html_declaration(text: &str, i: usize) -> Option<(&'static str, usize)> {
    let (name, open, close) = if starts(text, i, "<!--") {
        ("comment", "<!--", "-->")
    } else if starts(text, i, "<![CDATA[") {
        ("string", "<![CDATA[", "]]>")
    } else if starts(text, i, "<!") || starts(text, i, "<?") {
        ("tag.doctype", "<", ">")
    } else {
        return None;
    };
    Some((name, block_comment_end(text, i, open, close)))
}

fn find_ci(text: &str, from: usize, needle: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let needle = needle.as_bytes();
    let mut i = from;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub(crate) fn scan_html(text: &str, base: usize, out: &mut Vec<Token>, depth: u8) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        count_work(bytes.len().saturating_sub(i));
        let Some(offset) = text.get(i..).and_then(|rest| rest.find('<')) else {
            scan_html_text(text, i, bytes.len(), base, out);
            break;
        };
        if offset > 0 {
            scan_html_text(text, i, i + offset, base, out);
        }
        i += offset;
        if let Some((name, end)) = html_declaration(text, i) {
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        let mut j = i + 1;
        let closing = byte(text, j) == Some(b'/');
        if closing {
            j += 1;
        }
        let name_start = j;
        while j < bytes.len()
            && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_' | b':' | b'.'))
        {
            j += 1;
        }
        if j == name_start || !bytes[name_start].is_ascii_alphabetic() {
            emit(out, base, i, i + 1, "operator");
            i += 1;
            continue;
        }
        let name_end = j;
        let tag_name = text.get(name_start..name_end).unwrap_or("");
        emit(out, base, i, name_start, "punctuation.bracket");
        emit(out, base, name_start, name_end, "tag");
        let (after_tag, self_closing) = html_attrs(text, j, base, out);
        i = after_tag;
        if closing || self_closing {
            continue;
        }
        let embedded = if tag_name.eq_ignore_ascii_case("script") {
            Some("javascript")
        } else if tag_name.eq_ignore_ascii_case("style") {
            Some("css")
        } else {
            None
        };
        let Some(language) = embedded else {
            continue;
        };
        let close = find_ci(text, i, &format!("</{tag_name}"));
        let content_end = close.unwrap_or(bytes.len());
        if i < content_end {
            scan_nested(language, &text[i..content_end], base + i, out, depth);
        }
        i = content_end;
    }
}
