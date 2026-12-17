use std::collections::HashMap;

use super::super::{
    Token, byte, count_work, emit, is_ident_start, line_end, punctuation, quoted_end, scan_nested,
    starts, step,
};
use super::{next_nonspace_pos_within, trim_end_range};

fn fence_start(text: &str, start: usize, end: usize) -> Option<(usize, u8, usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = start;
    let mut spaces = 0;
    while i < end && bytes[i] == b' ' && spaces < 4 {
        i += 1;
        spaces += 1;
    }
    if spaces >= 4 || i >= end || !matches!(bytes[i], b'`' | b'~') {
        return None;
    }
    let marker = bytes[i];
    let begin = i;
    while i < end && bytes[i] == marker {
        i += 1;
    }
    let count = i - begin;
    (count >= 3).then_some((begin, marker, count, i))
}

fn fence_close(text: &str, start: usize, end: usize, marker: u8, count: usize) -> bool {
    let bytes = text.as_bytes();
    let mut i = start;
    let mut spaces = 0;
    while i < end && bytes[i] == b' ' && spaces < 4 {
        i += 1;
        spaces += 1;
    }
    if spaces >= 4 {
        return false;
    }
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

fn markdown_inline(text: &str, start: usize, end: usize, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let backticks = backtick_closes(text, start, end);
    let mut links = LinkState::default();
    let mut i = start;
    while i < end {
        count_work(1);
        let b = bytes[i];
        if b == b'\\' && i + 1 < end {
            let next = step(text, i + 1).min(end);
            emit(out, base, i, next, "string.escape");
            i = next;
            continue;
        }
        if b == b'`' {
            let mut run = 1;
            while i + run < end && bytes[i + run] == b'`' {
                run += 1;
            }
            if let Some(&close) = backticks.get(&i) {
                let close_end = close + run;
                emit(out, base, i, close_end, "string");
                i = close_end;
            } else {
                i += run;
            }
            continue;
        }
        if starts(text, i, "<!--") {
            count_work(end.saturating_sub(i));
            let close = text
                .get(i + 4..end)
                .and_then(|rest| rest.find("-->"))
                .map_or(end, |offset| i + 4 + offset + 3);
            emit(out, base, i, close, "comment");
            i = close;
            continue;
        }
        if b == b'['
            && !links.no_close
            && !links.no_paren
            && i >= links.skip_until
            && let Some(next) = markdown_link(text, i, end, base, out, &mut links)
        {
            i = next;
            continue;
        }
        if starts(text, i, "**") || starts(text, i, "__") {
            count_work(end.saturating_sub(i));
            let marker = &text[i..i + 2];
            if let Some(offset) = text.get(i + 2..end).and_then(|rest| rest.find(marker)) {
                let close_end = i + 2 + offset + 2;
                emit(out, base, i, close_end, "emphasis.strong");
                i = close_end;
                continue;
            }
        }
        if (b == b'*' || b == b'_') && i + 1 < end {
            count_work(end.saturating_sub(i));
            if let Some(offset) = text.get(i + 1..end).and_then(|rest| rest.find(b as char)) {
                let close_end = i + 1 + offset + 1;
                emit(out, base, i, close_end, "emphasis");
                i = close_end;
                continue;
            }
        }
        i = step(text, i);
    }
}

fn scan_markdown_line(text: &str, start: usize, end: usize, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end && bytes[i] == b' ' {
        i += 1;
    }
    if i >= end {
        return;
    }
    if bytes[i] == b'#' {
        let mut j = i;
        while j < end && bytes[j] == b'#' {
            j += 1;
        }
        if j - i <= 6 && (j == end || bytes[j] == b' ') {
            emit(out, base, i, j, "punctuation.special");
            let content_start = next_nonspace_pos_within(text, j, end);
            if content_start < end {
                emit(out, base, content_start, end, "title");
            }
            return;
        }
    }
    let trimmed = trim_end_range(bytes, i, end);
    let rule = &bytes[i..trimmed];
    if rule.len() >= 3
        && rule
            .iter()
            .all(|&b| b == b'-' || b == b'*' || b == b'_' || b == b' ')
        && rule.iter().any(|&b| b != b' ')
    {
        emit(out, base, i, trimmed, "punctuation.list_marker");
        return;
    }
    while i < end && bytes[i] == b'>' {
        emit(out, base, i, i + 1, "punctuation.special");
        i += 1;
        if i < end && bytes[i] == b' ' {
            i += 1;
        }
    }
    if i < end && matches!(bytes[i], b'-' | b'*' | b'+') && (i + 1 == end || bytes[i + 1] == b' ') {
        emit(out, base, i, i + 1, "punctuation.list_marker");
        i += 1;
        i = next_nonspace_pos_within(text, i, end);
    } else if i < end && bytes[i].is_ascii_digit() {
        let mut j = i;
        while j < end && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j < end && matches!(bytes[j], b'.' | b')') && (j + 1 == end || bytes[j + 1] == b' ') {
            emit(out, base, i, j + 1, "punctuation.list_marker");
            i = next_nonspace_pos_within(text, j + 1, end);
        }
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
            let content_start = if end < text.len() {
                end + 1
            } else {
                text.len()
            };
            let mut scan_pos = content_start;
            let mut close_line = None;
            while scan_pos < text.len() {
                let line_stop = line_end(text, scan_pos);
                if fence_close(text, scan_pos, line_stop, marker, count) {
                    close_line = Some((scan_pos, line_stop));
                    break;
                }
                scan_pos = if line_stop < text.len() {
                    line_stop + 1
                } else {
                    text.len()
                };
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
                pos = if close_end < text.len() {
                    close_end + 1
                } else {
                    text.len()
                };
            } else {
                pos = text.len();
            }
            continue;
        }
        scan_markdown_line(text, pos, end, base, out);
        pos = if end < text.len() {
            end + 1
        } else {
            text.len()
        };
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
        if starts(text, i, "/>") {
            emit(out, base, i, i + 2, "punctuation.bracket");
            return (i + 2, true);
        }
        if bytes[i] == b'>' {
            emit(out, base, i, i + 1, "punctuation.bracket");
            return (i + 1, false);
        }
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let end = quoted_end(text, i, bytes[i], true);
            emit(out, base, i, end, "string");
            i = end;
            continue;
        }
        if bytes[i] == b'=' {
            emit(out, base, i, i + 1, "operator");
            i += 1;
            continue;
        }
        if bytes[i] == b'{' {
            let mut depth = 1usize;
            let begin = i;
            i += 1;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'{' {
                    depth += 1;
                } else if bytes[i] == b'}' {
                    depth -= 1;
                }
                i = step(text, i);
            }
            emit(out, base, begin, i, "punctuation.bracket");
            continue;
        }
        if is_ident_start(bytes[i]) || matches!(bytes[i], b'@' | b':' | b'.' | b'-' | b'#') {
            let begin = i;
            while i < bytes.len() {
                let c = bytes[i];
                if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':' | b'.' | b'@' | b'#')
                {
                    i += 1;
                } else if c >= 0x80 {
                    i = step(text, i);
                } else {
                    break;
                }
            }
            emit(out, base, begin, i, "attribute");
            continue;
        }
        if let Some((name, end)) = punctuation(text, i, bytes[i]) {
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        i = step(text, i);
    }
    (bytes.len(), false)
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
        if starts(text, i, "<!--") {
            let end = text
                .get(i + 4..)
                .and_then(|rest| rest.find("-->"))
                .map_or(bytes.len(), |offset| i + 4 + offset + 3);
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if starts(text, i, "<![CDATA[") {
            let end = text
                .get(i + 9..)
                .and_then(|rest| rest.find("]]>"))
                .map_or(bytes.len(), |offset| i + 9 + offset + 3);
            emit(out, base, i, end, "string");
            i = end;
            continue;
        }
        if starts(text, i, "<!") || starts(text, i, "<?") {
            let end = text
                .get(i..)
                .and_then(|rest| rest.find('>'))
                .map_or(bytes.len(), |offset| i + offset + 1);
            emit(out, base, i, end, "tag.doctype");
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
