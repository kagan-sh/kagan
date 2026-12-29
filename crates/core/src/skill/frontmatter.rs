use serde_json::{Map, Value};

#[derive(Debug, thiserror::Error)]
#[error("line {line}: {kind}")]
pub(super) struct FrontmatterError {
    pub(super) line: usize,
    pub(super) kind: String,
}

fn e(line: usize, kind: impl Into<String>) -> FrontmatterError {
    FrontmatterError {
        line: line + 1,
        kind: kind.into(),
    }
}

type R<T> = Result<T, FrontmatterError>;

pub(super) fn parse(input: &str) -> R<Value> {
    let input = input.strip_suffix('\n').unwrap_or(input);
    let mut p = Parser {
        lines: input.split('\n').collect(),
        pos: 0,
    };
    let mut map = Map::new();
    loop {
        while p.lines.get(p.pos).is_some_and(|line| {
            let t = line.trim();
            t.is_empty() || t.starts_with('#')
        }) {
            p.pos += 1;
        }
        let Some(&line) = p.lines.get(p.pos) else {
            break;
        };
        let n = p.pos;
        let (indent, content) = line_info(line, n)?;
        if indent != 0 {
            return Err(e(n, "unexpected indentation in mapping"));
        }
        let Some((key, rest)) = split_key(content) else {
            return Err(e(n, "expected a mapping entry"));
        };
        if key.is_empty() {
            return Err(e(n, "empty mapping key"));
        }
        if map.contains_key(key) {
            return Err(e(n, format!("duplicate key {key}")));
        }
        p.pos += 1;
        let value = p.value(rest, n)?;
        map.insert(key.to_owned(), value);
    }
    Ok(Value::Object(map))
}

struct Parser<'a> {
    lines: Vec<&'a str>,
    pos: usize,
}

impl Parser<'_> {
    fn value(&mut self, rest: &str, line_no: usize) -> R<Value> {
        let rest = rest.trim_start_matches([' ', '\t']);
        if rest.is_empty() || rest.starts_with('#') {
            while self
                .lines
                .get(self.pos)
                .is_some_and(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            {
                self.pos += 1;
            }
            let Some(&line) = self.lines.get(self.pos) else {
                return Ok(Value::Null);
            };
            let (at, content) = line_info(line, self.pos)?;
            if is_nested(content) {
                while let Some(&l) = self.lines.get(self.pos) {
                    if !l.trim().is_empty() {
                        let (at, text) = line_info(l, self.pos)?;
                        if at == 0 && !text.starts_with('#') && !is_sequence_item(text) {
                            break;
                        }
                    }
                    self.pos += 1;
                }
                return Ok(Value::Null);
            }
            let start = self.pos;
            self.pos += 1;
            if content.starts_with('|') || content.starts_with('>') {
                return self.block(content, start, at);
            }
            return self.scalar(content, start, at);
        }
        if rest.starts_with('|') || rest.starts_with('>') {
            return self.block(rest, line_no, 0);
        }
        self.scalar(rest, line_no, 1)
    }

    fn scalar(&mut self, text: &str, line_no: usize, min_indent: usize) -> R<Value> {
        let text = text.trim_start_matches([' ', '\t']);
        if text.is_empty() || text.starts_with('#') {
            return Ok(Value::Null);
        }
        match text.as_bytes()[0] {
            b'\'' | b'"' => self.quoted(text, line_no),
            b'&' | b'*' => Err(e(line_no, "anchors are not supported")),
            b'[' | b'{' => Ok(Value::Null),
            _ => {
                let mut out = strip_comment(text).trim_end().to_owned();
                let mut blanks = 0usize;
                while let Some(&line) = self.lines.get(self.pos) {
                    if line.trim().is_empty() {
                        blanks += 1;
                        self.pos += 1;
                        continue;
                    }
                    let (at, content) = line_info(line, self.pos)?;
                    if at < min_indent || content.starts_with('#') {
                        break;
                    }
                    if split_key(content).is_some()
                        || (content.starts_with(['{', '['])
                            && (content.contains(": ") || content.ends_with(':')))
                    {
                        return Err(e(self.pos, "unexpected indentation in mapping"));
                    }
                    if blanks > 0 {
                        out.push_str(&"\n".repeat(blanks));
                    } else {
                        out.push(' ');
                    }
                    out.push_str(strip_comment(content).trim_end());
                    blanks = 0;
                    self.pos += 1;
                }
                plain(&out, line_no)
            }
        }
    }

    fn quoted(&mut self, text: &str, start_line: usize) -> R<Value> {
        let quote = text.as_bytes()[0];
        let name = if quote == b'\'' { "single" } else { "double" };
        let mut raw = text.to_owned();
        let mut last = start_line;
        let close = loop {
            if let Some(end) = quote_close(&raw, quote) {
                let rest = raw[end + 1..].trim_start_matches([' ', '\t']);
                if !rest.is_empty() && !rest.starts_with('#') {
                    return Err(e(last, "unexpected characters after value"));
                }
                break end;
            }
            let next = last + 1;
            let Some(line) = self.lines.get(next) else {
                return Err(e(start_line, format!("unterminated {name}-quoted string")));
            };
            if !line.trim().is_empty() {
                line_info(line, next)?;
            }
            raw.push('\n');
            raw.push_str(line);
            last = next;
        };
        let value = unquote(&raw[1..close], quote, start_line)?;
        self.pos = last + 1;
        Ok(Value::String(value))
    }

    fn block(&mut self, rest: &str, line_no: usize, indent: usize) -> R<Value> {
        let folded = rest.starts_with('>');
        let token = rest.split_whitespace().next().unwrap_or("");
        let trailing = rest[token.len()..].trim_start();
        if (!trailing.is_empty() && !trailing.starts_with('#'))
            || token[1..].chars().any(|c| !matches!(c, '-' | '+'))
        {
            return Err(e(line_no, "invalid block scalar header"));
        }
        let (strip, keep) = (token.contains('-'), token.contains('+'));
        let mut content: Vec<String> = Vec::new();
        let mut base = None;
        while let Some(&raw) = self.lines.get(self.pos) {
            let spaces = raw.bytes().take_while(|b| *b == b' ').count();
            if raw[spaces..].trim().is_empty() {
                content.push(String::new());
                self.pos += 1;
                continue;
            }
            if spaces <= indent {
                break;
            }
            let base = *base.get_or_insert(spaces);
            if spaces < base {
                return Err(e(self.pos, "bad indentation in block scalar"));
            }
            content.push(raw[base..].to_owned());
            self.pos += 1;
        }
        if !content.iter().any(|l| !l.is_empty()) {
            return Ok(Value::String(String::new()));
        }
        let mut value = if folded {
            fold_lines(&content)
        } else {
            content.join("\n")
        };
        value.push('\n');
        let value = if strip {
            value.trim_end_matches('\n').to_owned()
        } else if keep {
            value
        } else {
            format!("{}\n", value.trim_end_matches('\n'))
        };
        Ok(Value::String(value))
    }
}

