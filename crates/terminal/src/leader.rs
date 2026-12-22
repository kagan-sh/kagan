#[cfg(unix)]
use kg_process::pid_of;
#[cfg(unix)]
use rustix::process::{WaitId, WaitIdOptions, waitid};

/// How a program ended: its exit code, or the signal that ended it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(u32),
    Signal(i32),
}

// Whether a process has finished, given whether its handle has signalled and the code it reads.
// A running Windows process reads `259` (`STILL_ACTIVE`), and a program can exit with that code too,
// so a code counts only once the handle has signalled.
#[cfg(any(windows, test))]
pub(crate) fn finished_exit(signalled: bool, code: u32) -> Option<Exit> {
    signalled.then_some(Exit::Code(code))
}

// How the program ended, without reaping it: its pid stays ours until the tree kill has
// run, and a reused pid would be someone else's.
#[cfg(unix)]
pub(crate) fn exit(raw: u32) -> Option<Exit> {
    let status = waitid(
        WaitId::Pid(pid_of(raw)?),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
    )
    .ok()??;
    status
        .exit_status()
        .and_then(|code| u32::try_from(code).ok())
        .map(Exit::Code)
        .or_else(|| status.terminating_signal().map(Exit::Signal))
}

#[cfg(windows)]
pub(crate) fn exit(raw: u32) -> Option<Exit> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
    };
    // The child handle stays open until the terminal ends, so the pid
    // cannot be reused while this runs.
    // SAFETY: the handle is opened here and closed on every path below; the out pointer is valid for the call.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, raw);
        if handle.is_null() {
            return None;
        }
        let signalled = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0;
        let mut code = 0_u32;
        let read = signalled && GetExitCodeProcess(handle, &raw mut code) != 0;
        CloseHandle(handle);
        finished_exit(read, code)
    }
}

#[cfg(unix)]
pub(crate) fn wait_exit(raw: u32) {
    let Some(pid) = pid_of(raw) else {
        return;
    };
    loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        ) {
            Err(rustix::io::Errno::INTR) => {}
            Ok(_) | Err(_) => return,
        }
    }
}

#[cfg(windows)]
pub(crate) fn wait_exit(raw: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{
        INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
    };
    // SAFETY: the handle is opened here and closed on every path; waiting on it does not read process memory.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, raw);
        if handle.is_null() {
            return;
        }
        WaitForSingleObject(handle, INFINITE);
        CloseHandle(handle);
    }
}

#[cfg(all(test, unix))]
mod tests;
