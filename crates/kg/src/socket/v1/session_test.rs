use std::io;
use std::sync::mpsc;

use super::*;
use crate::socket::v1::transport::Transport;

struct PausedShutdown {
    entered: Mutex<Option<mpsc::Sender<()>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
    shut: Arc<AtomicBool>,
}

impl Transport for PausedShutdown {
    fn read(&self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&self) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&self) {
        if let Some(entered) = kg_process::lock(&self.entered).take() {
            let _ = entered.send(());
        }
        if let Some(release) = kg_process::lock(&self.release).take() {
            let _ = release.recv();
        }
        self.shut.store(true, Ordering::Release);
    }
}

#[test]
fn concurrent_disconnect_waits_for_transport_shutdown() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let shut = Arc::new(AtomicBool::new(false));
    let conn = Conn::new(PausedShutdown {
        entered: Mutex::new(Some(entered_tx)),
        release: Mutex::new(Some(release_rx)),
        shut: Arc::clone(&shut),
    });
    let (session, _stopped) = Session::open_with(conn, false);
    let first = Arc::clone(&session);
    let first_handle = thread::spawn(move || first.disconnect());
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first disconnect entered shutdown");

    let second = Arc::clone(&session);
    let (second_done_tx, second_done_rx) = mpsc::channel();
    let second_handle = thread::spawn(move || {
        second.disconnect();
        let _ = second_done_tx.send(());
    });

    assert!(
        second_done_rx
            .recv_timeout(Duration::from_millis(50))
            .is_err(),
        "second disconnect returned before transport shutdown finished"
    );
    let _ = release_tx.send(());
    second_done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("second disconnect completed");
    assert!(shut.load(Ordering::Acquire));
    first_handle.join().expect("first disconnect joined");
    second_handle.join().expect("second disconnect joined");
}

struct BlockedWrite {
    entered: Mutex<Option<mpsc::Sender<()>>>,
}

impl Transport for BlockedWrite {
    fn read(&self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
        if let Some(entered) = kg_process::lock(&self.entered).take() {
            let _ = entered.send(());
            thread::sleep(Duration::from_millis(100));
        }
        Ok(buf.len())
    }

    fn flush(&self) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&self) {}
}

#[test]
fn coalesced_events_replace_queued_entries_in_place() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, _release_rx) = mpsc::channel::<()>();
    let conn = Conn::new(BlockedWrite {
        entered: Mutex::new(Some(entered_tx)),
    });
    let (session, _stopped) = Session::open_with(conn, false);
    let key = CoalesceKey::Workspace;
    assert!(session.send_coalesced(
        key.clone(),
        &HostFrame::Event(HostEvent::WorkspaceChanged {
            generation: 1,
            projects: Vec::new(),
            threads: Vec::new(),
            environments: Vec::new(),
        }),
    ));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("writer entered its first write");
    for generation in 2..=10 {
        assert!(session.send_coalesced(
            key.clone(),
            &HostFrame::Event(HostEvent::WorkspaceChanged {
                generation,
                projects: Vec::new(),
                threads: Vec::new(),
                environments: Vec::new(),
            }),
        ));
    }
    let outbound = kg_process::lock(&session.outbound);
    assert_eq!(outbound.queue.len(), 1);
    assert!(outbound.queue[0].line.contains("\"generation\":10"));
    drop(outbound);
    let _ = release_tx.send(());
    session.disconnect();
}

#[test]
fn spawn_job_runs_off_the_session_thread_on_tokio() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let conn = Conn::new(PausedShutdown {
        entered: Mutex::new(None),
        release: Mutex::new(None),
        shut: Arc::new(AtomicBool::new(false)),
    });
    let (session, _stopped) = Session::open_with(conn, false);
    let started = spawn_job(&session, move || {
        let name = thread::current().name().map(str::to_owned);
        let _ = entered_tx.send(name);
        HostFrame::Grid { id: 1, grid: None }
    });
    assert!(started);
    let name = entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("job ran");
    assert_ne!(name.as_deref(), Some("kg-socket-v1-job"));
    session.disconnect();
}
