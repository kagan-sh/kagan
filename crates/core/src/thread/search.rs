use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kg_domain::{Found, OpResult, SEARCH_DEFAULT, Snippet, Visibility};
use kg_terminal::View;

use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::WorkspaceHandle;

const BEFORE: usize = 40;
const WIDTH: usize = 120;

struct Cancel(Arc<AtomicBool>);

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

// Matches one thread at a time on the background executor, so dropping the task stops the search
// at the next thread.
pub(crate) fn search(
    handle: &WorkspaceHandle,
    text: &str,
    limit: Option<u32>,
    archived: bool,
) -> RuntimeTask<Result<OpResult>> {
    let Ok(database) = handle.database() else {
        return RuntimeTask::ready(Err(crate::common::closed("workspace closed")));
    };
    let needle = fold(text.trim());
    let limit = usize::try_from(limit.unwrap_or(SEARCH_DEFAULT)).unwrap_or(usize::MAX);
    handle.spawn(move |handle| async move {
        let runtime = handle.runtime()?;
        let (threads, projects) = database
            .call(move |store| {
                let threads = store.threads(None, (!archived).then_some(false), None, None)?;
                Ok((threads, store.projects()?))
            })
            .await?;
        let (live, retired): (Vec<_>, Vec<_>) = threads
            .into_iter()
            .filter(|thread| thread.visibility == Visibility::Visible)
            .partition(|thread| thread.archived_at.is_none());
        let threads: Vec<_> = handle.read(|workspace, _| {
            live.into_iter()
                .chain(retired)
                .map(|thread| {
                    let lines = workspace
                        .shown(&thread.id)
                        .map(|shown| shown.view().clone());
                    (thread, lines)
                })
                .collect()
        })?;
        let projects: HashMap<_, _> = projects
            .into_iter()
            .map(|project| (project.id, project.name))
            .collect();
        let all = needle.is_empty();
        let cancel = Arc::new(AtomicBool::new(false));
        let _cancel = Cancel(Arc::clone(&cancel));
        let found = runtime
            .spawn_blocking(move || {
                let mut found = Vec::new();
                for (thread, lines) in threads {
                    if found.len() == limit || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let snippet = match lines {
                        Some(lines) if !all => find(&lines, &needle, &cancel),
                        _ => None,
                    };
                    if !all && snippet.is_none() && !contains(&thread.title, &needle) {
                        continue;
                    }
                    let project = projects
                        .get(&thread.project_id)
                        .cloned()
                        .unwrap_or_default();
                    found.push(Found {
                        archived: thread.archived_at.is_some(),
                        thread_id: thread.id,
                        title: thread.title,
                        project_id: thread.project_id,
                        project,
                        snippet,
                    });
                }
                found
            })
            .await;
        Ok(OpResult::Found(found))
    })
}

fn find(lines: &View, needle: &str, cancel: &AtomicBool) -> Option<Snippet> {
    let kept = lines.kept();
    let screen = kept.on_screen;
    let history = kept.rows.saturating_sub(screen);
    let mut line = None;
    for candidate in kept.lines.iter().rev() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if contains(&candidate.text, needle) {
            line = Some(candidate);
            break;
        }
    }
    let line = line?;
    // A line above the screen is scrolled to the middle of the view; one on the screen stays put.
    let scroll = if line.row >= history {
        0
    } else {
        (history + screen / 2 - line.row).min(history)
    };
    Some(Snippet {
        text: around(&line.text, needle),
        scroll: u32::try_from(scroll).unwrap_or(u32::MAX),
    })
}

fn contains(text: &str, needle: &str) -> bool {
    if text.is_ascii() && needle.is_ascii() {
        let wanted = needle.as_bytes();
        if wanted.is_empty() {
            return true;
        }
        text.as_bytes()
            .windows(wanted.len())
            .any(|window| window.eq_ignore_ascii_case(wanted))
    } else {
        fold(text).contains(needle)
    }
}

// Lowercasing can change a character's length, so the match is found by character, not by byte.
fn around(row: &str, needle: &str) -> String {
    let chars: Vec<(usize, char)> = row.char_indices().collect();
    let at = chars
        .iter()
        .position(|&(byte, _)| starts_with(&row[byte..], needle))
        .unwrap_or(0);
    let from = at.saturating_sub(BEFORE);
    let to = (from + WIDTH).min(chars.len());
    let start = chars.get(from).map_or(row.len(), |&(byte, _)| byte);
    let end = chars.get(to).map_or(row.len(), |&(byte, _)| byte);
    let text = row[start..end].trim();
    let before = if from > 0 { "…" } else { "" };
    let after = if to < chars.len() { "…" } else { "" };
    format!("{before}{text}{after}")
}

// Folds one character at a time, as `starts_with` does, so a match and its place agree.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

fn starts_with(text: &str, needle: &str) -> bool {
    let mut lower = text.chars().flat_map(char::to_lowercase);
    needle.chars().all(|wanted| lower.next() == Some(wanted))
}

#[cfg(test)]
mod tests {
    use super::contains;

    #[test]
    fn an_ascii_needle_matches_without_folding_into_a_new_string() {
        assert!(contains("Deploy staging", "deploy"));
        assert!(contains("DEPLOY STAGING", "deploy"));
        assert!(!contains("Deploy staging", "prod"));
        assert!(contains("", ""));
        assert!(!contains("abc", "abcd"));
    }

    #[test]
    fn non_ascii_text_or_needle_uses_unicode_folding() {
        assert!(contains("Grüße aus Berlin", "grüße"));
        assert!(contains("value: ÄÖÜ", "äöü"));
        assert!(contains("\u{212A}elvin", "k"));
    }
}
