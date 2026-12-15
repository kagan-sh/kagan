use std::{
    cell::RefCell,
    fmt::Write as _,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    rc::Rc,
};

use rquickjs::{
    Ctx, Error as JsError, Module, Result as JsResult,
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
};

use crate::{
    ScriptError, builtins,
    error::module_message,
    host::{GlobalBinding, HostModules, is_identifier},
};

pub(crate) const MAX_MODULE_BYTES: u64 = 8 * 1024 * 1024;
const BUILTIN_MODULES: &[&str] = &["console", "crypto", "os", "path", "process"];
const REFUSED_MODULES: &[&str] = &["buffer", "zlib", "net", "url", "websocket"];
const RESERVED_GLOBALS: &[&str] = &[
    "console",
    "crypto",
    "os",
    "path",
    "process",
    "URL",
    "URLSearchParams",
    "TextEncoder",
    "TextDecoder",
    "setTimeout",
    "setInterval",
    "clearTimeout",
    "clearInterval",
    "queueMicrotask",
    "globalThis",
];

pub(crate) fn validate_host_modules(hosts: &HostModules) -> Result<(), ScriptError> {
    for name in hosts.module_names() {
        if name.is_empty()
            || name.starts_with('.')
            || name.contains('\\')
            || name.contains('\0')
            || name.chars().any(|ch| {
                !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '@'))
            })
            || is_builtin(name)
            || is_refused(name)
        {
            return Err(config_error(format!(
                "`{name}` cannot be registered as a host module"
            )));
        }
        let module = hosts.find_module(name).ok_or_else(|| {
            config_error(format!("`{name}` cannot be registered as a host module"))
        })?;
        for function in module.function_names() {
            if !is_identifier(function) {
                return Err(config_error(format!(
                    "HostModule `{name}` registered `{function}`, which is not a JavaScript identifier"
                )));
            }
        }
    }
    for (name, binding) in hosts.globals() {
        if !is_identifier(name) || name.starts_with("__kg_") || RESERVED_GLOBALS.contains(&name) {
            return Err(config_error(format!(
                "`{name}` cannot be registered as a host global"
            )));
        }
        if let GlobalBinding::Object(global) = binding {
            for function in global.function_names() {
                if !is_identifier(function) {
                    return Err(config_error(format!(
                        "HostGlobal `{name}` registered `{function}`, which is not a JavaScript identifier"
                    )));
                }
            }
        }
    }
    Ok(())
}

fn config_error(message: String) -> ScriptError {
    ScriptError::Config { message }
}

fn is_builtin(name: &str) -> bool {
    BUILTIN_MODULES.contains(&name)
}

fn is_refused(name: &str) -> bool {
    name.starts_with("node:") || REFUSED_MODULES.contains(&name) || name.starts_with("gpui-")
}

fn is_relative(name: &str) -> bool {
    name == "." || name == ".." || name.starts_with("./") || name.starts_with("../")
}

fn is_absolute_specifier(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with('/')
        || name.starts_with('\\')
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\'))
}

pub(crate) fn resolve_entry(root: &Path, entry: &str) -> Result<String, ScriptError> {
    if is_absolute_specifier(entry) || entry.contains('\\') || entry.contains('\0') {
        return Err(ScriptError::Module {
            specifier: entry.to_owned(),
        });
    }
    resolve_relative_path(root, &[], entry).map_err(|()| ScriptError::Module {
        specifier: entry.to_owned(),
    })
}

fn resolve_relative_path(root: &Path, base_dir: &[String], specifier: &str) -> Result<String, ()> {
    if specifier.contains('\\') || specifier.contains('\0') {
        return Err(());
    }
    let mut components: Vec<String> = base_dir.to_vec();
    for part in specifier.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(()),
            part if part.contains(':') => return Err(()),
            part => components.push(part.to_owned()),
        }
    }
    if components.is_empty() {
        return Err(());
    }
    if file_exists_in_root(root, &components).map_err(|_| ())? {
        return Ok(components.join("/"));
    }
    let last = components.pop().ok_or(())?;
    components.push(format!("{last}.js"));
    if file_exists_in_root(root, &components).map_err(|_| ())? {
        return Ok(components.join("/"));
    }
    Err(())
}

fn file_exists_in_root(root: &Path, components: &[String]) -> Result<bool, String> {
    let mut current = root.to_path_buf();
    for component in components {
        current.push(component);
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        if metadata.file_type().is_symlink() {
            return Err("symlink refused".into());
        }
    }
    let metadata = fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Ok(false);
    }
    let canonical = current.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(root) {
        return Err("outside the plugin root".into());
    }
    Ok(true)
}

fn read_capped(mut file: fs::File) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_MODULE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if u64::try_from(bytes.len()).is_ok_and(|len| len > MAX_MODULE_BYTES) {
        return Err(format!("module is larger than {MAX_MODULE_BYTES} bytes"));
    }
    Ok(bytes)
}

