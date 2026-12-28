#![cfg_attr(
    unix,
    expect(
        clippy::disallowed_types,
        reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
    )
)]
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::{Change, Folder, FolderEvent, FolderEventKind, Watcher};

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn fold(path: &Path) -> Folder {
    let path = canonical(path);
    let root = root_handle(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    Folder::open(&root, Path::new(""), &path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[cfg(not(windows))]
fn root_handle(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn root_handle(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

fn watched<T>(
    folder: &Path,
    register: impl FnOnce(std::sync::mpsc::Sender<T>) -> std::io::Result<crate::WatchId>,
) -> (crate::WatchId, Receiver<T>) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let id = register(sender).unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    (id, receiver)
}

fn watch(watcher: &Watcher, folder: &Path, name: &str) -> (crate::WatchId, Receiver<Change>) {
    watched(folder, |sender| {
        watcher.watch(fold(folder), OsString::from(name), move |change| {
            let _ = sender.send(change);
        })
    })
}

fn watch_folder(watcher: &Watcher, folder: &Path) -> (crate::WatchId, Receiver<FolderEvent>) {
    watched(folder, |sender| {
        watcher.watch_folder(fold(folder), move |event| {
            let _ = sender.send(event);
        })
    })
}

fn wait_change(receiver: &Receiver<Change>, timeout: Duration) -> Change {
    receiver
        .recv_timeout(timeout)
        .unwrap_or_else(|error| panic!("no change arrived within {timeout:?}: {error}"))
}

fn no_change(receiver: &Receiver<Change>, wait: Duration) {
    match receiver.recv_timeout(wait) {
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        Ok(change) => panic!("unexpected change: {change:?}"),
    }
}

fn wait_folder_event(receiver: &Receiver<FolderEvent>, timeout: Duration) -> FolderEvent {
    receiver
        .recv_timeout(timeout)
        .unwrap_or_else(|error| panic!("no folder event arrived within {timeout:?}: {error}"))
}

#[test]
fn an_in_place_write_fires_once_within_one_second() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "before").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "note.txt");
    let started = Instant::now();
    std::fs::write(&file, "after").unwrap();
    let change = wait_change(&changes, Duration::from_secs(5));
    assert!(!change.ended);
    assert_eq!(change.path, canonical(dir.path()).join("note.txt"));
    assert!(started.elapsed() < Duration::from_secs(1));
    no_change(&changes, Duration::from_millis(250));
}

#[test]
fn an_append_fires() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("log.txt");
    std::fs::write(&file, "one\n").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "log.txt");
    let mut open = OpenOptions::new().append(true).open(&file).unwrap();
    open.write_all(b"two\n").unwrap();
    drop(open);
    let change = wait_change(&changes, Duration::from_secs(5));
    assert!(!change.ended);
    assert_eq!(change.path, canonical(dir.path()).join("log.txt"));
}

#[test]
fn an_atomic_save_fires_and_the_new_file_is_watched() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "old").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "note.txt");
    let temp = dir.path().join(".note.txt.tmp");
    std::fs::write(&temp, "saved").unwrap();
    std::fs::rename(&temp, &file).unwrap();
    let first = wait_change(&changes, Duration::from_secs(5));
    assert!(!first.ended);
    assert_eq!(first.path, canonical(dir.path()).join("note.txt"));
    std::fs::write(&file, "again").unwrap();
    let second = wait_change(&changes, Duration::from_secs(5));
    assert!(!second.ended);
    assert_eq!(second.path, canonical(dir.path()).join("note.txt"));
}

#[test]
fn delete_then_recreate_fires_twice() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "here").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "note.txt");
    std::fs::remove_file(&file).unwrap();
    let first = wait_change(&changes, Duration::from_secs(5));
    assert!(!first.ended);
    assert!(!file.exists());
    std::fs::write(&file, "back").unwrap();
    let second = wait_change(&changes, Duration::from_secs(5));
    assert!(!second.ended);
    assert_eq!(second.path, canonical(dir.path()).join("note.txt"));
}

