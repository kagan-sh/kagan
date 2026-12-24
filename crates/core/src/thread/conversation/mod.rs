use std::ffi::{OsStr, OsString};
use std::io::BufRead as _;
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kg_domain::{Conversation, Timestamp};
use serde::Deserialize;

use crate::host::database::Result;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;

use super::agent::{Known, Start};

mod written;

const KIMI_FRESH: &str =
    "kagan could not tell which Kimi conversation was this thread's, so Kimi starts a new one.";

const CODEX_FRESH: &str =
    "kagan could not tell which Codex conversation was this thread's, so Codex starts a new one.";

const NO_CONVERSATION: &str =
    "This thread has no saved conversation to resume, so the agent starts a new one.";

const LOST_CONVERSATION: &str =
    "kagan could not find the agent's last conversation, so it starts a new one.";

enum Last {
    None,
    Gone,
    Kept(Conversation),
}

#[derive(Deserialize)]
struct CodexLine {
    #[serde(rename = "type")]
    kind: String,
    payload: CodexMeta,
}

#[derive(Deserialize)]
struct CodexMeta {
    id: Conversation,
    cwd: PathBuf,
    timestamp: String,
}

pub(super) async fn args(
    this: &WeakEntity<Workspace>,
    known: &Known,
    record: &kg_domain::Thread,
    args: &[String],
    folder: &Path,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let flags = known.spec().resume_flags;
    match known {
        Known::Claude | Known::OpenCode | Known::Pi if picks(args, flags) => Ok((Vec::new(), None)),
        Known::Claude => {
            let folder = folder.to_owned();
            resume_checked(
                this,
                record,
                "--session-id",
                start,
                |workspace| workspace.home("CLAUDE_CONFIG_DIR", ".claude"),
                move |config, conversation| {
                    let _ = &folder;
                    claude_kept(config, conversation)
                },
                cx,
            )
            .await
        }
        Known::Codex if picks_codex(args, flags) || start == Start::First => {
            if start == Start::First && !picks_codex(args, flags) {
                written::note_when_written(this, record, folder, false, cx);
            }
            Ok((Vec::new(), None))
        }
        Known::Codex if !args.is_empty() => Ok((Vec::new(), Some(CODEX_FRESH))),
        Known::Codex => {
            resume_discovered(
                this,
                record,
                folder,
                Discover {
                    flag: "resume",
                    prefix: "",
                    is_kimi: false,
                    fresh_notice: |_| CODEX_FRESH,
                    root_dir: |workspace| {
                        workspace
                            .home("CODEX_HOME", ".codex")
                            .map(|p| p.join("sessions"))
                    },
                    kept: codex_kept,
                    started: codex_started,
                },
                cx,
            )
            .await
        }
        Known::OpenCode => named(this, record, "--session", "ses_", start, cx).await,
        Known::Pi => named(this, record, "--session-id", "", start, cx).await,
        Known::Kimi if picks(args, flags) || start == Start::First => {
            if start == Start::First && !picks(args, flags) {
                written::note_when_written(this, record, folder, true, cx);
            }
            Ok((Vec::new(), None))
        }
        Known::Kimi => {
            resume_discovered(
                this,
                record,
                folder,
                Discover {
                    flag: "--session",
                    prefix: "session_",
                    is_kimi: true,
                    fresh_notice: |had_stored| {
                        if had_stored {
                            LOST_CONVERSATION
                        } else {
                            KIMI_FRESH
                        }
                    },
                    root_dir: |workspace| workspace.home("KIMI_CODE_HOME", ".kimi-code"),
                    kept: kimi_kept,
                    started: kimi_started,
                },
                cx,
            )
            .await
        }
    }
}

async fn resume_checked(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    flag: &str,
    start: Start,
    config_dir: impl FnOnce(&Workspace) -> Option<PathBuf>,
    kept: impl FnOnce(&Path, &Conversation) -> bool + Send + 'static,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let (database, config) = this
        .update(cx, |workspace, _| {
            (workspace.database.clone(), config_dir(workspace))
        })
        .map_err(closed)?;
    let stored = database.conversation(&record.id).await?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let last = match stored {
        None => Last::None,
        Some(conversation) => {
            runtime
                .spawn_blocking(move || {
                    if config.is_some_and(|config| kept(&config, &conversation)) {
                        Last::Kept(conversation)
                    } else {
                        Last::Gone
                    }
                })
                .await
        }
    };
    remember(&database, &record.id, last, flag, start).await
}

struct Discover {
    flag: &'static str,
    prefix: &'static str,
    is_kimi: bool,
    fresh_notice: fn(bool) -> &'static str,
    root_dir: fn(&Workspace) -> Option<PathBuf>,
    kept: fn(&Path, &Conversation) -> bool,
    started: fn(&Path, &Path, Timestamp) -> Option<Conversation>,
}

