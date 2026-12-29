use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crate::area::bytes_from_items;
pub(crate) mod roots;

use crate::manifest::{Grant, ProgramSource};
use crate::module::{HostArguments, HostError, HostModule, HostValue};
use crate::runtime::atomic::write_atomic;
use crate::runtime::tasks::spawn;
use roots::{self as files, Held, Root};

const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;
const MAX_WRITE_BYTES: usize = 8 * 1024 * 1024;
const MAX_READDIR_ENTRIES: usize = 10_000;

pub(crate) const DECLARATIONS: &str = "export function readFile(path: string, encoding?: string | { encoding: string }): Promise<string | Uint8Array>;\nexport function writeFile(path: string, data: string | Uint8Array): Promise<void>;\nexport function mkdir(path: string, options?: { recursive?: boolean }): Promise<void>;\nexport function readdir(path: string, options?: { withFileTypes?: boolean }): Promise<string[] | { name: string; isFile(): boolean; isDirectory(): boolean; isSymbolicLink(): boolean }[]>;\nexport function stat(path: string): Promise<{ isFile(): boolean; isDirectory(): boolean; isSymbolicLink(): boolean; size: number; mtimeMs: number }>;\nexport function unlink(path: string): Promise<void>;\nexport function rename(from: string, to: string): Promise<void>;\nexport function exists(path: string): Promise<boolean>;";

struct Fs {
    read: Arc<Vec<Root>>,
    data: Arc<Root>,
    protected: Arc<Vec<PathBuf>>,
}

pub(crate) fn module(held: Option<&Held>, protected: &[PathBuf]) -> HostModule {
    let module = HostModule::new("fs/promises").declarations(DECLARATIONS);
    let Some(held) = held else {
        return module;
    };
    let Ok(data) = &held.data else {
        return module;
    };
    let fs = Arc::new(Fs {
        read: held.read.clone(),
        data: data.clone(),
        protected: Arc::new(protected.to_vec()),
    });
    host(module, &fs)
}

pub(crate) fn protected_paths(grant: &Grant) -> Vec<PathBuf> {
    let mut paths = vec![
        PathBuf::from(".local-storage.json"),
        PathBuf::from("database.sqlite3"),
        PathBuf::from("database.sqlite3-journal"),
        PathBuf::from("database.sqlite3-wal"),
        PathBuf::from("database.sqlite3-shm"),
    ];
    for program in &grant.powers.run {
        if matches!(program.from, ProgramSource::Data) {
            paths.push(PathBuf::from(&program.name));
        }
    }
    for sidecar in &grant.powers.sidecar {
        paths.push(PathBuf::from(&sidecar.program));
    }
    #[cfg(windows)]
    {
        let extensions = kg_process::pathext().unwrap_or_default();
        let mut extra = Vec::new();
        for path in &paths {
            if path.extension().is_none() {
                for extension in extensions
                    .to_string_lossy()
                    .split(';')
                    .filter(|extension| !extension.is_empty())
                {
                    let mut name = path.as_os_str().to_os_string();
                    name.push(extension);
                    extra.push(PathBuf::from(name));
                }
            }
        }
        paths.extend(extra);
    }
    paths
}