fn is_sequence_item(content: &str) -> bool {
    content == "-"
        || content
            .strip_prefix('-')
            .is_some_and(|s| s.starts_with([' ', '\t']))
}

fn is_nested(content: &str) -> bool {
    is_sequence_item(content) || content.starts_with(['[', '{']) || split_key(content).is_some()
}

fn line_info(line: &str, line_no: usize) -> R<(usize, &str)> {
    let spaces = line.bytes().take_while(|b| *b == b' ').count();
    if line.as_bytes().get(spaces) == Some(&b'\t') {
        return Err(e(line_no, "tab indentation is not allowed"));
    }
    Ok((spaces, &line[spaces..]))
}

fn split_key(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    if let Some(quote) = trimmed.chars().next().filter(|c| matches!(c, '\'' | '"')) {
        let body = &trimmed[1..];
        let close = quote_close(trimmed, quote as u8)?;
        let rest = body[close..]
            .trim_start_matches([' ', '\t'])
            .strip_prefix(':')?;
        return Some((&body[..close - 1], rest));
    }
    let prefix = strip_comment(line);
    prefix
        .match_indices(':')
        .find(|&(i, _)| {
            prefix
                .as_bytes()
                .get(i + 1)
                .is_none_or(|b| matches!(b, b' ' | b'\t'))
        })
        .map(|(i, _)| (line[..i].trim_end(), &line[i + 1..]))
}

fn strip_comment(text: &str) -> &str {
    text.match_indices('#')
        .find(|&(i, _)| i == 0 || matches!(text.as_bytes()[i - 1], b' ' | b'\t'))
        .map_or(text, |(i, _)| &text[..i])
}

