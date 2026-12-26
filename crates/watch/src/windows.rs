use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::fs::MetadataExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Component, Path, PathBuf};
use std::ptr;
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, FALSE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_NOTIFY_CHANGE_CREATION,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    OPEN_EXISTING, ReadDirectoryChangesW, SYNCHRONIZE, VOLUME_NAME_DOS,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
    PostQueuedCompletionStatus,
};
use windows_sys::Win32::System::Threading::INFINITE;

use crate::names::Names;
use crate::source::{Filter, Fingerprint, Folder, SourceEvent};

const BUFFER_BYTES: usize = 16 * 1024;
const REARM_ATTEMPTS: usize = 4;
const NOTIFY_FILTER: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_DIR_NAME
    | FILE_NOTIFY_CHANGE_LAST_WRITE
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_CREATION;
const HEADER_BYTES: usize = std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
const WAKE_KEY: usize = usize::MAX;

pub(crate) struct Platform {
    port: Arc<OwnedHandle>,
    folders: BTreeMap<u64, FolderWatch>,
}

pub(crate) struct Wake {
    port: Arc<OwnedHandle>,
}

struct FolderWatch {
    names: Names,
    handle: File,
    request: Box<Request>,
    pending: bool,
    removed: bool,
    gone: bool,
}

struct Request {
    overlapped: OVERLAPPED,
    buffer: [u8; BUFFER_BYTES],
}

impl Default for Request {
    fn default() -> Self {
        Self {
            overlapped: OVERLAPPED::default(),
            buffer: [0; BUFFER_BYTES],
        }
    }
}

// SAFETY: only the watch thread touches a request after it moves into the thread,
// and the pending kernel I/O is the only writer until its completion is received.
unsafe impl Send for Request {}

pub(crate) fn new() -> io::Result<(Platform, Wake)> {
    // SAFETY: INVALID_HANDLE_VALUE and a null existing port ask for a new completion port.
    let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, ptr::null_mut(), 0, 1) };
    if port.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateIoCompletionPort returned a new completion port handle owned here.
    let port = Arc::new(unsafe { OwnedHandle::from_raw_handle(port) });
    Ok((
        Platform {
            port: Arc::clone(&port),
            folders: BTreeMap::new(),
        },
        Wake { port },
    ))
}