fn host(module: HostModule, fs: &Arc<Fs>) -> HostModule {
    let read_file = fs.clone();
    let write_file = fs.clone();
    let make_dir = fs.clone();
    let read_dir = fs.clone();
    let stat = fs.clone();
    let unlink = fs.clone();
    let rename = fs.clone();
    let exists = fs.clone();
    module
        .async_function("readFile", move |args| {
            let path = args.string(0)?.to_owned();
            let encoding = read_encoding(args)?;
            let fs = read_file.clone();
            spawn(move || fs.read_file(&path, encoding))
        })
        .async_function("writeFile", move |args| {
            let path = args.string(0)?.to_owned();
            let contents = file_contents(args.value(1)?)?;
            if contents.len() > MAX_WRITE_BYTES {
                return Err(HostError::new(format!(
                    "`{path}` write is {} bytes, over the {MAX_WRITE_BYTES}-byte fs.writeFile limit",
                    contents.len()
                )));
            }
            let fs = write_file.clone();
            spawn(move || fs.write_file(&path, &contents))
        })
        .async_function("mkdir", move |args| {
            let path = args.string(0)?.to_owned();
            let recursive = options_flag(args, "recursive")?;
            let fs = make_dir.clone();
            spawn(move || fs.make_dir(&path, recursive))
        })
        .async_function("readdir", move |args| {
            let path = args.string(0)?.to_owned();
            let with_file_types = options_flag(args, "withFileTypes")?;
            let fs = read_dir.clone();
            spawn(move || fs.read_dir(&path, with_file_types))
        })
        .async_function("stat", move |args| {
            let path = args.string(0)?.to_owned();
            let fs = stat.clone();
            spawn(move || fs.stat(&path))
        })
        .async_function("unlink", move |args| {
            let path = args.string(0)?.to_owned();
            let fs = unlink.clone();
            spawn(move || {
                let relative = fs.writable(&path)?;
                fs.check_no_links(&relative)?;
                fs.check_protected(&relative)?;
                let name = fs.shown(&fs.data.path.join(&relative));
                fs.data
                    .dir
                    .remove_file(&relative)
                    .map_err(|error| message("remove", &name, &error))?;
                Ok(HostValue::Null)
            })
        })
        .async_function("rename", move |args| {
            let from = args.string(0)?.to_owned();
            let to = args.string(1)?.to_owned();
            let fs = rename.clone();
            spawn(move || {
                let from_relative = fs.writable(&from)?;
                let to_relative = fs.writable(&to)?;
                fs.check_no_links(&from_relative)?;
                fs.check_no_links(&to_relative)?;
                fs.check_protected(&from_relative)?;
                fs.check_protected(&to_relative)?;
                let name = fs.shown(&fs.data.path.join(&from_relative));
                fs.data
                    .dir
                    .rename(&from_relative, &fs.data.dir, &to_relative)
                    .map_err(|error| message("rename", &name, &error))?;
                Ok(HostValue::Null)
            })
        })
        .async_function("exists", move |args| {
            let path = args.string(0)?.to_owned();
            let fs = exists.clone();
            spawn(move || {
                let opened = fs.accept_read(&path)?;
                let there = opened.dir.try_exists(&opened.relative).unwrap_or(false);
                Ok(HostValue::Bool(there))
            })
        })
}

fn read_encoding(args: &HostArguments) -> Result<Option<&'static str>, HostError> {
    let Some(value) = args.get(1).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let encoding = match value {
        HostValue::Str(text) => text.as_str(),
        HostValue::Object(fields) => {
            for (key, _) in fields {
                if key != "encoding" {
                    return Err(HostError::new(format!(
                        "unknown fs.readFile option `{key}`; expected encoding"
                    )));
                }
            }
            fields
                .iter()
                .find(|(key, _)| key == "encoding")
                .and_then(|(_, value)| value.as_str())
                .ok_or_else(|| HostError::new("fs.readFile options need an encoding string"))?
        }
        _ => {
            return Err(HostError::new(
                "fs.readFile encoding must be \"utf8\" or { encoding: \"utf8\" }",
            ));
        }
    };
    match encoding.to_ascii_lowercase().as_str() {
        "utf8" | "utf-8" => Ok(Some("utf8")),
        _ => Err(HostError::new(
            "fs.readFile only supports UTF-8 text decoding",
        )),
    }
}

fn file_contents(value: &HostValue) -> Result<Vec<u8>, HostError> {
    match value {
        HostValue::Str(text) => Ok(text.as_bytes().to_vec()),
        HostValue::Bytes(bytes) => Ok(bytes.clone()),
        HostValue::Array(items) => bytes_from_items(
            items,
            "fs.writeFile bytes must be whole numbers from 0 to 255",
        ),
        _ => Err(HostError::new(
            "fs.writeFile(path, contents) expects a string or Uint8Array",
        )),
    }
}

fn options_flag(args: &HostArguments, name: &str) -> Result<bool, HostError> {
    let Some(value) = args.get(1).filter(|value| !value.is_null()) else {
        return Ok(false);
    };
    let HostValue::Object(fields) = value else {
        return Err(HostError::new(format!(
            "fs options expect an object, such as {{ {name}: true }}"
        )));
    };
    for (key, _) in fields {
        if key != name {
            return Err(HostError::new(format!(
                "unknown fs option `{key}`; expected {name}"
            )));
        }
    }
    Ok(fields
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| value.as_bool())
        .unwrap_or(false))
}

