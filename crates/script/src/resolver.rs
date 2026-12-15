use std::{
    cell::RefCell,
    fmt::Write as _,
    fs,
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
    host::{HostModules, is_identifier},
};

const MAX_MODULE_BYTES: u64 = 8 * 1024 * 1024;
const BUILTIN_MODULES: &[&str] = &["console", "crypto", "os", "path", "process"];
const REFUSED_MODULES: &[&str] = &["buffer", "zlib", "net", "url", "websocket"];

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
            return Err(reserved_module_error(name));
        }
        let module = hosts
            .find_module(name)
            .ok_or_else(|| reserved_module_error(name))?;
        for function in module.function_names() {
            if !is_identifier(function) {
                return Err(ScriptError::Thrown {
                    message: format!(
                        "HostModule `{name}` registered `{function}`, which is not a JavaScript identifier"
                    ),
                    stack: None,
                });
            }
        }
    }
    Ok(())
}

fn reserved_module_error(name: &str) -> ScriptError {
    ScriptError::Thrown {
        message: format!("`{name}` cannot be registered as a host module"),
        stack: None,
    }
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
                    "export const {function} = (...args) => __kg_host_call({host:?}, {function:?}, ...args);"
                );
            }
            for function in module.async_declarations() {
                let _ = writeln!(
                    source,
                    "export const {function} = (...args) => __kg_async_call({host:?}, {function:?}, args);"
                );
            }
            return Module::declare(ctx.clone(), name, source);
        }
        if let Some(relative) = name.strip_prefix("file:") {
            let path = self.root.join(relative);
            let size = fs::metadata(&path)
                .map_err(|_| self.fail(relative, module_message(relative)))?
                .len();
            if size > MAX_MODULE_BYTES {
                return Err(self.fail(
                    relative,
                    format!("module `{relative}` is larger than {MAX_MODULE_BYTES} bytes"),
                ));
            }
            let source =
                fs::read(&path).map_err(|_| self.fail(relative, module_message(relative)))?;
            return Module::declare(ctx.clone(), name, source);
        }
        Err(self.fail(name, module_message(name)))
    }
}
