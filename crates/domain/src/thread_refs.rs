#[must_use]
pub fn bare_ids(text: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        if text[chars[i].0..].starts_with("thr_") {
            let before = (i > 0).then(|| chars[i - 1].1);
            let ok_before = before.is_none_or(|ch| {
                ch.is_whitespace() || matches!(ch, '(' | '[' | '{' | '"' | '\'' | '<' | ':' | '`')
            });
            if ok_before {
                let mut end = chars[i].0 + 4;
                while end < text.len()
                    && (text.as_bytes()[end].is_ascii_alphanumeric()
                        || matches!(text.as_bytes()[end], b'_' | b'-'))
                {
                    end += 1;
                }
                if end > chars[i].0 + 4 {
                    let id = text[chars[i].0..end].to_owned();
                    if id.len() > 4 && !ids.contains(&id) {
                        ids.push(id);
                    }
                    while i < chars.len() && chars[i].0 < end {
                        i += 1;
                    }
                    continue;
                }
            }
        }
        i += 1;
    }
    ids
}

#[cfg(test)]
#[path = "thread_refs_test.rs"]
mod tests;