#[cfg(unix)]
pub(crate) fn read_module(root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    use std::{
        ffi::CString,
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::ffi::OsStrExt,
        },
    };

    let root_path =
        CString::new(root.as_os_str().as_bytes()).map_err(|_| "invalid root".to_owned())?;
    // SAFETY: `root_path` is a valid NUL-terminated path and the flags need no mode argument.
    let fd = unsafe {
        libc::open(
            root_path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: `fd` was just returned by `open` and is owned here.
    let mut directory = unsafe { OwnedFd::from_raw_fd(fd) };
    let components: Vec<&str> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let (last, parents) = components
        .split_last()
        .ok_or_else(|| "module path is empty".to_owned())?;
    for component in parents {
        let name = CString::new(*component).map_err(|_| "invalid module path".to_owned())?;
        // SAFETY: `name` is a valid NUL-terminated single component and `directory` is an open directory.
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // SAFETY: `fd` was just returned by `openat` and is owned here.
        directory = unsafe { OwnedFd::from_raw_fd(fd) };
    }
    let name = CString::new(*last).map_err(|_| "invalid module path".to_owned())?;
    // SAFETY: `name` is a valid NUL-terminated single component and `directory` is an open directory.
    let fd = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: `fd` was just returned by `openat` and is owned here.
    let file = fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("module is not a file".into());
    }
    read_capped(file)
}

#[cfg(not(unix))]
pub(crate) fn read_module(root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let components: Vec<&str> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let (last, parents) = components
        .split_last()
        .ok_or_else(|| "module path is empty".to_owned())?;
    let mut current = root.to_path_buf();
    for component in parents {
        current.push(component);
        let metadata = fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("not a directory inside the plugin root".into());
        }
    }
    current.push(last);
    let metadata = fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("module is not a file".into());
    }
    let file = open_no_follow(&current).map_err(|error| error.to_string())?;
    read_capped(file)
}

#[cfg(not(unix))]
fn open_no_follow(path: &Path) -> std::io::Result<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "opening files without following links is unsupported on this platform",
        ))
    }
}

fn base_directory(base: &str) -> Result<Vec<String>, ()> {
    let relative = base.strip_prefix("file:").ok_or(())?;
    let mut components: Vec<String> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    components.pop();
    Ok(components)
}

#[derive(Clone)]
pub(crate) struct ScriptLoader {
    root: PathBuf,
    hosts: Rc<HostModules>,
    module_error: Rc<RefCell<Option<String>>>,
}

impl ScriptLoader {
    pub(crate) fn new(
        root: PathBuf,
        hosts: Rc<HostModules>,
        module_error: Rc<RefCell<Option<String>>>,
    ) -> Self {
        Self {
            root,
            hosts,
            module_error,
        }
    }

    fn fail(&self, specifier: &str, message: String) -> JsError {
        *self.module_error.borrow_mut() = Some(specifier.to_owned());
        JsError::new_resolving_message("", specifier, message)
    }
}

impl Resolver for ScriptLoader {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> JsResult<String> {
        if is_refused(name) {
            return Err(self.fail(name, module_message(name)));
        }
        if is_relative(name) {
            let Ok(base_dir) = base_directory(base) else {
                return Err(self.fail(
                    name,
                    format!("cannot resolve module `{name}` from `{base}`"),
                ));
            };
            return match resolve_relative_path(&self.root, &base_dir, name) {
                Ok(relative) => Ok(format!("file:{relative}")),
                Err(()) => Err(self.fail(name, module_message(name))),
            };
        }
        if is_absolute_specifier(name) {
            return Err(self.fail(name, module_message(name)));
        }
        if is_builtin(name) {
            return Ok(format!("builtin:{name}"));
        }
        if self.hosts.has_module(name) {
            return Ok(format!("host:{name}"));
        }
        Err(self.fail(name, module_message(name)))
    }
}

impl Loader for ScriptLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> JsResult<Module<'js, Declared>> {
        if let Some(builtin) = name.strip_prefix("builtin:") {
            let source = builtins::module_source(builtin)
                .ok_or_else(|| self.fail(builtin, module_message(builtin)))?;
            return Module::declare(ctx.clone(), name, source);
        }
        if let Some(host) = name.strip_prefix("host:") {
            let module = self
                .hosts
                .find_module(host)
                .ok_or_else(|| self.fail(host, module_message(host)))?;
            let mut source = String::new();
            for function in module.sync_declarations() {
                let _ = writeln!(
                    source,
                    "export const {function} = (...args) => __kg_sync_call(0, {host:?}, {function:?}, ...args);"
                );
            }
            for function in module.async_declarations() {
                let _ = writeln!(
                    source,
                    "export const {function} = (...args) => __kg_async_call(0, {host:?}, {function:?}, args);"
                );
            }
            return Module::declare(ctx.clone(), name, source);
        }
        if let Some(relative) = name.strip_prefix("file:") {
            let source = read_module(&self.root, relative)
                .map_err(|message| self.fail(relative, message))?;
            return Module::declare(ctx.clone(), name, source);
        }
        Err(self.fail(name, module_message(name)))
    }
}
