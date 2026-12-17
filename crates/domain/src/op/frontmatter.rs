use serde_json::{Map, Value};

mod flow;
mod scalar;

use scalar::{
    find_quote_close, fold_quoted, parse_double_quoted, parse_plain_scalar, parse_single_quoted,
    strip_plain_comment,
};

pub(super) const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {kind}")]
pub(super) struct FrontmatterError {
    pub(super) line: usize,
    pub(super) kind: String,
}

impl FrontmatterError {
    fn at(line: usize, kind: impl Into<String>) -> Self {
        Self {
            line: line + 1,
            kind: kind.into(),
        }
    }
}

pub(super) fn parse(input: &str) -> Result<Value, FrontmatterError> {
    let input = input.strip_suffix('\n').unwrap_or(input);
    let lines: Vec<&str> = input.split('\n').collect();
    let mut parser = Parser { lines, pos: 0 };
    parser.skip_ignored();
    if parser.pos >= parser.lines.len() {
        return Ok(Value::Null);
    }
    let (indent, _) = line_info(parser.lines[parser.pos], parser.pos)?;
    let value = parser.parse_block(indent, 0)?;
    parser.skip_ignored();
    if parser.pos < parser.lines.len() {
        return Err(FrontmatterError::at(
            parser.pos,
            "unexpected trailing content",
        ));
    }
    Ok(value)
}

struct Parser<'a> {
    lines: Vec<&'a str>,
    pos: usize,
}