async fn resume_discovered(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    spec: Discover,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let (database, root) = this
        .update(cx, |workspace, _| {
            (workspace.database.clone(), (spec.root_dir)(workspace))
        })
        .map_err(closed)?;
    let id = record.id.clone();
    let (stored, since) = database
        .call(move |store| Ok((store.conversation(&id)?, store.last_started(&id)?)))
        .await?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let folder = folder.to_owned();
    let scan = folder.clone();
    let kept = stored.clone();
    let kept_fn = spec.kept;
    let started_fn = spec.started;
    let found = runtime
        .spawn_blocking(move || {
            let root = root?;
            kept.filter(|conversation| kept_fn(&root, conversation))
                .or_else(|| started_fn(&root, &scan, since?))
        })
        .await;
    let Some(conversation) = found else {
        written::note_when_written(this, record, &folder, spec.is_kimi, cx);
        return Ok((Vec::new(), Some((spec.fresh_notice)(stored.is_some()))));
    };
    if stored.as_ref() != Some(&conversation) {
        save_conversation(&database, &record.id, &conversation).await?;
    }
    Ok((
        vec![
            OsString::from(spec.flag),
            session(spec.prefix, &conversation),
        ],
        None,
    ))
}

async fn remember(
    database: &crate::host::database::Database,
    thread: &kg_domain::ThreadId,
    last: Last,
    flag: &str,
    start: Start,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let notice = match last {
        Last::Kept(conversation) => return Ok((resume("--resume", &conversation), None)),
        Last::None => NO_CONVERSATION,
        Last::Gone => LOST_CONVERSATION,
    };
    let conversation = Conversation::fresh();
    save_conversation(database, thread, &conversation).await?;
    Ok((
        resume(flag, &conversation),
        (start == Start::Again).then_some(notice),
    ))
}

async fn named(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    flag: &str,
    prefix: &str,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let database = crate::workspace::clock::database(this, cx)?;
    let stored = database.conversation(&record.id).await?;
    let conversation = stored.clone().unwrap_or_else(Conversation::fresh);
    if stored.is_none() {
        save_conversation(&database, &record.id, &conversation).await?;
    }
    Ok((
        vec![OsString::from(flag), session(prefix, &conversation)],
        (stored.is_none() && start == Start::Again).then_some(NO_CONVERSATION),
    ))
}

async fn save_conversation(
    database: &crate::host::database::Database,
    thread: &kg_domain::ThreadId,
    conversation: &Conversation,
) -> Result<()> {
    let id = thread.clone();
    let save = conversation.clone();
    database
        .call(move |store| store.set_conversation(&id, &save))
        .await
}

// OpenCode 2.x refuses a session id that does not start with `ses_`; its own ids carry it.
fn session(prefix: &str, conversation: &Conversation) -> OsString {
    if conversation.as_str().starts_with(prefix) {
        conversation.to_string().into()
    } else {
        format!("{prefix}{conversation}").into()
    }
}

fn resume(word: &str, conversation: &Conversation) -> Vec<OsString> {
    vec![OsString::from(word), conversation.to_string().into()]
}

fn picks(args: &[String], flags: &[&str]) -> bool {
    args.iter().any(|arg| {
        flags.iter().any(|flag| {
            arg.strip_prefix(flag)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        })
    })
}

fn picks_codex(args: &[String], subcommands: &[&str]) -> bool {
    args.iter().any(|arg| subcommands.contains(&arg.as_str()))
}

// Kimi Code writes `sessions/<workspace>/session_<uuid>/state.json`. `--session` resumes that id
// and does not create one, so the id has to be read from the file. The layout is what Kimi Code
// 2.4 writes, and what herdr resumes with `kimi --session <id>`.
fn kimi_kept(root: &Path, conversation: &Conversation) -> bool {
    let name = format!("session_{conversation}");
    entries(&root.join("sessions"))
        .any(|workspace| workspace.join(&name).join("state.json").is_file())
}

