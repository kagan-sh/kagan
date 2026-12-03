//! The files a prompt names with `@path`: read from the text as it is sent, resolved against the
//! thread's folder, and offered to the agent as resource links beside the words.

use std::path::{Component, Path};

use url::Url;

/// One file a prompt names. `title` is the path as the person wrote it, `name` the file's own name
/// for a reader, and `uri` the `file://` URL the agent opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mention {
    pub(super) name: String,
    pub(super) title: String,
    pub(super) uri: String,
}

/// Every path a prompt names that is a file inside `folder`, in the order the words first name it.
/// A token that names nothing there stays words: kagan never guesses at a file.
pub(super) fn find(folder: &Path, text: &str) -> Vec<Mention> {
    let mut mentions: Vec<Mention> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        let before = &rest[..at];
        let boundary = before
            .chars()
            .next_back()
            .is_none_or(|ch| ch.is_whitespace() || matches!(ch, '(' | '[' | '{'));
        rest = &rest[at + 1..];
        if !boundary {
            continue;
        }
        let Some((path, after)) = token(rest) else {
            continue;
        };
        rest = after;
        let Some(mention) = resolve(folder, path) else {
            continue;
        };
        if !mentions.iter().any(|seen| seen.title == mention.title) {
            mentions.push(mention);
        }
    }
    mentions
}

/// The path a token names, and the text after it. A quoted path may hold spaces; a bare one ends at
/// whitespace.
fn token(text: &str) -> Option<(&str, &str)> {
    if let Some(quoted) = text.strip_prefix('"') {
        let end = quoted.find('"')?;
        return Some((&quoted[..end], &quoted[end + 1..]));
    }
    let end = text
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(text.len(), |(index, _)| index);
    (end > 0).then(|| (&text[..end], &text[end..]))
}

fn resolve(folder: &Path, path: &str) -> Option<Mention> {
    let path = Path::new(path);
    let inside = path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if !inside {
        return None;
    }
    let file = folder.join(path);
    if !file.is_file() {
        return None;
    }
    Some(Mention {
        name: file.file_name()?.to_string_lossy().into_owned(),
        title: path.to_string_lossy().into_owned(),
        uri: Url::from_file_path(&file).ok()?.to_string(),
    })
}

#[cfg(test)]
#[path = "mention_test.rs"]
mod tests;