impl Wake {
    pub(crate) fn wake(&self) -> io::Result<()> {
        // SAFETY: the completion port is open and a null overlapped pointer posts a wake packet.
        let posted = unsafe {
            PostQueuedCompletionStatus(self.port.as_raw_handle(), 0, WAKE_KEY, ptr::null())
        };
        if posted == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Platform {
    pub(crate) fn add_folder(
        &mut self,
        id: u64,
        folder: &Folder,
        filter: &Filter,
        _entries: Option<&crate::source::Snapshot>,
    ) -> io::Result<()> {
        if let Some(watch) = self.folders.get_mut(&id) {
            if watch.removed || watch.gone {
                return Err(io::Error::other("the watch folder is gone"));
            }
            watch.names = watch_names(filter);
            return Ok(());
        }
        let key = usize::try_from(id)
            .ok()
            .filter(|key| *key != WAKE_KEY)
            .ok_or_else(|| io::Error::other("the watch folder id does not fit"))?;
        let handle = folder.dir.try_clone()?;
        // SAFETY: both handles are open and the port belongs to this watcher.
        let associated = unsafe {
            CreateIoCompletionPort(handle.as_raw_handle(), self.port.as_raw_handle(), key, 1)
        };
        if associated.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut watch = FolderWatch {
            names: watch_names(filter),
            handle,
            request: Box::new(Request::default()),
            pending: false,
            removed: false,
            gone: false,
        };
        watch.start_read()?;
        self.folders.insert(id, watch);
        Ok(())
    }

    pub(crate) fn remove_folder(&mut self, id: u64) {
        let Some(watch) = self.folders.get_mut(&id) else {
            return;
        };
        watch.removed = true;
        if !watch.pending {
            self.folders.remove(&id);
            return;
        }
        // SAFETY: the folder handle and boxed request stay alive until its completion is dequeued.
        let _ = unsafe {
            CancelIoEx(
                watch.handle.as_raw_handle(),
                &raw const watch.request.overlapped,
            )
        };
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<SourceEvent>> {
        let Some(completion) = dequeue(&self.port, wait_millis(timeout))? else {
            return Ok(Vec::new());
        };
        let mut events = Vec::new();
        if completion.key == WAKE_KEY {
            return Ok(events);
        }
        let Ok(id) = u64::try_from(completion.key) else {
            return Ok(events);
        };
        let mut remove = false;
        if let Some(watch) = self.folders.get_mut(&id) {
            watch.pending = false;
            if watch.removed {
                remove = true;
            } else if !watch.gone {
                watch.complete(id, completion.failed, completion.transferred, &mut events);
            }
        }
        if remove {
            self.folders.remove(&id);
        }
        Ok(events)
    }
}

struct Completion {
    transferred: u32,
    key: usize,
    failed: Option<io::Error>,
}

fn dequeue(port: &OwnedHandle, timeout: u32) -> io::Result<Option<Completion>> {
    let mut transferred = 0_u32;
    let mut key = 0_usize;
    let mut overlapped: *mut OVERLAPPED = ptr::null_mut();
    // SAFETY: the port is open and the out pointers are valid for the call.
    let completed = unsafe {
        GetQueuedCompletionStatus(
            port.as_raw_handle(),
            &raw mut transferred,
            &raw mut key,
            &raw mut overlapped,
            timeout,
        )
    };
    if completed == 0 && overlapped.is_null() {
        let error = io::Error::last_os_error();
        return if is_error(&error, WAIT_TIMEOUT) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    let failed = (completed == 0).then(io::Error::last_os_error);
    Ok(Some(Completion {
        transferred,
        key,
        failed,
    }))
}

impl Drop for Platform {
    fn drop(&mut self) {
        let mut pending = 0_usize;
        for watch in self.folders.values() {
            if watch.pending {
                // SAFETY: the handle and request stay alive until the completion packet is drained.
                let _ = unsafe {
                    CancelIoEx(
                        watch.handle.as_raw_handle(),
                        &raw const watch.request.overlapped,
                    )
                };
                pending += 1;
            }
        }
        while pending > 0 {
            let Ok(Some(completion)) = dequeue(&self.port, INFINITE) else {
                break;
            };
            if completion.key != WAKE_KEY {
                pending = pending.saturating_sub(1);
            }
        }
    }
}

impl FolderWatch {
    fn start_read(&mut self) -> io::Result<()> {
        let request = &mut *self.request;
        request.overlapped = OVERLAPPED::default();
        // SAFETY: `self.handle` is an open folder handle associated with the completion port,
        // the buffer is writable, and the boxed request stays put until its completion arrives.
        let started = unsafe {
            ReadDirectoryChangesW(
                self.handle.as_raw_handle(),
                request.buffer.as_mut_ptr().cast(),
                u32::try_from(BUFFER_BYTES).unwrap_or(u32::MAX),
                FALSE,
                NOTIFY_FILTER,
                ptr::null_mut(),
                &raw mut request.overlapped,
                None,
            )
        };
        if started == 0 {
            let error = io::Error::last_os_error();
            if !is_error(&error, ERROR_IO_PENDING) {
                return Err(error);
            }
        }
        self.pending = true;
        Ok(())
    }

    fn complete(
        &mut self,
        id: u64,
        failed: Option<io::Error>,
        transferred: u32,
        events: &mut Vec<SourceEvent>,
    ) {
        if let Some(error) = failed {
            self.read_failed(id, &error, events);
            return;
        }
        if transferred == 0 || self.changed_in_buffer(transferred) {
            events.push(SourceEvent::Activity(id));
        }
        if let Err(error) = self.start_read() {
            self.read_failed(id, &error, events);
        }
    }

    fn read_failed(&mut self, id: u64, error: &io::Error, events: &mut Vec<SourceEvent>) {
        if is_error(error, ERROR_NOTIFY_ENUM_DIR) {
            events.push(SourceEvent::Activity(id));
            if crate::retry::retry_arm(
                REARM_ATTEMPTS,
                || self.start_read(),
                |error| is_error(error, ERROR_NOTIFY_ENUM_DIR),
            )
            .is_ok()
            {
                return;
            }
        }
        if !self.gone {
            self.gone = true;
            events.push(SourceEvent::Gone(id));
        }
    }

    fn changed_in_buffer(&self, transferred: u32) -> bool {
        let Ok(len) = usize::try_from(transferred) else {
            return true;
        };
        let Some(bytes) = self.request.buffer.get(..len) else {
            return true;
        };
        let mut offset = 0_usize;
        while let Some(next) = u32_at(bytes, offset) {
            let Some(length) = u32_at(bytes, offset + 8) else {
                break;
            };
            let Some(name_start) = offset.checked_add(HEADER_BYTES) else {
                break;
            };
            let Ok(length) = usize::try_from(length) else {
                break;
            };
            if !length.is_multiple_of(2) {
                break;
            }
            let Some(name_end) = name_start.checked_add(length) else {
                break;
            };
            let Some(raw) = bytes.get(name_start..name_end) else {
                break;
            };
            if self.names.matches(raw) {
                return true;
            }
            let Ok(next) = usize::try_from(next) else {
                break;
            };
            if next == 0 {
                break;
            }
            let Some(new_offset) = offset.checked_add(next) else {
                break;
            };
            if next < HEADER_BYTES || new_offset >= len {
                break;
            }
            offset = new_offset;
        }
        false
    }
}

fn watch_names(filter: &Filter) -> Names {
    match filter {
        Filter::Names(names) => Names::new(names.iter().map(|name| name.encode_wide().collect())),
        Filter::All => Names::all(),
    }
}

pub(crate) fn entry_names(folder: &Folder) -> io::Result<Vec<OsString>> {
    std::fs::read_dir(final_path(&folder.dir)?)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect()
}

pub(crate) fn open_folder(root: &File, relative: &Path, absolute: &Path) -> io::Result<Folder> {
    let root_path = final_path(root)?;
    let mut current = root_path.clone();
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                current.push(part);
                open_directory(&current)?;
            }
            Component::CurDir => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the watch folder path leaves its root",
                ));
            }
        }
    }
    let dir = open_directory(absolute)?;
    if !final_path(&dir)?.starts_with(&root_path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the watch folder is outside its root",
        ));
    }
    Ok(Folder {
        path: absolute.to_path_buf(),
        dir,
    })
}

