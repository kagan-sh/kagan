use std::ffi::OsString;

use kg_domain::Conversation;

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::agent::Known;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    First,
    Again,
}

const KIMI_FRESH: &str =
    "kagan could not tell which Kimi conversation was this thread's, so Kimi starts a new one.";

const CODEX_FRESH: &str =
    "kagan could not tell which Codex conversation was this thread's, so Codex starts a new one.";

const NO_CONVERSATION: &str =
    "This thread has no saved conversation to resume, so the agent starts a new one.";

pub(super) async fn args(
    handle: &WorkspaceHandle,
    known: &Known,
    record: &kg_domain::Thread,
    args: &[String],
    start: Start,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let flags = known.spec().resume_flags;
    match known {
        Known::Claude | Known::OpenCode | Known::Pi if picks(args, flags) => Ok((Vec::new(), None)),
        Known::Claude => claude(handle, record, start).await,
        Known::Codex => {
            if picks_codex(args, flags) || start == Start::First {
                Ok((Vec::new(), None))
            } else {
                Ok((Vec::new(), Some(CODEX_FRESH)))
            }
        }
        Known::OpenCode => named(handle, record, "--session", "ses_", start).await,
        Known::Pi => named(handle, record, "--session-id", "", start).await,
        Known::Kimi => {
            if picks(args, flags) || start == Start::First {
                Ok((Vec::new(), None))
            } else {
                Ok((Vec::new(), Some(KIMI_FRESH)))
            }
        }
    }
}

async fn claude(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    start: Start,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let database = handle.database()?;
    if let Some(conversation) = database.conversation(&record.id).await? {
        return Ok((resume("--resume", &conversation), None));
    }
    let conversation = Conversation::fresh();
    save_conversation(&database, &record.id, &conversation).await?;
    Ok((
        resume("--session-id", &conversation),
        (start == Start::Again).then_some(NO_CONVERSATION),
    ))
}

async fn named(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    flag: &str,
    prefix: &str,
    start: Start,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let database = handle.database()?;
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
