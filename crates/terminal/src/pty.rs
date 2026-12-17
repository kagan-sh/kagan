use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

#[cfg(any(windows, test))]
use std::io;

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
pub(crate) use windows::{Child, MasterPty, openpty};

pub(crate) struct PtyPair {
    pub(crate) master: MasterPty,
    #[cfg(unix)]
    pub(crate) slave: SlavePty,
}

#[cfg(any(windows, test))]
fn push_quoted(units: &[u16], line: &mut Vec<u16>) -> io::Result<()> {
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
        line.extend_from_slice(units);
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

#[cfg(any(windows, test))]
fn command_line(program: &[u16], args: &[Vec<u16>]) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    push_quoted(program, &mut line)?;
    for arg in args {
        line.push(u16::from(b' '));
        push_quoted(arg, &mut line)?;
    }
    line.push(0);
    Ok(line)
}

#[cfg(any(windows, test))]
fn batch_command_line(cmd_exe: &[u16], script: &[u16], args: &[Vec<u16>]) -> io::Result<Vec<u16>> {
    if script.contains(&u16::from(b'"')) || script.last() == Some(&u16::from(b'\\')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "batch script path cannot contain a quote or end with a backslash",
        ));
    }
    let mut line = Vec::new();
    line.extend_from_slice(cmd_exe);
    line.extend(" /c \"\"".encode_utf16());
    line.extend_from_slice(script);
    line.push(u16::from(b'"'));
    for arg in args {
        line.push(u16::from(b' '));
        push_quoted(arg, &mut line)?;
    }
    line.push(u16::from(b'"'));
    line.push(0);
    Ok(line)
}

#[cfg(any(windows, test))]
fn launch_line(resolved: &[u16], cmd_exe: &[u16], args: &[Vec<u16>]) -> io::Result<Vec<u16>> {
    if is_batch(resolved) {
        batch_command_line(cmd_exe, resolved, args)
    } else {
        command_line(resolved, args)
    }
}

#[cfg(any(windows, test))]
fn environment_block(
    current: impl IntoIterator<Item = (Vec<u16>, Vec<u16>)>,
    env_remove: &[Vec<u16>],
    env: &[(Vec<u16>, Vec<u16>)],
) -> io::Result<Vec<u16>> {
    use std::collections::BTreeMap;

    let mut envs: BTreeMap<String, (Vec<u16>, Vec<u16>)> = current
        .into_iter()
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
        // Windows per-drive cwd keys (=C:) are not valid environment names; the child cwd sets them.
        if key.first() == Some(&u16::from(b'=')) {
            continue;
        }
        if key.contains(&0) || key.contains(&u16::from(b'=')) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "environment key contains a null or '='",
            ));
        }
        if value.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "environment value contains a null",
            ));
        }
        block.extend(key);
        block.push(u16::from(b'='));
        block.extend(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

#[cfg(any(windows, test))]
fn env_key(key: &[u16]) -> String {
    String::from_utf16_lossy(key).to_uppercase()
}

#[cfg(any(windows, test))]
fn env_key_os(key: &OsStr) -> String {
    key.to_string_lossy().to_uppercase()
}

#[cfg(any(windows, test))]
fn env_value(
    key: &str,
    current: impl IntoIterator<Item = (OsString, OsString)>,
    env_remove: &[OsString],
    env: &[(OsString, OsString)],
) -> Option<OsString> {
    let key = key.to_uppercase();
    let mut found = current
        .into_iter()
        .find_map(|(name, value)| (env_key_os(&name) == key).then_some(value));
    if env_remove.iter().any(|name| env_key_os(name) == key) {
        found = None;
    }
    for (name, value) in env {
        if env_key_os(name) == key {
            found = Some(value.clone());
        }
    }
    found
}

#[cfg(any(windows, test))]
fn resolve_application(
    program: &OsStr,
    path: Option<&OsStr>,
    pathext: Option<&OsStr>,
) -> io::Result<PathBuf> {
    let program_path = std::path::Path::new(program);
    let found = if program_path.is_absolute() || program_path.components().count() > 1 {
        program_path.to_path_buf()
    } else {
        kg_process::find_program(program_path, path, pathext).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("program not found: {}", program.to_string_lossy()),
            )
        })?
    };
    std::path::absolute(found)
}