impl Fs {
    fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.data.path)
            .map_or_else(|_| ".".into(), |relative| relative.display().to_string())
    }

    fn accept_read(&self, path: &str) -> Result<files::Opened<'_>, HostError> {
        let path = self.path(path);
        let opened = files::accept(&self.read, &path).map_err(HostError::from)?;
        path_key(&opened.relative)?;
        Ok(opened)
    }

    fn path(&self, path: &str) -> PathBuf {
        let path = Path::new(path);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.data.path.join(path)
        }
    }

    fn writable(&self, path: &str) -> Result<PathBuf, HostError> {
        let path = self.path(path);
        let relative = files::relative_inside(&self.data.path, &path)
            .map(|(relative, _)| relative)
            .ok_or_else(|| {
                HostError::new(format!(
                    "{} is not inside the plugin's data folder",
                    path.display()
                ))
            })?;
        path_key(&relative)?;
        Ok(relative)
    }

    fn check_protected(&self, relative: &Path) -> Result<(), HostError> {
        let key = path_key(relative)?;
        if let Some(path) = self.protected.iter().find(|path| {
            let Ok(protected_key) = path_key(path) else {
                return true;
            };
            protected_key == key
                || protected_key
                    .strip_prefix(&key)
                    .is_some_and(|rest| rest.starts_with('/'))
                || key
                    .strip_prefix(&protected_key)
                    .is_some_and(|rest| rest.starts_with('/'))
        }) {
            return Err(HostError::new(format!(
                "`{}` is managed by kagan or granted as a program; fs/promises cannot change it",
                path.display()
            )));
        }
        Ok(())
    }

    fn check_parents(&self, relative: &Path) -> Result<(), HostError> {
        let mut current = PathBuf::new();
        if let Some(parent) = relative.parent() {
            for component in parent.components() {
                current.push(component);
                if current.as_os_str().is_empty() {
                    continue;
                }
                let meta = match self.data.dir.symlink_metadata(&current) {
                    Ok(meta) => meta,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(HostError::new(error.to_string())),
                };
                if meta.file_type().is_symlink() {
                    return Err(HostError::new(format!(
                        "{} follows a symbolic link",
                        current.display()
                    )));
                }
            }
        }
        Ok(())
    }

    fn check_no_links(&self, relative: &Path) -> Result<(), HostError> {
        self.check_parents(relative)?;
        if let Ok(meta) = self.data.dir.symlink_metadata(relative)
            && meta.file_type().is_symlink()
        {
            return Err(HostError::new(format!(
                "{} is a symbolic link",
                relative.display()
            )));
        }
        Ok(())
    }

    fn read_file(&self, path: &str, encoding: Option<&str>) -> Result<HostValue, HostError> {
        let opened = self.accept_read(path)?;
        let name = self.shown(&opened.absolute);
        let mut file = opened
            .dir
            .open(&opened.relative)
            .map_err(|error| message("read", &name, &error))?;
        let size = file
            .metadata()
            .map(|meta| meta.len())
            .map_err(|error| message("read", &name, &error))?;
        if size > MAX_READ_BYTES {
            return Err(too_large(&name, size));
        }
        let mut bytes = Vec::new();
        std::io::Read::by_ref(&mut file)
            .take(MAX_READ_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| message("read", &name, &error))?;
        if bytes.len() as u64 > MAX_READ_BYTES {
            return Err(too_large(&name, bytes.len() as u64));
        }
        match encoding {
            Some(_) => String::from_utf8(bytes)
                .map(HostValue::Str)
                .map_err(|error| {
                    HostError::new(format!("cannot decode `{name}` as UTF-8: {error}"))
                }),
            None => Ok(HostValue::Bytes(bytes)),
        }
    }

    fn write_file(&self, path: &str, contents: &[u8]) -> Result<HostValue, HostError> {
        let relative = self.writable(path)?;
        self.check_no_links(&relative)?;
        self.check_protected(&relative)?;
        if relative.file_name().is_none_or(std::ffi::OsStr::is_empty) {
            return Err(HostError::new("fs.writeFile needs a file path"));
        }
        let shown = self.data.path.join(&relative).display().to_string();
        write_atomic(
            &self.data.dir,
            &relative,
            |file| {
                file.write_all(contents)
                    .and_then(|()| file.flush())
                    .map_err(|error| message("write", &shown, &error))
            },
            |_, error| message("write", &shown, &error),
        )?;
        Ok(HostValue::Null)
    }

    fn make_dir(&self, path: &str, recursive: bool) -> Result<HostValue, HostError> {
        let relative = self.writable(path)?;
        self.check_no_links(&relative)?;
        self.check_protected(&relative)?;
        let made = if recursive {
            self.data.dir.create_dir_all(&relative)
        } else {
            self.data.dir.create_dir(&relative)
        };
        made.map_err(|error| {
            message(
                "create",
                &self.data.path.join(&relative).display().to_string(),
                &error,
            )
        })?;
        Ok(HostValue::Null)
    }

    fn read_dir(&self, path: &str, with_file_types: bool) -> Result<HostValue, HostError> {
        let opened = self.accept_read(path)?;
        let name = self.shown(&opened.absolute);
        let entries = opened
            .dir
            .read_dir(&opened.relative)
            .map_err(|error| message("list", &name, &error))?;
        let mut rows = Vec::new();
        for entry in entries {
            if rows.len() >= MAX_READDIR_ENTRIES {
                return Err(HostError::new(format!(
                    "directory exceeded the {MAX_READDIR_ENTRIES}-entry list limit"
                )));
            }
            let entry = entry.map_err(|error| message("list", &name, &error))?;
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if with_file_types {
                let kind = entry
                    .file_type()
                    .map_err(|error| message("list", &name, &error))?;
                let is_file = kind.is_file();
                let is_directory = kind.is_dir();
                let is_symlink = kind.is_symlink();
                rows.push(HostValue::Object(vec![
                    ("name".into(), HostValue::Str(file_name)),
                    ("isFile".into(), bool_method(is_file)),
                    ("isDirectory".into(), bool_method(is_directory)),
                    ("isSymbolicLink".into(), bool_method(is_symlink)),
                ]));
            } else {
                rows.push(HostValue::Str(file_name));
            }
        }
        let mut rows: Vec<(String, HostValue)> = rows
            .into_iter()
            .map(|value| {
                let key = value
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| {
                        value
                            .get("name")
                            .and_then(HostValue::as_str)
                            .map(str::to_owned)
                    })
                    .unwrap_or_default();
                (key, value)
            })
            .collect();
        rows.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(HostValue::Array(
            rows.into_iter().map(|(_, value)| value).collect(),
        ))
    }

    fn stat(&self, path: &str) -> Result<HostValue, HostError> {
        let opened = self.accept_read(path)?;
        let name = self.shown(&opened.absolute);
        let metadata = opened
            .dir
            .metadata(&opened.relative)
            .map_err(|error| message("stat", &name, &error))?;
        let mtime_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.into_std().duration_since(UNIX_EPOCH).ok())
            .map_or(0.0, |since| since.as_secs_f64() * 1000.0);
        let file_type = metadata.file_type();
        Ok(HostValue::Object(vec![
            ("isFile".into(), bool_method(file_type.is_file())),
            ("isDirectory".into(), bool_method(file_type.is_dir())),
            ("isSymbolicLink".into(), bool_method(file_type.is_symlink())),
            (
                "size".into(),
                HostValue::Number(
                    serde_json::Number::from(metadata.len())
                        .as_f64()
                        .unwrap_or_default(),
                ),
            ),
            ("mtimeMs".into(), HostValue::Number(mtime_ms)),
        ]))
    }
}

