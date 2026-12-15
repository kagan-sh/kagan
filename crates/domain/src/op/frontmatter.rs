use serde_json::{Map, Number, Value};

mod flow;

const MAX_DEPTH: usize = 128;

pub(super) fn parse(input: &str) -> Result<Value, String> {
    let input = input.strip_suffix('\n').unwrap_or(input);
    let lines: Vec<&str> = input.split('\n').collect();
    let mut parser = Parser { lines, pos: 0 };
    parser.skip_ignored();
    if parser.pos >= parser.lines.len() {
        return Ok(Value::Null);
    }
    let (indent, _) = line_info(parser.lines[parser.pos])?;
    let value = parser.parse_block(indent, 0)?;
    parser.skip_ignored();
    if parser.pos < parser.lines.len() {
        return Err("unexpected trailing content".into());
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

    fn parse_block(&mut self, indent: usize, depth: usize) -> Result<Value, String> {
        check_depth(depth)?;
        let line = self.lines.get(self.pos).ok_or("unexpected end of input")?;
        let (at, content) = line_info(line)?;
        if at != indent {
            return Err("bad indentation".into());
        }
        if is_seq_item(content) {
            return self.parse_sequence(indent, depth);
        }
        if split_key_value(content)?.is_some() {
            return self.parse_mapping(indent, depth);
        }
        self.pos += 1;
        parse_inline(content)
    }

    fn parse_mapping(&mut self, indent: usize, depth: usize) -> Result<Value, String> {
        let line = self.lines[self.pos];
        let (_, content) = line_info(line)?;
        let (key, rest) = split_key_value(content)?.ok_or("expected a mapping entry")?;
        self.pos += 1;
        let mut map = Map::new();
        let value = self.parse_mapping_value(indent, rest, depth)?;
        insert(&mut map, key, value)?;
        self.parse_mapping_tail(indent, map, depth)
    }

    fn parse_mapping_tail(
        &mut self,
        indent: usize,
        mut map: Map<String, Value>,
        depth: usize,
    ) -> Result<Value, String> {
        loop {
            self.skip_ignored();
            let Some(line) = self.lines.get(self.pos) else {
                break;
            };
            let (at, content) = line_info(line)?;
            if at < indent {
                break;
            }
            if at > indent || is_seq_item(content) {
                return Err("unexpected indentation in mapping".into());
            }
            let (key, rest) = split_key_value(content)?.ok_or("expected a mapping entry")?;
            self.pos += 1;
            let value = self.parse_mapping_value(indent, rest, depth)?;
            insert(&mut map, key, value)?;
        }
        Ok(Value::Object(map))
    }

    fn parse_mapping_value(
        &mut self,
        indent: usize,
        rest: &str,
        depth: usize,
    ) -> Result<Value, String> {
        check_depth(depth)?;
        let rest = rest.trim_start_matches([' ', '\t']);
        if rest.is_empty() || rest.starts_with('#') {
            self.skip_ignored();
            let Some(line) = self.lines.get(self.pos) else {
                return Ok(Value::Null);
            };
            let (at, content) = line_info(line)?;
            if at > indent {
                return self.parse_block(at, depth + 1);
            }
            if at == indent && is_seq_item(content) {
                return self.parse_sequence(indent, depth + 1);
            }
            return Ok(Value::Null);
        }
        if rest.starts_with('|') || rest.starts_with('>') {
            return self.parse_block_scalar(indent, rest);
        }
        parse_inline(rest)
    }

    fn parse_block_scalar(&mut self, indent: usize, rest: &str) -> Result<Value, String> {
        let folded = rest.starts_with('>');
        let token = rest.split_whitespace().next().unwrap_or("");
        let trailing = rest[token.len()..].trim_start();
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return Err("invalid block scalar header".into());
        }
        let mut strip = false;
        let mut keep = false;
        let mut explicit = None;
        for byte in token[1..].bytes() {
            match byte {
                b'-' if !strip && !keep => strip = true,
                b'+' if !strip && !keep => keep = true,
                b'1'..=b'9' if explicit.is_none() => explicit = Some(usize::from(byte - b'0')),
                _ => return Err("invalid block scalar header".into()),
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
                return Err("bad indentation in block scalar".into());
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

    fn parse_sequence(&mut self, indent: usize, depth: usize) -> Result<Value, String> {
        check_depth(depth)?;
        let mut items = Vec::new();
        loop {
            self.skip_ignored();
            let Some(line) = self.lines.get(self.pos) else {
                break;
            };
            let (at, content) = line_info(line)?;
            if at < indent {
                break;
            }
            if at > indent {
                return Err("unexpected indentation in sequence".into());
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
                self.parse_block_scalar(indent, after)?
            } else if let Some((key, rest)) = split_key_value(after)? {
                let mut map = Map::new();
                let value = self.parse_mapping_value(column, rest, depth + 1)?;
                insert(&mut map, key, value)?;
                self.parse_mapping_tail(column, map, depth + 1)?
            } else {
                parse_inline(after)?
            };
            items.push(value);
        }
        Ok(Value::Array(items))
    }

    fn parse_nested_value(&mut self, indent: usize, depth: usize) -> Result<Value, String> {
        check_depth(depth)?;
        self.skip_ignored();
        let Some(line) = self.lines.get(self.pos) else {
            return Ok(Value::Null);
        };
        let (at, _) = line_info(line)?;
        if at > indent {
            self.parse_block(at, depth + 1)
        } else {
            Ok(Value::Null)
        }
    }
}

fn check_depth(depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        Err("frontmatter nesting is too deep".into())
    } else {
        Ok(())
    }
}

fn line_info(line: &str) -> Result<(usize, &str), String> {
    let spaces = line.bytes().take_while(|byte| *byte == b' ').count();
    if line.as_bytes().get(spaces) == Some(&b'\t') {
        return Err("tab indentation is not allowed".into());
    }
    Ok((spaces, &line[spaces..]))
}

fn is_seq_item(content: &str) -> bool {
    content == "-"
        || content
            .strip_prefix('-')
            .is_some_and(|rest| rest.starts_with([' ', '\t']))
}

fn split_key_value(content: &str) -> Result<Option<(String, &str)>, String> {
    if content.starts_with(['[', '{']) {
        return Ok(None);
    }
    if content.starts_with('\'') || content.starts_with('"') {
        let (key, end) = if content.starts_with('\'') {
            parse_single_quoted(content)?
        } else {
            parse_double_quoted(content)?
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
                return Err("empty mapping key".into());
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
) -> Result<(), String> {
    if map.contains_key(&key) {
        return Err(format!("duplicate key {key}"));
    }
    map.insert(key, value);
    Ok(())
}

fn parse_inline(rest: &str) -> Result<Value, String> {
    let text = rest.trim_start_matches([' ', '\t']);
    if text.is_empty() || text.starts_with('#') {
        return Ok(Value::Null);
    }
    match text.as_bytes()[0] {
        b'\'' => {
            let (value, end) = parse_single_quoted(text)?;
            ensure_trailing(&text[end..])?;
            Ok(Value::String(value))
        }
        b'"' => {
            let (value, end) = parse_double_quoted(text)?;
            ensure_trailing(&text[end..])?;
            Ok(Value::String(value))
        }
        b'[' | b'{' => {
            let (value, end) = flow::parse_value(text, 0, 0)?;
            ensure_trailing(&text[end..])?;
            Ok(value)
        }
        _ => {
            let plain = strip_plain_comment(text).trim_end();
            if plain.is_empty() {
                return Ok(Value::Null);
            }
            parse_plain_scalar(plain)
        }
    }
}

fn ensure_trailing(rest: &str) -> Result<(), String> {
    let rest = rest.trim_start_matches([' ', '\t']);
    if rest.is_empty() || rest.starts_with('#') {
        Ok(())
    } else {
        Err("unexpected characters after value".into())
    }
}

fn strip_plain_comment(text: &str) -> &str {
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'#' && (index == 0 || matches!(text.as_bytes()[index - 1], b' ' | b'\t')) {
            return &text[..index];
        }
    }
    text
}

pub(super) fn parse_plain_scalar(text: &str) -> Result<Value, String> {
    if matches!(text, "null" | "Null" | "NULL" | "~") {
        return Ok(Value::Null);
    }
    if matches!(text, "true" | "True" | "TRUE") {
        return Ok(Value::Bool(true));
    }
    if matches!(text, "false" | "False" | "FALSE") {
        return Ok(Value::Bool(false));
    }
    if matches!(
        text.as_bytes()[0],
        b'&' | b'*' | b'!' | b'%' | b'@' | b'`' | b'|' | b'>'
    ) {
        return Err("unsupported YAML indicator".into());
    }
    if let Some(number) = parse_int(text) {
        return Ok(Value::Number(number));
    }
    if let Some(number) = parse_float(text) {
        return Ok(Value::Number(number));
    }
    Ok(Value::String(text.to_owned()))
}

fn parse_int(text: &str) -> Option<Number> {
    let (negative, body) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let (radix, digits) = match body.get(..2) {
        Some("0x") => (16, &body[2..]),
        Some("0o") => (8, &body[2..]),
        Some("0b") => (2, &body[2..]),
        _ => (10, body),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    if radix == 10 && digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    if negative {
        i64::from_str_radix(&format!("-{digits}"), radix)
            .ok()
            .map(Number::from)
    } else {
        u64::from_str_radix(digits, radix).ok().map(Number::from)
    }
}

fn parse_float(text: &str) -> Option<Number> {
    if !text.bytes().any(|byte| matches!(byte, b'.' | b'e' | b'E')) {
        return None;
    }
    Number::from_f64(text.parse::<f64>().ok().filter(|value| value.is_finite())?)
}

pub(super) fn parse_single_quoted(text: &str) -> Result<(String, usize), String> {
    let mut chars = text.char_indices().peekable();
    if !matches!(chars.next(), Some((_, '\''))) {
        return Err("expected a single-quoted string".into());
    }
    let mut out = String::new();
    loop {
        match chars.next() {
            Some((_, '\'')) => {
                if matches!(chars.peek(), Some((_, '\''))) {
                    chars.next();
                    out.push('\'');
                } else {
                    let end = chars.peek().map_or(text.len(), |(index, _)| *index);
                    return Ok((out, end));
                }
            }
            Some((_, c)) => out.push(c),
            None => return Err("unterminated single-quoted string".into()),
        }
    }
}

pub(super) fn parse_double_quoted(text: &str) -> Result<(String, usize), String> {
    let mut chars = text.char_indices().peekable();
    if !matches!(chars.next(), Some((_, '"'))) {
        return Err("expected a double-quoted string".into());
    }
    let mut out = String::new();
    loop {
        match chars.next() {
            Some((_, '"')) => {
                let end = chars.peek().map_or(text.len(), |(index, _)| *index);
                return Ok((out, end));
            }
            Some((_, '\\')) => parse_escape(&mut chars, &mut out)?,
            Some((_, c)) => out.push(c),
            None => return Err("unterminated double-quoted string".into()),
        }
    }
}

fn parse_escape(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    out: &mut String,
) -> Result<(), String> {
    let (_, escape) = chars.next().ok_or("unterminated escape sequence")?;
    let simple = match escape {
        '0' => Some('\0'),
        'a' => Some('\u{7}'),
        'b' => Some('\u{8}'),
        't' | '\t' => Some('\t'),
        'n' => Some('\n'),
        'v' => Some('\u{b}'),
        'f' => Some('\u{c}'),
        'r' => Some('\r'),
        'e' => Some('\u{1b}'),
        ' ' => Some(' '),
        '"' => Some('"'),
        '/' => Some('/'),
        '\\' => Some('\\'),
        'N' => Some('\u{85}'),
        '_' => Some('\u{a0}'),
        'L' => Some('\u{2028}'),
        'P' => Some('\u{2029}'),
        _ => None,
    };
    if let Some(c) = simple {
        out.push(c);
        return Ok(());
    }
    let width = match escape {
        'x' => 2,
        'u' => 4,
        'U' => 8,
        '\n' | '\r' => {
            while matches!(chars.peek(), Some((_, c)) if matches!(c, ' ' | '\t')) {
                chars.next();
            }
            return Ok(());
        }
        _ => return Err("invalid escape sequence".into()),
    };
    let mut code = 0u32;
    for _ in 0..width {
        let (_, c) = chars.next().ok_or("incomplete escape sequence")?;
        let digit = c.to_digit(16).ok_or("invalid hex escape")?;
        code = code
            .checked_mul(16)
            .and_then(|value| value.checked_add(digit))
            .ok_or("invalid escape")?;
    }
    let c = char::from_u32(code).ok_or("invalid unicode escape")?;
    out.push(c);
    Ok(())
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