pub(crate) fn fingerprint(folder: &Folder, name: &OsStr) -> Option<Fingerprint> {
    let parent = final_path(&folder.dir).ok()?;
    let file = create_file(
        &parent.join(name),
        FILE_READ_ATTRIBUTES,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
    )
    .ok()?;
    // SAFETY: every field is a plain integer, so zeroes are a valid initial value.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `file` is open and `info` is a valid out pointer for its file information.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
    if ok == 0 {
        return None;
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    let time = (u64::from(info.ftLastWriteTime.dwHighDateTime) << 32)
        | u64::from(info.ftLastWriteTime.dwLowDateTime);
    Some(Fingerprint {
        dev: u64::from(info.dwVolumeSerialNumber),
        ino: index,
        size,
        mtime_ns: i128::from(time) * 100,
    })
}

fn open_directory(path: &Path) -> io::Result<File> {
    let file = create_file(
        path,
        FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED | FILE_FLAG_OPEN_REPARSE_POINT,
    )?;
    let attributes = file.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the watch folder is a link",
        ));
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the watch folder is not a directory",
        ));
    }
    Ok(file)
}

fn create_file(path: &Path, access: u32, flags: u32) -> io::Result<File> {
    let wide = wide_path(path)?;
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: `wide` is NUL-terminated, null security attributes and template are allowed,
    // and the returned handle is owned by this function.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            share,
            ptr::null(),
            OPEN_EXISTING,
            flags,
            ptr::null_mut(),
        )
    };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateFileW returned a new open handle owned here.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok(File::from(owned))
}

fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path contains NUL",
        ));
    }
    wide.push(0);
    Ok(wide)
}

fn final_path(file: &File) -> io::Result<PathBuf> {
    const MAX_FINAL_PATH_CHARS: usize = 32_768;
    let flags = FILE_NAME_NORMALIZED | VOLUME_NAME_DOS;
    let mut buffer = vec![0_u16; MAX_FINAL_PATH_CHARS];
    let capacity =
        u32::try_from(buffer.len()).map_err(|_| io::Error::other("final path is too long"))?;
    // SAFETY: `file` is open and `buffer` is writable for its length.
    let written = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), capacity, flags)
    };
    if written == 0 {
        return Err(io::Error::last_os_error());
    }
    let written =
        usize::try_from(written).map_err(|_| io::Error::other("final path is too long"))?;
    if written >= buffer.len() {
        return Err(io::Error::other("final path did not fit the buffer"));
    }
    buffer.truncate(written);
    Ok(PathBuf::from(OsString::from_wide(&buffer)))
}

fn wait_millis(timeout: Option<Duration>) -> u32 {
    let Some(duration) = timeout else {
        return INFINITE;
    };
    let nanos = duration.as_nanos();
    if nanos == 0 {
        return 0;
    }
    let millis = nanos.saturating_add(999_999) / 1_000_000;
    match u32::try_from(millis) {
        Ok(millis) if millis < INFINITE => millis,
        _ => INFINITE - 1,
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let raw: [u8; 4] = bytes.get(at..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

fn is_error(error: &io::Error, expected: u32) -> bool {
    error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()) == Some(expected)
}