fn path_key(path: &Path) -> Result<String, HostError> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => {
                let mut part = part.to_string_lossy().into_owned();
                if cfg!(windows) {
                    if part.contains(':') {
                        return Err(HostError::new(
                            "a path cannot name an NTFS Alternate Data Stream",
                        ));
                    }
                    while part.ends_with('.') || part.ends_with(' ') {
                        part.pop();
                    }
                    if part.is_empty() {
                        continue;
                    }
                }
                parts.push(part);
            }
            Component::ParentDir => parts.push("..".into()),
            Component::RootDir | Component::Prefix(_) => {
                parts.push(component.as_os_str().to_string_lossy().into_owned());
            }
        }
    }
    let key = parts.join("/");
    #[cfg(any(windows, target_os = "macos"))]
    let key = key.to_ascii_lowercase();
    Ok(key)
}

fn bool_method(value: bool) -> HostValue {
    HostValue::Callback(Arc::new(move |_| Ok(HostValue::Bool(value))))
}

fn too_large(name: &str, size: u64) -> HostError {
    HostError::new(format!(
        "`{name}` is {size} bytes, over the {MAX_READ_BYTES}-byte limit for fs.readFile; read it in pieces or keep it out of the script"
    ))
}

fn message(verb: &str, name: &str, error: &std::io::Error) -> HostError {
    HostError::new(format!("cannot {verb} `{name}`: {error}"))
}

impl From<files::Error> for HostError {
    fn from(error: files::Error) -> Self {
        HostError::new(error.to_string())
    }
}