impl Parser<'_> {
    fn skip_ignored(&mut self) {
        while self.pos < self.lines.len() {
            let line = self.lines[self.pos];
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_block(&mut self, indent: usize, depth: usize) -> Result<Value, FrontmatterError> {
        let line_no = self.pos;
        check_depth(depth, line_no)?;
        let line = self
            .lines
            .get(line_no)
            .ok_or_else(|| FrontmatterError::at(line_no, "unexpected end of input"))?;
        let (at, content) = line_info(line, line_no)?;
        if at != indent {
            return Err(FrontmatterError::at(line_no, "bad indentation"));
        }
        if is_seq_item(content) {
            return self.parse_sequence(indent, depth);
        }
        if split_key_value(content, line_no)?.is_some() {
            return self.parse_mapping(indent, depth);
        }
        self.pos += 1;
        self.parse_scalar(content, line_no, indent)
    }

    fn parse_mapping(&mut self, indent: usize, depth: usize) -> Result<Value, FrontmatterError> {
        let line_no = self.pos;
        let line = self.lines[line_no];
        let (_, content) = line_info(line, line_no)?;
        let (key, rest) = split_key_value(content, line_no)?
            .ok_or_else(|| FrontmatterError::at(line_no, "expected a mapping entry"))?;
        self.pos += 1;
        let mut map = Map::new();
        let value = self.parse_mapping_value(indent, rest, depth, line_no)?;
        insert(&mut map, key, value, line_no)?;
        self.parse_mapping_tail(indent, map, depth)
    }

    fn parse_mapping_tail(
        &mut self,
        indent: usize,
        mut map: Map<String, Value>,
        depth: usize,
    ) -> Result<Value, FrontmatterError> {
        loop {
            self.skip_ignored();
            let Some(line) = self.lines.get(self.pos) else {
                break;
            };
            let line_no = self.pos;
            let (at, content) = line_info(line, line_no)?;
            if at < indent {
                break;
            }
            if at > indent || is_seq_item(content) {
                return Err(FrontmatterError::at(
                    line_no,
                    "unexpected indentation in mapping",
                ));
            }
            let (key, rest) = split_key_value(content, line_no)?
                .ok_or_else(|| FrontmatterError::at(line_no, "expected a mapping entry"))?;
            self.pos += 1;
            let value = self.parse_mapping_value(indent, rest, depth, line_no)?;
            insert(&mut map, key, value, line_no)?;
        }
        Ok(Value::Object(map))
    }

    fn parse_mapping_value(
        &mut self,
        indent: usize,
        rest: &str,
        depth: usize,
        line_no: usize,
    ) -> Result<Value, FrontmatterError> {
        check_depth(depth, line_no)?;
        let rest = rest.trim_start_matches([' ', '\t']);
        if rest.is_empty() || rest.starts_with('#') {
            self.skip_ignored();
            let Some(line) = self.lines.get(self.pos) else {
                return Ok(Value::Null);
            };
            let next_line = self.pos;
            let (at, content) = line_info(line, next_line)?;
            if at > indent {
                return self.parse_block(at, depth + 1);
            }
            if at == indent && is_seq_item(content) {
                return self.parse_sequence(indent, depth + 1);
            }
            return Ok(Value::Null);
        }
        if rest.starts_with('|') || rest.starts_with('>') {
            return self.parse_block_scalar(indent, rest, line_no);
        }
        self.parse_scalar(rest, line_no, indent + 1)
    }

    fn parse_scalar(
        &mut self,
        text: &str,
        start_line: usize,
        min_indent: usize,
    ) -> Result<Value, FrontmatterError> {
        let text = text.trim_start_matches([' ', '\t']);
        if text.is_empty() || text.starts_with('#') {
            return Ok(Value::Null);
        }
        match text.as_bytes()[0] {
            b'\'' | b'"' => self.parse_quoted_scalar(text, start_line, min_indent),
            b'[' | b'{' => parse_inline(text, start_line),
            _ => self.parse_plain_multiline(text, start_line, min_indent),
        }
    }

    fn parse_plain_multiline(
        &mut self,
        text: &str,
        start_line: usize,
        min_indent: usize,
    ) -> Result<Value, FrontmatterError> {
        let mut out = strip_plain_comment(text).trim_end().to_owned();
        let mut index = self.pos;
        let mut consumed_to = self.pos;
        let mut blanks = 0usize;
        while index < self.lines.len() {
            let line = self.lines[index];
            if line.trim().is_empty() {
                blanks += 1;
                index += 1;
                continue;
            }
            let (at, content) = line_info(line, index)?;
            if at < min_indent || content.starts_with('#') {
                break;
            }
            if split_key_value(content, index)?.is_some() || is_seq_item(content) {
                return Err(FrontmatterError::at(
                    index,
                    "unexpected indentation in mapping",
                ));
            }
            let piece = strip_plain_comment(content).trim_end();
            if piece.is_empty() {
                break;
            }
            if blanks == 0 {
                out.push(' ');
            } else {
                for _ in 0..blanks {
                    out.push('\n');
                }
            }
            out.push_str(piece);
            blanks = 0;
            consumed_to = index + 1;
            index += 1;
        }
        self.pos = consumed_to;
        parse_plain_scalar(&out, start_line)
    }

    fn parse_quoted_scalar(
        &mut self,
        text: &str,
        start_line: usize,
        min_indent: usize,
    ) -> Result<Value, FrontmatterError> {
        let quote = text.as_bytes()[0];
        let unterminated = if quote == b'\'' {
            "unterminated single-quoted string"
        } else {
            "unterminated double-quoted string"
        };
        let mut raw = text.to_owned();
        let mut last_line = start_line;
        loop {
            if let Some(close) = find_quote_close(&raw, quote) {
                ensure_trailing(&raw[close + 1..], last_line)?;
                let folded = fold_quoted(&raw[1..close], quote);
                let mut quoted = String::with_capacity(folded.len() + 2);
                quoted.push(quote as char);
                quoted.push_str(&folded);
                quoted.push(quote as char);
                let value = if quote == b'\'' {
                    parse_single_quoted(&quoted, start_line)?.0
                } else {
                    parse_double_quoted(&quoted, start_line)?.0
                };
                self.pos = last_line + 1;
                return Ok(Value::String(value));
            }
            let next_line = last_line + 1;
            let Some(line) = self.lines.get(next_line) else {
                return Err(FrontmatterError::at(start_line, unterminated));
            };
            if !line.trim().is_empty() {
                let (at, _) = line_info(line, next_line)?;
                if at < min_indent {
                    return Err(FrontmatterError::at(start_line, unterminated));
                }
            }
            raw.push('\n');
            raw.push_str(line);
            last_line = next_line;
        }
    }

    fn parse_block_scalar(
        &mut self,
        indent: usize,
        rest: &str,
        line_no: usize,
    ) -> Result<Value, FrontmatterError> {
        let folded = rest.starts_with('>');
        let token = rest.split_whitespace().next().unwrap_or("");
        let trailing = rest[token.len()..].trim_start();
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return Err(FrontmatterError::at(line_no, "invalid block scalar header"));
        }
        let mut strip = false;
        let mut keep = false;
        let mut explicit = None;
        for byte in token[1..].bytes() {
            match byte {
                b'-' if !strip && !keep => strip = true,
                b'+' if !strip && !keep => keep = true,
                b'1'..=b'9' if explicit.is_none() => explicit = Some(usize::from(byte - b'0')),
                _ => {
                    return Err(FrontmatterError::at(line_no, "invalid block scalar header"));
                }
            }
        }
        let mut content: Vec<String> = Vec::new();
        let mut pending_blanks = 0;
        let mut block_indent = explicit.map(|digit| indent + digit);
        while self.pos < self.lines.len() {
            let raw = self.lines[self.pos];
            let spaces = raw.bytes().take_while(|byte| *byte == b' ').count();
            let tail = &raw[spaces..];
            if tail.trim().is_empty() {
                if block_indent.is_some() {
                    content.push(String::new());
                } else {
                    pending_blanks += 1;
                }
                self.pos += 1;
                continue;
            }
            if block_indent.is_none() {
                if spaces <= indent {
                    break;
                }
                block_indent = Some(spaces);
                for _ in 0..pending_blanks {
                    content.push(String::new());
                }
                pending_blanks = 0;
            }
            let block_indent = block_indent.unwrap_or(spaces);
            if spaces < block_indent {
                if spaces <= indent {
                    break;
                }
                return Err(FrontmatterError::at(
                    self.pos,
                    "bad indentation in block scalar",
                ));
            }
            content.push(raw[block_indent..].to_owned());
            self.pos += 1;
        }
        let value = if folded {
            fold_lines(&content)
        } else {
            content.join("\n")
        };
        if !content.iter().any(|line| !line.is_empty()) {
            return Ok(Value::String(String::new()));
        }
        let mut value = value;
        value.push('\n');
        let chomped = if strip {
            value.trim_end_matches('\n').to_owned()
        } else if keep {
            value
        } else {
            format!("{}\n", value.trim_end_matches('\n'))
        };
        Ok(Value::String(chomped))
    }

    fn parse_sequence(&mut self, indent: usize, depth: usize) -> Result<Value, FrontmatterError> {
        let line_no = self.pos;
        check_depth(depth, line_no)?;
        let mut items = Vec::new();
        loop {
            self.skip_ignored();
            let Some(line) = self.lines.get(self.pos) else {
                break;
            };
            let line_no = self.pos;
            let (at, content) = line_info(line, line_no)?;
            if at < indent {
                break;
            }
            if at > indent {
                return Err(FrontmatterError::at(
                    line_no,
                    "unexpected indentation in sequence",
                ));
            }
            if !is_seq_item(content) {
                break;
            }
            let after = content[1..].trim_start_matches([' ', '\t']);
            let column = indent + (content.len() - after.len());
            self.pos += 1;
            let value = if after.is_empty() || after.starts_with('#') {
                self.parse_nested_value(indent, depth)?
            } else if after.starts_with('|') || after.starts_with('>') {
                self.parse_block_scalar(indent, after, line_no)?
            } else if let Some((key, rest)) = split_key_value(after, line_no)? {
                let mut map = Map::new();
                let value = self.parse_mapping_value(column, rest, depth + 1, line_no)?;
                insert(&mut map, key, value, line_no)?;
                self.parse_mapping_tail(column, map, depth + 1)?
            } else {
                self.parse_scalar(after, line_no, indent + 1)?
            };
            items.push(value);
        }
        Ok(Value::Array(items))
    }

    fn parse_nested_value(
        &mut self,
        indent: usize,
        depth: usize,
    ) -> Result<Value, FrontmatterError> {
        check_depth(depth, self.pos)?;
        self.skip_ignored();
        let Some(line) = self.lines.get(self.pos) else {
            return Ok(Value::Null);
        };
        let line_no = self.pos;
        let (at, _) = line_info(line, line_no)?;
        if at > indent {
            self.parse_block(at, depth + 1)
        } else {
            Ok(Value::Null)
        }
    }
}