#[test]
fn a_folder_watch_reports_create_modify_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path());
    let file = root.join("theme.json");
    let watcher = Watcher::new();
    let (id, events) = watch_folder(&watcher, dir.path());
    std::fs::write(&file, "one").unwrap();
    assert_eq!(
        wait_folder_event(&events, Duration::from_secs(5)),
        FolderEvent {
            path: file.clone(),
            kind: FolderEventKind::Created,
        }
    );
    std::fs::write(&file, "second version").unwrap();
    assert_eq!(
        wait_folder_event(&events, Duration::from_secs(5)),
        FolderEvent {
            path: file.clone(),
            kind: FolderEventKind::Modified,
        }
    );
    std::fs::remove_file(&file).unwrap();
    assert_eq!(
        wait_folder_event(&events, Duration::from_secs(5)),
        FolderEvent {
            path: file,
            kind: FolderEventKind::Removed,
        }
    );
    watcher.unwatch(id).unwrap();
    assert_eq!(watcher.folder_count(), 0);
}

#[test]
fn a_removed_watched_folder_reports_itself_and_ends() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("themes");
    std::fs::create_dir(&child).unwrap();
    let path = canonical(&child);
    let watcher = Watcher::new();
    let (_id, events) = watch_folder(&watcher, &child);
    std::fs::remove_dir(&child).unwrap();
    assert_eq!(
        wait_folder_event(&events, Duration::from_secs(5)),
        FolderEvent {
            path,
            kind: FolderEventKind::Removed,
        }
    );
    assert_eq!(watcher.folder_count(), 0);
}

#[test]
fn twenty_writes_in_a_burst_give_one_change() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "0").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "note.txt");
    for count in 1..=20 {
        std::fs::write(&file, count.to_string()).unwrap();
    }
    let change = wait_change(&changes, Duration::from_secs(5));
    assert!(!change.ended);
    no_change(&changes, Duration::from_millis(250));
}

#[test]
fn a_sibling_or_temp_file_alone_gives_none() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "kept").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "note.txt");
    std::fs::write(dir.path().join("sibling.txt"), "other").unwrap();
    std::fs::write(dir.path().join(".note.txt.tmp"), "temp").unwrap();
    no_change(&changes, Duration::from_millis(350));
}

#[test]
fn after_remove_a_write_gives_nothing_and_no_folder_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "kept").unwrap();
    let watcher = Watcher::new();
    let (id, changes) = watch(&watcher, dir.path(), "note.txt");
    watcher.unwatch(id).unwrap();
    assert_eq!(watcher.folder_count(), 0);
    std::fs::write(&file, "changed").unwrap();
    no_change(&changes, Duration::from_millis(300));
}

#[test]
fn a_removed_parent_folder_is_reported_once_and_the_watch_ends() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("child");
    std::fs::create_dir(&child).unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, &child, "future.txt");
    std::fs::remove_dir(&child).unwrap();
    let change = wait_change(&changes, Duration::from_secs(5));
    assert!(change.ended);
    assert_eq!(change.path, canonical(dir.path()).join("child/future.txt"));
    assert_eq!(watcher.folder_count(), 0);
    std::fs::create_dir(&child).unwrap();
    std::fs::write(child.join("future.txt"), "created").unwrap();
    no_change(&changes, Duration::from_millis(300));
}

#[test]
fn a_callback_cannot_watch_or_unwatch_from_the_watch_thread() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "before").unwrap();
    let watcher = Watcher::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    let callback_watcher = watcher.clone();
    let callback_dir = dir.path().to_path_buf();
    let own_id = std::sync::Arc::new(std::sync::Mutex::new(None));
    let callback_id = std::sync::Arc::clone(&own_id);
    let id = watcher
        .watch(fold(dir.path()), OsString::from("note.txt"), move |_| {
            let watch = callback_watcher
                .watch(fold(&callback_dir), OsString::from("other.txt"), |_| {})
                .map(|_| ())
                .map_err(|error| error.to_string());
            let id = *callback_id.lock().unwrap();
            let unwatch = id.map_or_else(
                || Err("the watch id was not set".to_owned()),
                |id| {
                    callback_watcher
                        .unwatch(id)
                        .map_err(|error| error.to_string())
                },
            );
            let _ = sender.send((watch, unwatch));
        })
        .unwrap();
    *own_id.lock().unwrap() = Some(id);
    std::fs::write(&file, "after").unwrap();
    let (watch, unwatch) = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("the callback returned instead of deadlocking");
    assert!(watch.is_err(), "{watch:?}");
    assert!(unwatch.is_err(), "{unwatch:?}");
    assert_eq!(watcher.folder_count(), 1);
    watcher.unwatch(id).unwrap();
    assert_eq!(watcher.folder_count(), 0);
}