fn plain(text: &str, line_no: usize) -> R<Value> {
    let first = text.bytes().next().unwrap_or(0);
    if matches!(first, b'&' | b'*') {
        return Err(e(line_no, "anchors are not supported"));
    }
    if matches!(first, b'!' | b'%' | b'@' | b'`' | b'|' | b'>') {
        return Err(e(line_no, "unsupported YAML indicator"));
    }
    for (words, value) in [
        ("null Null NULL ~", Value::Null),
        ("true True TRUE", Value::Bool(true)),
        ("false False FALSE", Value::Bool(false)),
    ] {
        if words.split(' ').any(|word| word == text) {
            return Ok(value);
        }
    }
    if let Ok(value @ Value::Number(_)) = serde_json::from_str::<Value>(text) {
        return Ok(value);
    }
    Ok(Value::String(text.to_owned()))
}

fn quote_close(text: &str, quote: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        if bytes[at] == quote {
            if quote == b'\'' && bytes.get(at + 1) == Some(&b'\'') {
                at += 2;
                continue;
            }
            return Some(at);
        }
        at += usize::from(quote == b'"' && bytes[at] == b'\\') + 1;
    }
    None
}

fn fold_break(out: &mut String, count: usize, escaped: bool) {
    if count == 0 {
        return;
    }
    if count == 1 && !escaped {
        out.push(' ');
    } else {
        out.extend(std::iter::repeat_n('\n', count - 1));
    }
}

fn unquote(body: &str, quote: u8, start_line: usize) -> R<String> {
    let double = quote == b'"';
    let raw: Vec<&str> = body.split('\n').collect();
    let (mut out, mut count, mut escaped) = (String::new(), 0usize, false);
    let mut prev_escaped = false;
    for (index, line) in raw.iter().enumerate() {
        let line_no = start_line + index;
        let text = if index > 0 {
            line.trim_start_matches([' ', '\t'])
        } else {
            *line
        };
        let text = if index + 1 < raw.len() {
            text.trim_end_matches([' ', '\t'])
        } else {
            text
        };
        let bytes = text.as_bytes();
        let mut decoded = String::new();
        let mut at = 0usize;
        let mut line_escaped = false;
        while at < bytes.len() {
            let byte = bytes[at];
            if !double && byte == b'\'' && bytes.get(at + 1) == Some(&b'\'') {
                decoded.push('\'');
                at += 2;
            } else if double && byte == b'\\' {
                let Some(&esc) = bytes.get(at + 1) else {
                    if index + 1 < raw.len() {
                        line_escaped = true;
                        break;
                    }
                    return Err(e(line_no, "unterminated escape sequence"));
                };
                let (c, next) = escape(esc, bytes, at + 2, line_no)?;
                decoded.push(c);
                at = next;
            } else if let Some(c) = text[at..].chars().next() {
                decoded.push(c);
                at += c.len_utf8();
            } else {
                break;
            }
        }
        if line_escaped {
            let len = decoded.trim_end_matches([' ', '\t']).len();
            decoded.truncate(len);
        }
        if index > 0 {
            if count == 0 {
                count = 1;
                escaped = prev_escaped;
            } else {
                count += 1;
            }
        }
        if !decoded.is_empty() {
            fold_break(&mut out, count, escaped);
            count = 0;
            escaped = false;
            out.push_str(&decoded);
        }
        prev_escaped = line_escaped;
    }
    fold_break(&mut out, count, escaped);
    Ok(out)
}

fn escape(esc: u8, bytes: &[u8], start: usize, line: usize) -> R<(char, usize)> {
    let simple = match esc {
        b't' | b'\t' => Some('\t'),
        b'n' => Some('\n'),
        b'r' => Some('\r'),
        b' ' => Some(' '),
        b'"' => Some('"'),
        b'/' => Some('/'),
        b'\\' => Some('\\'),
        _ => None,
    };
    if let Some(c) = simple {
        return Ok((c, start));
    }
    let width = match esc {
        b'x' => 2,
        b'u' => 4,
        b'U' => 8,
        _ => return Err(e(line, "invalid escape sequence")),
    };
    let Some(slice) = bytes.get(start..start + width) else {
        return Err(e(line, "incomplete escape sequence"));
    };
    let code = std::str::from_utf8(slice)
        .ok()
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .ok_or_else(|| e(line, "invalid hex escape"))?;
    let c = char::from_u32(code).ok_or_else(|| e(line, "invalid unicode escape"))?;
    Ok((c, start + width))
}

fn fold_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let previous = &lines[index - 1];
            if !previous.is_empty()
                && !line.is_empty()
                && !previous.starts_with(' ')
                && !line.starts_with(' ')
            {
                out.push(' ');
            } else {
                out.push('\n');
            }
        }
        out.push_str(line);
    }
    out
}
