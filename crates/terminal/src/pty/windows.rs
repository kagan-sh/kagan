use std::cell::RefCell;
use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, S_OK, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessId, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::command::{CommandBuilder, PtySize};
use super::windows_launch::{
    check_batch_arguments, env_value, environment_block, is_batch, launch_line, resolve_application,
};

pub(crate) struct PtyPair {
    pub(crate) master: MasterPty,
}

pub(crate) struct MasterPty {
    con: HPCON,
    reader: File,
    writer: RefCell<Option<File>>,
}

pub(crate) struct Child(OwnedHandle);

struct AttributeList {
    data: Vec<usize>,
}

impl AttributeList {
    fn new(con: HPCON) -> io::Result<Self> {
        let mut bytes = 0_usize;
        // SAFETY: a null list with one attribute only queries the required byte size.
        unsafe {
            InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &raw mut bytes);
        }
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut data = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let list_ptr = data.as_mut_ptr().cast();
        // SAFETY: data is writable and at least bytes long, as returned by the size query.
        if unsafe { InitializeProcThreadAttributeList(list_ptr, 1, 0, &raw mut bytes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut list = Self { data };
        // SAFETY: list is initialized for one attribute and con is a live pseudoconsole handle.
        if unsafe {
            UpdateProcThreadAttribute(
                list.as_mut_ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                con as *const c_void,
                size_of::<HPCON>(),
                ptr::null_mut(),
                ptr::null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(list)
    }

    fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.data.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        // SAFETY: the list was initialized in new and is deleted exactly once here.
        unsafe { DeleteProcThreadAttributeList(self.as_mut_ptr()) };
    }
}

pub(crate) fn openpty(size: PtySize) -> io::Result<PtyPair> {
    let (input_read, input_write) = create_pipe()?;
    let (output_read, output_write) = create_pipe()?;
    let size = coord(size)?;
    let mut con: HPCON = 0;
    // SAFETY: the pipe handles are open and con is a valid out pointer.
    let result = unsafe {
        CreatePseudoConsole(
            size,
            input_read.as_raw_handle(),
            output_write.as_raw_handle(),
            0,
            &raw mut con,
        )
    };
    if result != S_OK {
        return Err(io::Error::other(format!(
            "CreatePseudoConsole failed: HRESULT {result:#x}"
        )));
    }
    drop(input_read);
    drop(output_write);
    let master = MasterPty {
        con,
        reader: File::from(output_read),
        writer: RefCell::new(Some(File::from(input_write))),
    };
    Ok(PtyPair { master })
}

fn create_pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut read = ptr::null_mut();
    let mut write = ptr::null_mut();
    // SAFETY: null attributes is allowed, and both out pointers are valid storage.
    if unsafe { CreatePipe(&raw mut read, &raw mut write, ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreatePipe succeeded and returned two new handles owned here.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

fn coord(size: PtySize) -> io::Result<COORD> {
    Ok(COORD {
        X: i16::try_from(size.cols)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "columns too large"))?,
        Y: i16::try_from(size.rows)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "rows too large"))?,
    })
}

fn cwd_wide(cwd: Option<&PathBuf>) -> io::Result<Option<Vec<u16>>> {
    cwd.map(|dir| {
        let dir = if dir.is_relative() {
            std::env::current_dir()?.join(dir)
        } else {
            dir.clone()
        };
        wide_nul(dir.as_os_str())
    })
    .transpose()
}

fn wide_units(value: &OsStr) -> Vec<u16> {
    value.encode_wide().collect()
}

fn wide_nul(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = value.encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains a null",
        ));
    }
    wide.push(0);
    Ok(wide)
}

fn command_prompt() -> io::Result<Vec<u16>> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = vec![0_u16; 260];
    loop {
        // SAFETY: buffer is writable for its length; GetSystemDirectoryW writes at most buffer.len() units.
        let len = unsafe {
            GetSystemDirectoryW(
                buffer.as_mut_ptr(),
                u32::try_from(buffer.len()).map_err(io::Error::other)?,
            )
        };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = len as usize;
        if len < buffer.len() {
            buffer.truncate(len);
            buffer.extend(r"\cmd.exe".encode_utf16());
            buffer.push(0);
            return Ok(buffer);
        }
        buffer.resize(len + 1, 0);
    }
}

