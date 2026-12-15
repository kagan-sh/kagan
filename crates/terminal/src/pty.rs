use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(crate) struct PtySize {
    pub(crate) rows: u16,
    pub(crate) cols: u16,
}

pub(crate) struct CommandBuilder {
    program: OsString,
    args: Vec<OsString>,
    cwd: Option<PathBuf>,
    env_remove: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
}

impl CommandBuilder {
    pub(crate) fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_owned(),
            args: Vec::new(),
            cwd: None,
            env_remove: Vec::new(),
            env: Vec::new(),
        }
    }

    pub(crate) fn args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
    }

    pub(crate) fn cwd(&mut self, dir: PathBuf) {
        self.cwd = Some(dir);
    }

    pub(crate) fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) {
        self.env
            .push((key.as_ref().to_owned(), value.as_ref().to_owned()));
    }

    pub(crate) fn env_remove(&mut self, key: impl AsRef<OsStr>) {
        self.env_remove.push(key.as_ref().to_owned());
    }
}

#[cfg(unix)]
pub(crate) use unix::{Child, MasterPty, SlavePty, openpty};

#[cfg(windows)]
pub(crate) use windows::{Child, MasterPty, SlavePty, openpty};

pub(crate) struct PtyPair {
    pub(crate) master: MasterPty,
    pub(crate) slave: SlavePty,
}