fn kimi_started(root: &Path, folder: &Path, since: kg_domain::Timestamp) -> Option<Conversation> {
    match kimi_matches(root, folder, since).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub(super) fn kimi_matches(
    root: &Path,
    folder: &Path,
    since: kg_domain::Timestamp,
) -> Vec<Conversation> {
    let folder = dunce::canonicalize(folder).ok();
    entries(&root.join("sessions"))
        .flat_map(|workspace| entries(&workspace))
        .filter_map(|dir| kimi_state(&dir.join("state.json")))
        .filter(move |(_, cwd, created_at)| {
            *created_at >= since.0 && dunce::canonicalize(cwd).ok() == folder
        })
        .map(|(id, _, _)| id)
        .collect()
}

#[derive(Deserialize)]
struct KimiState {
    id: String,
    cwd: PathBuf,
    #[serde(rename = "createdAt")]
    created_at: i64,
}

fn kimi_state(file: &Path) -> Option<(Conversation, PathBuf, i64)> {
    let text = std::fs::read_to_string(file).ok()?;
    let state: KimiState = serde_json::from_str(&text).ok()?;
    let id = state.id.strip_prefix("session_")?.parse().ok()?;
    Some((id, state.cwd, state.created_at))
}

// Claude Code writes a conversation to `projects/<folder>/<id>.jsonl` once something is said, and
// `--resume` with an id it has not written fails. The folder name is Claude's own encoding of the
// working folder, so every folder is searched for the id.
fn claude_kept(config: &Path, conversation: &Conversation) -> bool {
    let name = format!("{conversation}.jsonl");
    entries(&config.join("projects")).any(|folder| folder.join(&name).is_file())
}

// Codex writes `sessions/<year>/<month>/<day>/rollout-<local time>-<id>.jsonl`.
fn codex_kept(sessions: &Path, conversation: &Conversation) -> bool {
    let end = format!("-{conversation}.jsonl");
    days(sessions, Date::MIN)
        .flat_map(|day| entries(&day))
        .any(|file| {
            file.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.ends_with(&end))
        })
}

// The one conversation Codex began in this folder since the thread's last start. The first line of
// each file names its folder and its start in UTC; the folder names are local dates, so the day
// before the start is read too. Two candidates, or none, find nothing.
fn codex_started(sessions: &Path, folder: &Path, since: Timestamp) -> Option<Conversation> {
    match codex_matches(sessions, folder, since).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub(super) fn codex_matches(sessions: &Path, folder: &Path, since: Timestamp) -> Vec<Conversation> {
    let Some(folder) = dunce::canonicalize(folder).ok() else {
        return Vec::new();
    };
    let Ok(since) = jiff::Timestamp::from_millisecond(since.0) else {
        return Vec::new();
    };
    let Ok(first) = since.to_zoned_datetime(TimeZone::UTC).date().yesterday() else {
        return Vec::new();
    };
    days(sessions, first)
        .flat_map(|day| entries(&day))
        .filter(|file| file.extension() == Some(OsStr::new("jsonl")))
        .filter_map(|file| codex_meta(&file))
        .filter(|(meta, started)| {
            *started >= since && dunce::canonicalize(&meta.cwd).is_ok_and(|cwd| cwd == folder)
        })
        .map(|(meta, _)| meta.id)
        .collect()
}

fn codex_meta(file: &Path) -> Option<(CodexMeta, jiff::Timestamp)> {
    let mut line = String::new();
    std::io::BufReader::new(std::fs::File::open(file).ok()?)
        .read_line(&mut line)
        .ok()?;
    let line: CodexLine = serde_json::from_str(&line).ok()?;
    let started = line.payload.timestamp.parse().ok()?;
    (line.kind == "session_meta").then_some((line.payload, started))
}

fn days(sessions: &Path, first: Date) -> impl Iterator<Item = PathBuf> + use<> {
    entries(sessions)
        .flat_map(|year| entries(&year))
        .flat_map(|month| entries(&month))
        .filter(move |day| date(day).is_some_and(|date| date >= first))
}

fn date(day: &Path) -> Option<Date> {
    let mut parts = day
        .iter()
        .rev()
        .map(|part| part.to_str()?.parse::<i16>().ok());
    let (day, month, year) = (parts.next()??, parts.next()??, parts.next()??);
    Date::new(year, i8::try_from(month).ok()?, i8::try_from(day).ok()?).ok()
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn a_flag_picks_a_conversation_only_as_a_whole_flag() {
        let flags = Known::Claude.spec().resume_flags;
        assert!(picks(&args(&["--resume", "abc"]), flags));
        assert!(picks(&args(&["--resume=abc"]), flags));
        assert!(picks(&args(&["-c"]), flags));
        assert!(!picks(&args(&["--resume-from", "abc"]), flags));
        assert!(!picks(&args(&["--person-arg"]), flags));
    }

    #[test]
    fn a_codex_subcommand_picks_a_conversation() {
        let subcommands = Known::Codex.spec().resume_flags;
        assert!(picks_codex(&args(&["resume", "abc"]), subcommands));
        assert!(picks_codex(&args(&["fork"]), subcommands));
        assert!(!picks_codex(&args(&["--model", "x"]), subcommands));
    }

    #[test]
    fn an_opencode_session_gets_the_ses_prefix_once() {
        let plain: Conversation = "8b9d5498-59fe-401d-b04c-59fb8191b809".parse().unwrap();
        assert_eq!(
            session("ses_", &plain),
            OsString::from("ses_8b9d5498-59fe-401d-b04c-59fb8191b809")
        );
        assert_eq!(session("", &plain), OsString::from(plain.as_str()));
        let named: Conversation = "ses_8b9d".parse().unwrap();
        assert_eq!(session("ses_", &named), OsString::from("ses_8b9d"));
    }
}