impl MasterPty {
    pub(crate) fn try_clone_reader(&self) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(self.reader.try_clone()?))
    }

    pub(crate) fn take_writer(&self) -> io::Result<Box<dyn Write + Send>> {
        self.writer
            .borrow_mut()
            .take()
            .map(|file| Box::new(file) as Box<dyn Write + Send>)
            .ok_or_else(|| io::Error::other("writer already taken"))
    }

    pub(crate) fn resize(&self, size: PtySize) -> io::Result<()> {
        let size = coord(size)?;
        // SAFETY: con is a live pseudoconsole handle owned by this master.
        let result = unsafe { ResizePseudoConsole(self.con, size) };
        if result != S_OK {
            return Err(io::Error::other(format!(
                "ResizePseudoConsole failed: HRESULT {result:#x}"
            )));
        }
        Ok(())
    }
}

impl Drop for MasterPty {
    fn drop(&mut self) {
        // SAFETY: con was created by CreatePseudoConsole and closed once here.
        unsafe { ClosePseudoConsole(self.con) };
    }
}

impl PtyPair {
    pub(crate) fn spawn_command(&self, builder: CommandBuilder) -> io::Result<Child> {
        let CommandBuilder {
            program,
            args,
            cwd,
            env_remove,
            env,
        } = builder;
        let current: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        let path = env_value("PATH", current.iter().cloned(), &env_remove, &env);
        let pathext = env_value("PATHEXT", current.iter().cloned(), &env_remove, &env)
            .or_else(kg_process::pathext);
        let resolved = resolve_application(&program, path.as_deref(), pathext.as_deref())?;
        let resolved_units = wide_units(resolved.as_os_str());
        let argument_units: Vec<Vec<u16>> = args.iter().map(|arg| wide_units(arg)).collect();
        check_batch_arguments(&resolved_units, &argument_units)?;
        let cmd_exe = if is_batch(&resolved_units) {
            Some(command_prompt()?)
        } else {
            None
        };
        let cmd_units = cmd_exe
            .as_deref()
            .map_or(&[][..], |cmd| &cmd[..cmd.len() - 1]);
        let mut command_line = launch_line(&resolved_units, cmd_units, &argument_units)?;
        let application = match cmd_exe {
            Some(cmd) => cmd,
            None => wide_nul(resolved.as_os_str())?,
        };
        let current_units = current
            .into_iter()
            .map(|(key, value)| (wide_units(&key), wide_units(&value)));
        let env_remove_units: Vec<Vec<u16>> =
            env_remove.iter().map(|key| wide_units(key)).collect();
        let env_units: Vec<(Vec<u16>, Vec<u16>)> = env
            .iter()
            .map(|(key, value)| (wide_units(key), wide_units(value)))
            .collect();
        let environment = environment_block(current_units, &env_remove_units, &env_units)?;
        let cwd = cwd_wide(cwd.as_ref())?;
        let mut attributes = AttributeList::new(self.master.con)?;
        // SAFETY: STARTUPINFOEXW and PROCESS_INFORMATION are plain data valid when zeroed.
        let (mut startup, mut info) = unsafe {
            (
                std::mem::zeroed::<STARTUPINFOEXW>(),
                std::mem::zeroed::<PROCESS_INFORMATION>(),
            )
        };
        startup.StartupInfo.cb =
            u32::try_from(size_of::<STARTUPINFOEXW>()).map_err(io::Error::other)?;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = attributes.as_mut_ptr();
        // SAFETY: all buffers stay live through the call and are nul-terminated or valid wide data.
        let created = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                cwd.as_ref().map_or(ptr::null(), Vec::as_ptr),
                &raw const startup.StartupInfo,
                &raw mut info,
            )
        };
        if created == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateProcessW succeeded and returned two new handles owned here.
        let (process, thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess),
                OwnedHandle::from_raw_handle(info.hThread),
            )
        };
        drop(thread);
        Ok(Child(process))
    }
}

impl Child {
    pub(crate) fn process_id(&self) -> u32 {
        // SAFETY: the process handle is open and owned.
        unsafe { GetProcessId(self.0.as_raw_handle()) }
    }

    pub(crate) fn kill(&mut self) -> io::Result<()> {
        // SAFETY: the process handle is open and owned.
        if unsafe { TerminateProcess(self.0.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(crate) fn wait(&mut self) -> io::Result<()> {
        // SAFETY: the process handle is open and owned; INFINITE waits for it to signal.
        if unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error());
        }
        let mut code = 0_u32;
        // SAFETY: code is valid writable storage and the process handle remains open.
        if unsafe { GetExitCodeProcess(self.0.as_raw_handle(), &raw mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
