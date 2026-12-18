use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;

use crate::{Change, Folder, Watcher};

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

fn watch(watcher: &Watcher, folder: &Path, name: &str) -> (crate::WatchId, Receiver<Change>) {
    let (sender, receiver) = async_channel::unbounded();
    let id = watcher
        .watch(fold(folder), OsString::from(name), move |change| {
            let _ = sender.try_send(change);
        })
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    (id, receiver)
}

fn wait_change(receiver: &Receiver<Change>, timeout: Duration) -> Change {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(change) = receiver.try_recv() {
            return change;
        }
        assert!(
            Instant::now() < deadline,
            "no change arrived within {timeout:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn no_change(receiver: &Receiver<Change>, wait: Duration) {
    thread::sleep(wait);
    if let Ok(change) = receiver.try_recv() {
        panic!("unexpected change: {change:?}");
    }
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
fn twenty_writes_in_a_burst_give_one_change() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "0").unwrap();
    let watcher = Watcher::new();
    let (_, changes) = watch(&watcher, dir.path(), "note.txt");
    let started = Instant::now();
    for count in 1..=20 {
        std::fs::write(&file, count.to_string()).unwrap();
    }
    assert!(started.elapsed() < Duration::from_millis(50));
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
fn a_transient_arm_error_retries_within_the_bound() {
    let mut calls = 0;
    let retried = crate::retry_arm(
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
    let exhausted = crate::retry_arm(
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
    let fatal = crate::retry_arm(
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