#[cfg(any(windows, test))]
fn is_batch(program: &[u16]) -> bool {
    has_ascii_suffix(program, ".bat") || has_ascii_suffix(program, ".cmd")
}

#[cfg(any(windows, test))]
fn check_batch_arguments(program: &[u16], args: &[Vec<u16>]) -> io::Result<()> {
    if !is_batch(program) {
        return Ok(());
    }
    for arg in args {
        if arg.contains(&u16::from(b'"')) || arg.contains(&u16::from(b'%')) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "batch-file arguments cannot contain '\"' or '%'",
            ));
        }
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn has_ascii_suffix(units: &[u16], suffix: &str) -> bool {
    let suffix: Vec<u16> = suffix.encode_utf16().collect();
    units.len() >= suffix.len()
        && units[units.len() - suffix.len()..]
            .iter()
            .zip(&suffix)
            .all(|(&unit, &expected)| ascii_lower(unit) == expected)
}

#[cfg(any(windows, test))]
fn ascii_lower(unit: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&unit) {
        unit + 32
    } else {
        unit
    }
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

    impl PtyPair {
        #[allow(
            clippy::cast_lossless,
            reason = "TIOCSCTTY is c_uint on macOS while ioctl takes c_ulong"
        )]
        pub(crate) fn spawn_command(&self, builder: CommandBuilder) -> io::Result<Child> {
            let mut command = builder.into_command();
            let slave_fd = self.slave.fd.as_raw_fd();
            // SAFETY: pre_exec runs between fork and exec; only async-signal-safe libc runs on owned fds.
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

    use super::{
        CommandBuilder, PtyPair, PtySize, check_batch_arguments, env_value, environment_block,
        is_batch, launch_line, resolve_application,
    };

    pub(crate) struct MasterPty {
        con: HPCON,
        reader: File,
        writer: RefCell<Option<File>>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn line_text(line: &[u16]) -> String {
        assert_eq!(line.last(), Some(&0));
        String::from_utf16(&line[..line.len() - 1]).unwrap()
    }

    #[test]
    fn command_line_quotes_like_the_msvc_runtime() {
        let line = command_line(
            &wide("C:\\Program Files\\kg.exe"),
            &[
                wide("plain"),
                wide("two words"),
                wide(""),
                wide("C:\\my dir\\"),
                wide("say \"hi\""),
                wide("a\\\"b"),
            ],
        )
        .unwrap();
        assert_eq!(
            line_text(&line),
            r#""C:\Program Files\kg.exe" plain "two words" "" "C:\my dir\\" "say \"hi\"" "a\\\"b""#
        );
    }

    #[test]
    fn quoting_refuses_a_null() {
        let error = command_line(&wide("kg.exe"), &[vec![u16::from(b'a'), 0]])
            .expect_err("a null cannot reach the command line");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn environment_block_sorts_skips_drive_keys_and_applies_overrides() {
        let block = environment_block(
            vec![
                (wide("=C:"), wide("C:\\project")),
                (wide("Path"), wide("old")),
                (wide("B"), wide("2")),
                (wide("A"), wide("1")),
            ],
            &[wide("b")],
            &[
                (wide("PATH"), wide("new")),
                (wide("C"), wide("3")),
                (wide("=D:"), wide("D:\\")),
            ],
        )
        .unwrap();
        assert_eq!(block, wide("A=1\0C=3\0PATH=new\0\0"));
    }

    #[test]
    fn environment_block_refuses_nulls_and_embedded_equals() {
        let key = environment_block(vec![(wide("A=B"), wide("1"))], &[], &[])
            .expect_err("a key cannot contain '='");
        assert_eq!(key.kind(), io::ErrorKind::InvalidInput);
        let value = environment_block(vec![(wide("A"), vec![u16::from(b'x'), 0])], &[], &[])
            .expect_err("a value cannot contain a null");
        assert_eq!(value.kind(), io::ErrorKind::InvalidInput);
        let empty = environment_block(Vec::<(Vec<u16>, Vec<u16>)>::new(), &[], &[]).unwrap();
        assert_eq!(empty, vec![0, 0]);
    }

    #[test]
    fn env_value_is_case_insensitive_and_honours_removals_and_overrides() {
        let current = vec![(OsString::from("Path"), OsString::from("old"))];
        assert_eq!(
            env_value("PATH", current.clone(), &[], &[]),
            Some(OsString::from("old"))
        );
        assert_eq!(
            env_value("PATH", current.clone(), &[OsString::from("path")], &[]),
            None
        );
        assert_eq!(
            env_value(
                "PATH",
                current,
                &[],
                &[(OsString::from("PATH"), OsString::from("new"))],
            ),
            Some(OsString::from("new"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_program_resolves_on_the_child_path_with_pathext() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("kg-test-agent.cmd");
        std::fs::write(&program, b"echo\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let resolved = resolve_application(
            OsStr::new("kg-test-agent"),
            Some(dir.path().as_os_str()),
            Some(OsStr::new(".CMD")),
        )
        .unwrap();
        assert_eq!(resolved, std::path::absolute(program).unwrap());
    }

    #[test]
    fn launch_line_runs_batch_targets_through_cmd_with_outer_quotes() {
        let line = launch_line(
            &wide(r"C:\Program Files\npm\claude.cmd"),
            &wide(r"C:\Windows\System32\cmd.exe"),
            &[wide("plain"), wide("two words")],
        )
        .unwrap();
        assert_eq!(
            line_text(&line),
            "C:\\Windows\\System32\\cmd.exe /c \"\"C:\\Program Files\\npm\\claude.cmd\" plain \"two words\"\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_batch_name_launches_with_its_resolved_path() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("kg-test-agent.cmd");
        std::fs::write(&program, b"echo\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let resolved = resolve_application(
            OsStr::new("kg-test-agent"),
            Some(dir.path().as_os_str()),
            Some(OsStr::new(".CMD")),
        )
        .unwrap();
        assert!(resolved.is_absolute());
        let resolved_units: Vec<u16> = resolved.to_string_lossy().encode_utf16().collect();
        let line = launch_line(
            &resolved_units,
            &wide(r"C:\Windows\System32\cmd.exe"),
            &[wide("arg")],
        )
        .unwrap();
        let expected = format!(
            r#"C:\Windows\System32\cmd.exe /c ""{}" arg""#,
            resolved.display()
        );
        assert_eq!(line_text(&line), expected);
    }

    #[test]
    fn launch_line_uses_the_resolved_program_as_its_first_token() {
        let line = launch_line(&wide(r"C:\bin\agent.exe"), &[], &[wide("arg")]).unwrap();
        assert_eq!(line_text(&line), r"C:\bin\agent.exe arg");
    }

    #[test]
    fn a_missing_program_is_reported_as_not_found() {
        let error = resolve_application(
            OsStr::new("kg-definitely-missing-program"),
            Some(OsStr::new("/nonexistent")),
            None,
        )
        .expect_err("a missing program cannot start");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn batch_programs_refuse_quotes_and_percent_in_arguments() {
        assert!(
            check_batch_arguments(&wide("C:\\bin\\agent.CMD"), &[wide("safe"), wide("a b")])
                .is_ok()
        );
        for program in ["agent.bat", "AGENT.CMD"] {
            for arg in ["a\"b", "%PATH%"] {
                let error = check_batch_arguments(&wide(program), &[wide(arg)])
                    .expect_err("batch arguments re-parse quotes and percent");
                assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            }
        }
        assert!(
            check_batch_arguments(&wide("C:\\bin\\agent.exe"), &[wide("%PATH%"), wide("a\"b")])
                .is_ok()
        );
    }
}
