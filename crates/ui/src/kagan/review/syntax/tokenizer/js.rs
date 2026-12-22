use crate::kagan::review::syntax::tokenizer::lex::{
    Token, byte, emit, ident_end, is_ident_start, punctuation_or_step, quoted_end, step, tag_close,
};

pub(super) fn looks_like_jsx(text: &str, i: usize) -> bool {
    let bytes = text.as_bytes();
    let Some(&next) = bytes.get(i + 1) else {
        return false;
    };
    if next == b'/' {
        return bytes.get(i + 2).is_some_and(|b| is_ident_start(*b));
    }
    if !is_ident_start(next) {
        return false;
    }
    let mut j = i;
    while j > 0 && bytes[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    if j == 0 {
        return true;
    }
    let prev = bytes[j - 1];
    if matches!(
        prev,
        b'=' | b'(' | b'[' | b'{' | b',' | b':' | b';' | b'>' | b'|' | b'&' | b'?'
    ) {
        return true;
    }
    let end = j;
    while j > 0 && (bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == b'_') {
        j -= 1;
    }
    text.get(j..end) == Some("return")
}

pub(super) fn jsx_tag(text: &str, start: usize, base: usize, out: &mut Vec<Token>) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    if byte(text, i) == Some(b'/') {
        i += 1;
    }
    emit(out, base, start, i, "punctuation.bracket");
    let name_end = ident_end(text, i);
    emit(out, base, i, name_end, "tag");
    i = name_end;
    while i < len {
        if let Some(end) = tag_close(text, i, base, out) {
            return end;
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
        if bytes[i] == b'{' {
            let end = attribute_end(text, i);
            emit(out, base, i, end, "punctuation.bracket");
            i = end;
            continue;
        }
        if is_ident_start(bytes[i]) {
            let end = ident_end(text, i);
            emit(out, base, i, end, "attribute");
            i = end;
            continue;
        }
        i = punctuation_or_step(text, i, bytes[i], base, out);
    }
    len
}

pub(super) fn attribute_end(text: &str, start: usize) -> usize {
    let mut i = start;
    while byte(text, i) == Some(b'[') {
        i += 1;
    }
    let mut depth = 1usize;
    while i < text.len() {
        match byte(text, i) {
            Some(b'[') => {
                depth += 1;
                i += 1;
            }
            Some(b']') => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            Some(b'"') => i = quoted_end(text, i, b'"', true),
            _ => i = step(text, i),
        }
    }
    text.len()
}
