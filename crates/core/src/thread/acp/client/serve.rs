use std::path::PathBuf;

use kg_domain::{EventKind, ThreadCommand, TurnOutcome};

use crate::thread::acp::active::Active;
use crate::thread::acp::event::{AcpError, AcpEvent};
use crate::thread::acp::link::AcpCommand;
use crate::thread::acp::map;
use crate::thread::acp::option::{Options, choose};
use crate::thread::acp::permission::Asking;
use crate::thread::acp::proto::{RpcError, SessionEvent};
use crate::thread::acp::seen::{Repeats, Unread};
use crate::thread::acp::transport::send;

#[cfg(test)]
#[path = "serve_test.rs"]
mod tests;

pub(super) async fn serve(
    session: &mut Active<'_>,
    commands: &async_channel::Receiver<AcpCommand>,
    events: &async_channel::Sender<AcpEvent>,
    mut options: Options,
    cli: PathBuf,
) -> Result<(), AcpError> {
    use futures::FutureExt as _;

    let mut unread = Unread::default();
    let mut repeats = Repeats::default();
    let mut asking = Asking::with_cli(cli);
    let mut sent_commands: Option<Vec<ThreadCommand>> = None;
    loop {
        let step = if let Some(answer) = asking.opening() {
            futures::select_biased! {
                command = commands.recv().fuse() => match command {
                    Ok(command) => Step::Command(command),
                    Err(_) => Step::Closed,
                },
                update = session.read_update().fuse() => Step::Update(update.map(Box::new)),
                answer = answer.recv().fuse() => Step::Answer(answer),
            }
        } else {
            futures::select_biased! {
                command = commands.recv().fuse() => match command {
                    Ok(command) => Step::Command(command),
                    Err(_) => Step::Closed,
                },
                update = session.read_update().fuse() => Step::Update(update.map(Box::new)),
            }
        };
        match step {
            Step::Update(Some(message)) => {
                heard(
                    *message,
                    events,
                    &mut unread,
                    &mut repeats,
                    &mut asking,
                    &mut options,
                    &mut sent_commands,
                )
                .await;
            }
            Step::Answer(answer) => asking.answered(answer),
            Step::Command(AcpCommand::Prompt(prompt)) => session.send_prompt_blocks(prompt)?,
            Step::Command(AcpCommand::Cancel) => {
                session.connection().cancel(session.session_id())?;
                asking.cancel();
            }
            Step::Command(AcpCommand::SetOption { option, value }) => {
                choose(session, events, &mut options, &mut asking, option, value).await;
            }
            // The update stream closes when the agent's output ends, and the commands when the
            // thread does. Either way the connection is over, not failed: the exit and the tail
            // say how it ended.
            Step::Update(None) | Step::Closed => return Ok(()),
        }
    }
}

enum Step {
    Update(Option<Box<SessionEvent>>),
    Command(AcpCommand),
    Answer(Result<crate::workspace::Reply, async_channel::RecvError>),
    Closed,
}

async fn heard(
    message: SessionEvent,
    events: &async_channel::Sender<AcpEvent>,
    unread: &mut Unread,
    repeats: &mut Repeats,
    asking: &mut Asking,
    options: &mut Options,
    commands: &mut Option<Vec<ThreadCommand>>,
) {
    match message {
        SessionEvent::PromptResponse(response) => {
            let (outcome, error) = match response {
                Ok(response) => map::outcome(response.stop_reason),
                Err(error) => (TurnOutcome::Failed, Some(error.to_string())),
            };
            repeats.clear();
            send(events, AcpEvent::TurnDone { outcome, error }).await;
        }
        other => {
            answer(other, events, unread, repeats, asking, options, commands).await;
        }
    }
}

fn emit_commands(last: Option<&[ThreadCommand]>, next: &[ThreadCommand]) -> bool {
    last.is_none_or(|last| last != next)
}

async fn answer(
    event: SessionEvent,
    events: &async_channel::Sender<AcpEvent>,
    unread: &mut Unread,
    repeats: &mut Repeats,
    asking: &mut Asking,
    options: &mut Options,
    commands: &mut Option<Vec<ThreadCommand>>,
) {
    match event {
        SessionEvent::Notification(notification) => {
            let name = notification.update.kind();
            match map::read(notification.update) {
                Some(map::Update::Message(chunk)) => {
                    send(
                        events,
                        AcpEvent::Chunk {
                            thought: false,
                            text: chunk.text,
                            message_id: chunk.message_id,
                        },
                    )
                    .await;
                }
                Some(map::Update::Thought(chunk)) => {
                    send(
                        events,
                        AcpEvent::Chunk {
                            thought: true,
                            text: chunk.text,
                            message_id: chunk.message_id,
                        },
                    )
                    .await;
                }
                Some(map::Update::Tool(tool)) => {
                    if !repeats.repeats(&tool) {
                        send(events, AcpEvent::Log(EventKind::Tool(tool))).await;
                    }
                }
                Some(map::Update::Plan(entries)) => {
                    send(events, AcpEvent::Log(EventKind::Plan { entries })).await;
                }
                Some(map::Update::Usage { used, size }) => {
                    send(events, AcpEvent::Log(EventKind::Usage { used, size })).await;
                }
                Some(update @ (map::Update::Mode(_) | map::Update::Config(_))) => {
                    if options.changed(update) {
                        send(
                            events,
                            AcpEvent::Log(EventKind::Options {
                                options: options.list.clone(),
                            }),
                        )
                        .await;
                    }
                }
                Some(map::Update::Commands(next)) => {
                    if emit_commands(commands.as_deref(), &next) {
                        *commands = Some(next.clone());
                        send(
                            events,
                            AcpEvent::Log(EventKind::Commands { commands: next }),
                        )
                        .await;
                    }
                }
                Some(map::Update::Cursor(cursor)) => {
                    send(events, AcpEvent::Cursor(cursor)).await;
                }
                None => {
                    unread.once(&name, || {
                        format!("the agent sent {name}, which kagan does not draw yet")
                    });
                }
            }
        }
        SessionEvent::Request(request, responder) => {
            asking.ask(request, responder, events).await;
        }
        // The protocol answers a request kagan drops with an error, so its caller never waits; the
        // log says which one, once, so a dialect kagan does not know is visible.
        SessionEvent::UnknownRequest { method, responder } => {
            unread.once(&method, || {
                format!("the agent asked for {method}, which kagan does not serve yet")
            });
            let _ = responder.respond_error(RpcError::method_not_found());
        }
        SessionEvent::PromptResponse(_) => {}
    }
}