pub(super) fn check_depth(depth: usize, line: usize) -> Result<(), FrontmatterError> {
    if depth > MAX_DEPTH {
        Err(FrontmatterError::at(
            line,
            "frontmatter nesting is too deep",
        ))
    } else {
        Ok(())
    }
}

fn line_info(line: &str, line_no: usize) -> Result<(usize, &str), FrontmatterError> {
    let spaces = line.bytes().take_while(|byte| *byte == b' ').count();
    if line.as_bytes().get(spaces) == Some(&b'\t') {
        return Err(FrontmatterError::at(
            line_no,
            "tab indentation is not allowed",
        ));
    }
    Ok((spaces, &line[spaces..]))
}

fn is_seq_item(content: &str) -> bool {
    content == "-"
        || content
            .strip_prefix('-')
            .is_some_and(|rest| rest.starts_with([' ', '\t']))
}

fn split_key_value(
    content: &str,
    line_no: usize,
) -> Result<Option<(String, &str)>, FrontmatterError> {
    if content.starts_with(['[', '{']) {
        return Ok(None);
    }
    if content.starts_with('\'') || content.starts_with('"') {
        let parsed = if content.starts_with('\'') {
            parse_single_quoted(content, line_no)
        } else {
            parse_double_quoted(content, line_no)
        };
        let Ok((key, end)) = parsed else {
            return Ok(None);
        };
        let after = content[end..].trim_start_matches([' ', '\t']);
        let Some(rest) = after.strip_prefix(':') else {
            return Ok(None);
        };
        return Ok(Some((key, rest)));
    }
    for (index, byte) in content.bytes().enumerate() {
        if byte == b'#' && (index == 0 || matches!(content.as_bytes()[index - 1], b' ' | b'\t')) {
            break;
        }
        if byte != b':' {
            continue;
        }
        let next = content.as_bytes().get(index + 1);
        if next.is_none_or(|byte| matches!(byte, b' ' | b'\t')) {
            let key = content[..index].trim_end();
            if key.is_empty() {
                return Err(FrontmatterError::at(line_no, "empty mapping key"));
            }
            return Ok(Some((key.to_owned(), &content[index + 1..])));
        }
    }
    Ok(None)
}

