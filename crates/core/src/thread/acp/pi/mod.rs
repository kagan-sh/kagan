use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use gpui::BackgroundExecutor;
use kg_terminal::Exit;
use serde_json::Value;

use super::client::{AcpCommand, AcpEvent, Launch};
use super::transport::{self, READ_BACKLOG};

mod map;
mod open;
mod rpc;
mod serve;
mod wire;

#[cfg(test)]
#[path = "map_test.rs"]
mod tests;

pub(super) async fn run(
    launch: Launch,
    executor: BackgroundExecutor,
    events: async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
) {
    let mut process = match transport::spawn(&launch) {
        Ok(process) => process,
        Err(error) => {
            fail(&events, error).await;
            return;
        }
    };
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let (input, output, errors) = match transport::pipes(&mut process) {
        Ok(pipes) => pipes,
        Err(error) => {
            fail(&events, error).await;
            return;
        }
    };
    let reader_tail = Arc::clone(&tail);
    let stderr = transport::worker("kg-pi-stderr", move || {
        transport::read_lines(errors, |line| transport::remember(&reader_tail, line));
    });
    if let Err(error) = stderr {
        fail(&events, error).await;
        return;
    }
    let (received, lines) = async_channel::bounded::<String>(READ_BACKLOG);
    let reader = transport::worker("kg-pi-read", move || {
        let mut lines = transport::Lines::new(output);
        while let Some(line) = lines.next() {
            if received.send_blocking(line).is_err() {
                break;
            }
        }
    });
    if let Err(error) = reader {
        fail(&events, error).await;
        return;
    }
    let (outbound, written) = futures::channel::mpsc::unbounded::<Value>();
    let writer = transport::worker("kg-pi-write", move || rpc::write_commands(input, written));
    if let Err(error) = writer {
        fail(&events, error).await;
        return;
    }
    let rpc = rpc::Rpc::new(outbound);
    let (records_tx, records) = async_channel::unbounded::<wire::Record>();
    let pending = Arc::clone(&rpc.pending);
    let task = executor.spawn(async move { rpc::read_records(lines, records_tx, pending).await });
    let failure = serve::serve(&rpc, &launch, records, commands, &events, &executor)
        .await
        .err();
    drop(rpc);
    let exit = transport::exit_status(&mut process, &executor).await;
    let tail = transport::tail_text(&tail).filter(|_| exit != Some(Exit::Code(0)));
    transport::send(
        &events,
        AcpEvent::Ended {
            exit,
            error: transport::join(failure, tail),
        },
    )
    .await;
    drop(task);
}

async fn fail(events: &async_channel::Sender<AcpEvent>, error: impl ToString) {
    transport::send(
        events,
        AcpEvent::Ended {
            exit: None,
            error: Some(error.to_string()),
        },
    )
    .await;
}