#[test]
fn a_transient_arm_error_retries_within_the_bound() {
    let mut calls = 0;
    let retried = crate::retry::retry_arm(
        4,
        || {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
            } else {
                Ok(())
            }
        },
        |error| error.kind() == std::io::ErrorKind::Interrupted,
    );
    assert!(retried.is_ok());
    assert_eq!(calls, 3);

    calls = 0;
    let exhausted = crate::retry::retry_arm(
        4,
        || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
        },
        |error| error.kind() == std::io::ErrorKind::Interrupted,
    );
    assert!(exhausted.is_err());
    assert_eq!(calls, 4);

    calls = 0;
    let fatal = crate::retry::retry_arm(
        4,
        || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        },
        |error| error.kind() == std::io::ErrorKind::Interrupted,
    );
    assert!(fatal.is_err());
    assert_eq!(calls, 1);
}

#[test]
fn watched_names_match_exactly_and_ignore_case_without_allocating() {
    let names = crate::names::Names::new(vec![
        "Note.TXT".encode_utf16().collect(),
        "Ärger.log".encode_utf16().collect(),
    ]);
    let wide = |text: &str| -> Vec<u8> {
        text.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    assert!(names.matches(&wide("Note.TXT")));
    assert!(names.matches(&wide("note.txt")));
    assert!(names.matches(&wide("NOTE.TXT")));
    assert!(names.matches(&wide("ärger.log")));
    assert!(names.matches(&wide("ÄRGER.LOG")));
    assert!(!names.matches(&wide("other.txt")));
    assert!(!names.matches(&wide("note.txt.bak")));
}

#[test]
fn an_all_names_match_takes_every_file_name() {
    let all = crate::names::Names::all();
    assert!(
        all.matches(
            &"anything.txt"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        )
    );
    assert!(all.matches(&[]));
}

#[test]
fn idle_sixteen_watches_stay_asleep() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("watched");
    std::fs::create_dir(&dir).unwrap();
    let watcher = Watcher::new();
    let mut changes = Vec::new();
    for index in 0..16 {
        let name = format!("file-{index}.txt");
        std::fs::write(dir.join(&name), format!("{index}")).unwrap();
        let (_, receiver) = watch(&watcher, &dir, &name);
        changes.push(receiver);
    }
    assert_eq!(watcher.folder_count(), 1);
    thread::sleep(Duration::from_millis(200));
    for receiver in &changes {
        assert!(receiver.try_recv().is_err());
    }
    watcher.reset_wake_count();
    thread::sleep(Duration::from_secs(3));
    for receiver in &changes {
        assert!(receiver.try_recv().is_err());
    }
    assert_eq!(watcher.wake_count(), 0);
}

#[cfg(unix)]
#[test]
fn a_folder_watch_with_a_fifo_still_reports_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = canonical(dir.path());
    let pipe = root.join("pipe.json");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    let watcher = Watcher::new();
    let (id, events) = watch_folder(&watcher, dir.path());
    let theme = root.join("theme.json");
    std::fs::write(&theme, "one").unwrap();
    assert_eq!(
        wait_folder_event(&events, Duration::from_secs(5)),
        FolderEvent {
            path: theme,
            kind: FolderEventKind::Created,
        }
    );
    watcher.unwatch(id).unwrap();
    assert_eq!(watcher.folder_count(), 0);
}