pub(super) fn insert(
    map: &mut Map<String, Value>,
    key: String,
    value: Value,
    line_no: usize,
) -> Result<(), FrontmatterError> {
    if map.contains_key(&key) {
        return Err(FrontmatterError::at(
            line_no,
            format!("duplicate key {key}"),
        ));
    }
    map.insert(key, value);
    Ok(())
}

fn parse_inline(rest: &str, line_no: usize) -> Result<Value, FrontmatterError> {
    let text = rest.trim_start_matches([' ', '\t']);
    if text.is_empty() || text.starts_with('#') {
        return Ok(Value::Null);
    }
    match text.as_bytes()[0] {
        b'\'' => {
            let (value, end) = parse_single_quoted(text, line_no)?;
            ensure_trailing(&text[end..], line_no)?;
            Ok(Value::String(value))
        }
        b'"' => {
            let (value, end) = parse_double_quoted(text, line_no)?;
            ensure_trailing(&text[end..], line_no)?;
            Ok(Value::String(value))
        }
        b'[' | b'{' => {
            let (value, end) = flow::parse_value(text, 0, 0, line_no)?;
            ensure_trailing(&text[end..], line_no)?;
            Ok(value)
        }
        _ => {
            let plain = strip_plain_comment(text).trim_end();
            if plain.is_empty() {
                return Ok(Value::Null);
            }
            parse_plain_scalar(plain, line_no)
        }
    }
}

fn ensure_trailing(rest: &str, line_no: usize) -> Result<(), FrontmatterError> {
    let rest = rest.trim_start_matches([' ', '\t']);
    if rest.is_empty() || rest.starts_with('#') {
        Ok(())
    } else {
        Err(FrontmatterError::at(
            line_no,
            "unexpected characters after value",
        ))
    }
}

fn fold_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let previous = &lines[index - 1];
            let more = previous.starts_with(' ') || line.starts_with(' ');
            if !previous.is_empty() && !line.is_empty() && !more {
                out.push(' ');
            } else {
                out.push('\n');
            }
        }
        out.push_str(line);
    }
    out
}
