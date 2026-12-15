#![expect(
    clippy::needless_pass_by_value,
    reason = "rquickjs callbacks receive their arguments by value"
)]

mod crypto;
mod encoding;
mod path;
mod url;

use std::rc::Rc;

use rquickjs::{
    Array, Ctx, Exception, Function, Object, Persistent, Result as JsResult, Value as JsValue,
    function::{Func, Rest},
};

use crate::{
    host::{GlobalBinding, HostModules, HostState, HostTarget, LogLevel},
    timers::{self, SharedTimers},
    value::{Argument, Bridged, Printable},
};

const PRELUDE: &str = include_str!("../prelude.js");

const CONSOLE_SOURCE: &str = "export default globalThis.console;";
const PROCESS_SOURCE: &str = "const p = globalThis.process;\n\
export default p;\n\
export const env = p.env;\n\
export const platform = p.platform;\n\
export const arch = p.arch;\n\
export const dataDir = p.dataDir;";
const OS_SOURCE: &str = "const os = globalThis.__kg_os;\n\
export default os;\n\
export const platform = os.platform;\n\
export const arch = os.arch;\n\
export const EOL = os.EOL;\n\
export const homedir = os.homedir;\n\
export const tmpdir = os.tmpdir;";
const PATH_SOURCE: &str = "const path = globalThis.__kg_path;\n\
export default path;\n\
export const join = path.join;\n\
export const resolve = path.resolve;\n\
export const normalize = path.normalize;\n\
export const isAbsolute = path.isAbsolute;\n\
export const dirname = path.dirname;\n\
export const basename = path.basename;\n\
export const extname = path.extname;\n\
export const relative = path.relative;\n\
export const parse = path.parse;\n\
export const format = path.format;\n\
export const sep = path.sep;\n\
export const delimiter = path.delimiter;";
const CRYPTO_SOURCE: &str = "const crypto = globalThis.crypto;\n\
export default crypto;\n\
export const randomBytes = crypto.randomBytes;\n\
export const createHash = crypto.createHash;\n\
export const randomUUID = crypto.randomUUID;\n\
export const getRandomValues = crypto.getRandomValues;";

pub(crate) fn module_source(name: &str) -> Option<&'static str> {
    match name {
        "console" => Some(CONSOLE_SOURCE),
        "crypto" => Some(CRYPTO_SOURCE),
        "os" => Some(OS_SOURCE),
        "path" => Some(PATH_SOURCE),
        "process" => Some(PROCESS_SOURCE),
        _ => None,
    }
}

pub(crate) fn install(ctx: &Ctx<'_>, state: Rc<HostState>) -> JsResult<SharedTimers> {
    install_values(ctx, &state)?;
    install_os(ctx)?;
    encoding::install(ctx)?;
    path::install(ctx)?;
    url::install(ctx)?;
    crypto::install(ctx)?;
    let timers = timers::shared();
    timers::install(ctx, timers.clone())?;
    ctx.globals()
        .set("queueMicrotask", Func::from(queue_microtask))?;
    ctx.eval::<(), _>(PRELUDE)?;
    install_globals(ctx, state.hosts())?;
    Ok(timers)
}

fn install_values(ctx: &Ctx<'_>, state: &Rc<HostState>) -> JsResult<()> {
    let globals = ctx.globals();
    globals.set("__kg_platform", std::env::consts::OS)?;
    globals.set("__kg_arch", std::env::consts::ARCH)?;
    let data_dir = match state.hosts().data_path() {
        Some(path) => {
            rquickjs::String::from_str(ctx.clone(), &path.to_string_lossy())?.into_value()
        }
        None => JsValue::new_undefined(ctx.clone()),
    };
    globals.set("__kg_data_dir", data_dir)?;
    let log_hosts = state.clone();
    globals.set(
        "__kg_log",
        Func::from(
            move |level: u8, message: Printable, rest: Rest<Printable>| {
                let mut line = message.0;
                for argument in rest.0 {
                    line.push(' ');
                    line.push_str(&argument.0);
                }
                let level = match level {
                    0 => LogLevel::Debug,
                    2 => LogLevel::Warn,
                    3 => LogLevel::Error,
                    _ => LogLevel::Info,
                };
                log_hosts.hosts().emit_log(level, &line);
            },
        ),
    )?;
    let sync_state = state.clone();
    globals.set(
        "__kg_sync_call",
        Func::from(
            move |ctx: Ctx<'_>,
                  kind: u8,
                  owner: String,
                  function: String,
                  args: Rest<Argument>|
                  -> JsResult<Bridged> {
                let target = HostTarget::from_parts(kind, owner, function);
                let arguments = crate::Args::new(args.0.into_iter().map(|argument| argument.0));
                match sync_state.call_sync(&target, arguments) {
                    Ok(value) => Ok(Bridged(value)),
                    Err(error) => Err(Exception::throw_message(
                        &ctx,
                        &format!("{}: {error}", target.label()),
                    )),
                }
            },
        ),
    )?;
    let async_state = state.clone();
    globals.set(
        "__kg_async_start",
        Func::from(
            move |ctx: Ctx<'_>,
                  kind: u8,
                  owner: String,
                  function: String,
                  resolve: Persistent<Function<'static>>,
                  reject: Persistent<Function<'static>>,
                  args: Rest<Argument>|
                  -> JsResult<()> {
                let target = HostTarget::from_parts(kind, owner, function);
                let arguments = crate::Args::new(args.0.into_iter().map(|argument| argument.0));
                async_state.start_async(&ctx, &target, arguments, resolve, reject)
            },
        ),
    )?;
    Ok(())
}

fn install_globals(ctx: &Ctx<'_>, hosts: &HostModules) -> JsResult<()> {
    let define_function: Function = ctx.globals().get("__kg_define_global_function")?;
    let define_object: Function = ctx.globals().get("__kg_define_global_object")?;
    for (name, binding) in hosts.globals() {
        match binding {
            GlobalBinding::Function(_) => define_function.call::<_, ()>((name, false))?,
            GlobalBinding::AsyncFunction(_) => define_function.call::<_, ()>((name, true))?,
            GlobalBinding::Object(global) => {
                let methods = Array::new(ctx.clone())?;
                for (index, (method, is_async)) in global.methods().into_iter().enumerate() {
                    let pair = Array::new(ctx.clone())?;
                    pair.set(0, method)?;
                    pair.set(1, is_async)?;
                    methods.set(index, pair)?;
                }
                define_object.call::<_, ()>((name, methods))?;
            }
        }
    }
    Ok(())
}

fn install_os(ctx: &Ctx<'_>) -> JsResult<()> {
    let os = Object::new(ctx.clone())?;
    os.set("platform", Func::from(|| std::env::consts::OS))?;
    os.set("arch", Func::from(|| std::env::consts::ARCH))?;
    os.set("EOL", if cfg!(windows) { "\r\n" } else { "\n" })?;
    os.set("homedir", Func::from(home_dir))?;
    os.set(
        "tmpdir",
        Func::from(|| std::env::temp_dir().to_string_lossy().into_owned()),
    )?;
    ctx.globals().set("__kg_os", os)?;
    Ok(())
}

fn home_dir(ctx: Ctx<'_>) -> JsResult<String> {
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()))
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    home.map(|path| path.to_string_lossy().into_owned())
        .ok_or_else(|| {
            Exception::throw_message(
                &ctx,
                "os.homedir(): neither HOME nor USERPROFILE names an absolute directory",
            )
        })
}

fn queue_microtask(callback: rquickjs::Function<'_>) -> JsResult<()> {
    callback.defer(())
}
