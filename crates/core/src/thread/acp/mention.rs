use std::path::{Component, Path};

use agent_client_protocol::v1::schema::{ContentBlock, ResourceLink};
use kg_domain::{MentionOf, ThreadId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    File(String),
    Folder(String),
    Thread(String),
    Project(String),
}

#[derive(Clone, Debug)]
pub(super) struct Mention {
    pub(super) name: String,
    pub(super) title: String,
    pub(super) uri: String,
    pub(super) description: Option<String>,
    pub(super) of: Option<MentionOf>,
}

impl Mention {
    pub(super) fn block(&self) -> ContentBlock {
        ContentBlock::ResourceLink(
            ResourceLink::new(self.name.clone(), self.uri.clone())
                .title(self.title.clone())
                .description(self.description.clone()),
        )
    }

    pub(super) fn attachment(&self) -> kg_domain::Attachment {
        match self.of {
            None => kg_domain::Attachment::File {
                name: self.title.clone(),
                uri: self.uri.clone(),
                mime_type: None,
                size: 0,
            },
            Some(of) => kg_domain::Attachment::Mention {
                of,
                name: self.name.clone(),
                uri: self.uri.clone(),
            },
        }
    }
}

pub(super) fn find(folder: &Path, text: &str) -> Vec<Target> {
    let mut found: Vec<Target> = Vec::new();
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
        let Some((token, after)) = token(rest) else {
            continue;
        };
        rest = after;
        let Some(target) = resolve(folder, token) else {
            continue;
        };
        if !found.contains(&target) {
            found.push(target);
        }
    }
    for id in bare_threads(text) {
        let target = Target::Thread(id);
        if !found.contains(&target) {
            found.push(target);
        }
    }
    found
}

fn bare_threads(text: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        if text[chars[i].0..].starts_with("thr_") {
            let before = (i > 0).then(|| chars[i - 1].1);
            let ok_before = before.is_none_or(|ch| {
                ch.is_whitespace() || matches!(ch, '(' | '[' | '{' | '"' | '\'' | '<' | ':')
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
                    let mut id = text[chars[i].0..end].to_owned();
                    while id.ends_with([',', '.', ';', ':', ')', ']', '}', '"', '\'']) {
                        id.pop();
                    }
                    if id.len() > 4 && ThreadId(id.clone()).plain() && !ids.contains(&id) {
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

pub(super) fn prompt_note(mentions: &[Mention]) -> Option<String> {
    let mut lines = Vec::new();
    for mention in mentions {
        if mention.of != Some(kg_domain::MentionOf::Thread) {
            continue;
        }
        let Some(id) = mention.uri.strip_prefix("kg://thread/") else {
            continue;
        };
        lines.push(format!(
            "- \"{}\" ({id}) — read with `kg thread events {id} --json`",
            mention.name
        ));
    }
    (!lines.is_empty()).then(|| format!("Referenced threads:\n{}", lines.join("\n")))
}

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

fn resolve(folder: &Path, token: &str) -> Option<Target> {
    resolve_exact(folder, token).or_else(|| {
        // A sentence ends a mention with a comma or a full stop; the thing is the token without it.
        let trimmed = token.trim_end_matches([',', '.', ';', ':', ')', ']', '}']);
        (trimmed != token)
            .then(|| resolve_exact(folder, trimmed))
            .flatten()
    })
}

fn resolve_exact(folder: &Path, token: &str) -> Option<Target> {
    if let Some(id) = token.strip_prefix("thread:") {
        return ThreadId(id.to_owned())
            .plain()
            .then(|| Target::Thread(id.into()));
    }
    if let Some(id) = token.strip_prefix("project:") {
        return plain(id).then(|| Target::Project(id.into()));
    }
    let path = Path::new(token);
    let inside = path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if !inside {
        return None;
    }
    let file = folder.join(path);
    let path = path.to_string_lossy().into_owned();
    if file.is_file() {
        Some(Target::File(path))
    } else if file.is_dir() {
        Some(Target::Folder(path))
    } else {
        None
    }
}

// A project id is a plain identifier: kagan's own prefix and the letters and digits after it.
fn plain(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

#[cfg(test)]
#[path = "mention_test.rs"]
mod tests;