#[cfg(unix)]
mod unix {
    use std::cell::Cell;
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Child as ProcessChild, Command};

    use super::{CommandBuilder, PtyPair, PtySize};

    pub(crate) struct MasterPty {
        fd: OwnedFd,
        writer_taken: Cell<bool>,
    }

    pub(crate) struct SlavePty {
        fd: OwnedFd,
    }

    pub(crate) struct Child(ProcessChild);

    impl CommandBuilder {
        fn into_command(self) -> Command {
            let mut command = Command::new(self.program);
            command.args(self.args);
            if let Some(cwd) = self.cwd {
                command.current_dir(cwd);
            }
            for key in self.env_remove {
                command.env_remove(key);
            }
            for (key, value) in self.env {
                command.env(key, value);
            }
            command
        }
    }

    pub(crate) fn openpty(size: PtySize) -> io::Result<PtyPair> {
        let mut master = -1;
        let mut slave = -1;
        let mut winsize = libc::winsize {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty writes one new fd through each out pointer, and winsize is valid storage.
        if unsafe {
            libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut winsize,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: openpty succeeded and returned two new fds owned here.
        let master = unsafe { OwnedFd::from_raw_fd(master) };
        // SAFETY: openpty succeeded and returned two new fds owned here.
        let slave = unsafe { OwnedFd::from_raw_fd(slave) };
        set_cloexec(master.as_raw_fd())?;
        set_cloexec(slave.as_raw_fd())?;
        Ok(PtyPair {
            master: MasterPty {
                fd: master,
                writer_taken: Cell::new(false),
            },
            slave: SlavePty { fd: slave },
        })
    }

    fn set_cloexec(fd: RawFd) -> io::Result<()> {
        // SAFETY: fcntl only reads flags on an open fd; a bad fd fails with EBADF.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: as above; F_SETFD changes only the close-on-exec flag on the live fd.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    impl MasterPty {
        pub(crate) fn try_clone_reader(&self) -> io::Result<Box<dyn Read + Send>> {
            Ok(Box::new(File::from(self.fd.try_clone()?)))
        }

        pub(crate) fn take_writer(&self) -> io::Result<Box<dyn Write + Send>> {
            if self.writer_taken.replace(true) {
                return Err(io::Error::other("writer already taken"));
            }
            Ok(Box::new(File::from(self.fd.try_clone()?)))
        }

        pub(crate) fn resize(&self, size: PtySize) -> io::Result<()> {
            let winsize = libc::winsize {
                ws_row: size.rows,
                ws_col: size.cols,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            // SAFETY: fd is an open pty master and winsize is valid storage for the ioctl.
            if unsafe {
                libc::ioctl(
                    self.fd.as_raw_fd(),
                    libc::TIOCSWINSZ as _,
                    &raw const winsize,
                )
            } == -1
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        pub(crate) fn as_raw_fd(&self) -> RawFd {
            self.fd.as_raw_fd()
        }
    }

    impl SlavePty {
        #[allow(
            clippy::cast_lossless,
            reason = "TIOCSCTTY is c_uint on macOS while ioctl takes c_ulong"
        )]
        pub(crate) fn spawn_command(&self, builder: CommandBuilder) -> io::Result<Child> {
            let mut command = builder.into_command();
            let slave_fd = self.fd.as_raw_fd();
            // SAFETY: pre_exec runs between fork and exec, and the closure calls only
            // async-signal-safe libc functions on fds owned by this spawn.
            unsafe {
                command.pre_exec(move || {
                    for signo in [
                        libc::SIGCHLD,
                        libc::SIGHUP,
                        libc::SIGINT,
                        libc::SIGQUIT,
                        libc::SIGTERM,
                        libc::SIGALRM,
                    ] {
                        libc::signal(signo, libc::SIG_DFL);
                    }
                    let mut empty = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
                    if libc::sigemptyset(empty.as_mut_ptr()) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    let empty = empty.assume_init();
                    if libc::sigprocmask(libc::SIG_SETMASK, &raw const empty, std::ptr::null_mut())
                        == -1
                    {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    for target in 0..=2 {
                        if libc::dup2(slave_fd, target) == -1 {
                            return Err(io::Error::last_os_error());
                        }
                    }
                    if slave_fd > 2 {
                        libc::close(slave_fd);
                    } else if libc::fcntl(slave_fd, libc::F_SETFD, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            Ok(Child(command.spawn()?))
        }
    }

    impl Child {
        pub(crate) fn process_id(&self) -> u32 {
            self.0.id()
        }

        pub(crate) fn kill(&mut self) -> io::Result<()> {
            self.0.kill()
        }

        pub(crate) fn wait(&mut self) -> io::Result<()> {
            self.0.wait().map(|_| ())
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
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
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::{CommandBuilder, PtyPair, PtySize};

    pub(crate) struct MasterPty {
        con: HPCON,
        reader: File,
        writer: RefCell<Option<File>>,
    }

    pub(crate) struct SlavePty {
        con: HPCON,
    }

    pub(crate) struct Child {
        process: OwnedHandle,
    }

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
        Ok(PtyPair {
            master,
            slave: SlavePty { con },
        })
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

    fn command_line(program: &OsStr, args: &[OsString]) -> io::Result<Vec<u16>> {
        let mut line = Vec::new();
        push_quoted(program, &mut line)?;
        for arg in args {
            line.push(u16::from(b' '));
            push_quoted(arg, &mut line)?;
        }
        line.push(0);
        Ok(line)
    }

    fn environment_block(
        env_remove: &[OsString],
        env: &[(OsString, OsString)],
    ) -> io::Result<Vec<u16>> {
        let mut envs: BTreeMap<String, (OsString, OsString)> = std::env::vars_os()
            .map(|(key, value)| (env_key(&key), (key, value)))
            .collect();
        for key in env_remove {
            envs.remove(&env_key(key));
        }
        for (key, value) in env {
            envs.insert(env_key(key), (key.clone(), value.clone()));
        }
        let mut block = Vec::new();
        for (_, (key, value)) in envs {
            let key_units: Vec<u16> = key.encode_wide().collect();
            let value_units: Vec<u16> = value.encode_wide().collect();
            if key_units.contains(&0) || key_units.contains(&u16::from(b'=')) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "environment key contains a null or '='",
                ));
            }
            if value_units.contains(&0) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "environment value contains a null",
                ));
            }
            block.extend(key_units);
            block.push(u16::from(b'='));
            block.extend(value_units);
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        Ok(block)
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

    fn env_key(key: &OsStr) -> String {
        key.to_string_lossy().to_uppercase()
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

    fn push_quoted(arg: &OsStr, line: &mut Vec<u16>) -> io::Result<()> {
        let units: Vec<u16> = arg.encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "argument contains a null",
            ));
        }
        if !units.is_empty()
            && !units
                .iter()
                .any(|c| matches!(*c, 0x20 | 0x09 | 0x0a | 0x0b | 0x22))
        {
            line.extend_from_slice(&units);
            return Ok(());
        }
        line.push(u16::from(b'"'));
        let mut i = 0;
        while i < units.len() {
            let mut backslashes = 0;
            while i < units.len() && units[i] == u16::from(b'\\') {
                backslashes += 1;
                i += 1;
            }
            if i == units.len() {
                for _ in 0..backslashes * 2 {
                    line.push(u16::from(b'\\'));
                }
                break;
            }
            if units[i] == u16::from(b'"') {
                for _ in 0..=backslashes * 2 {
                    line.push(u16::from(b'\\'));
                }
            } else {
                for _ in 0..backslashes {
                    line.push(u16::from(b'\\'));
                }
            }
            line.push(units[i]);
            i += 1;
        }
        line.push(u16::from(b'"'));
        Ok(())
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

    impl SlavePty {
        pub(crate) fn spawn_command(&self, builder: CommandBuilder) -> io::Result<Child> {
            let CommandBuilder {
                program,
                args,
                cwd,
                env_remove,
                env,
            } = builder;
            let mut command_line = command_line(&program, &args)?;
            let environment = environment_block(&env_remove, &env)?;
            let cwd = cwd_wide(cwd.as_ref())?;
            let mut attributes = AttributeList::new(self.con)?;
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
            // SAFETY: all buffers stay live through the call: command_line is writable and
            // nul-terminated, environment is a valid wide block, and startup/info are valid.
            let created = unsafe {
                CreateProcessW(
                    ptr::null(),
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
            Ok(Child { process })
        }
    }

    impl Child {
        pub(crate) fn process_id(&self) -> u32 {
            // SAFETY: the process handle is open and owned.
            unsafe { GetProcessId(self.process.as_raw_handle()) }
        }

        pub(crate) fn kill(&mut self) -> io::Result<()> {
            // SAFETY: the process handle is open and owned.
            if unsafe { TerminateProcess(self.process.as_raw_handle(), 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        pub(crate) fn wait(&mut self) -> io::Result<()> {
            // SAFETY: the process handle is open and owned; INFINITE waits for it to signal.
            if unsafe { WaitForSingleObject(self.process.as_raw_handle(), INFINITE) }
                != WAIT_OBJECT_0
            {
                return Err(io::Error::last_os_error());
            }
            let mut code = 0_u32;
            // SAFETY: code is valid writable storage and the process handle remains open.
            if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &raw mut code) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}
