mod crypto;
mod encoding;
mod path;
mod url;

use std::rc::Rc;

use rquickjs::{
    Ctx, Exception, Object, Result as JsResult, Value as JsValue,
    function::{Func, Rest},
};

use crate::{
    host::{HostModules, LogLevel},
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

pub(crate) fn install(ctx: &Ctx<'_>, hosts: &Rc<HostModules>) -> JsResult<SharedTimers> {
    install_values(ctx, hosts)?;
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
    Ok(timers)
}

fn install_values(ctx: &Ctx<'_>, hosts: &Rc<HostModules>) -> JsResult<()> {
    let globals = ctx.globals();
    globals.set("__kg_platform", std::env::consts::OS)?;
    globals.set("__kg_arch", std::env::consts::ARCH)?;
    let data_dir = match hosts.data_path() {
        Some(path) => {
            rquickjs::String::from_str(ctx.clone(), &path.to_string_lossy())?.into_value()
        }
        None => JsValue::new_undefined(ctx.clone()),
    };
    globals.set("__kg_data_dir", data_dir)?;
    let log_hosts = hosts.clone();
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
                log_hosts.emit_log(level, &line);
            },
        ),
    )?;
    let call_hosts = hosts.clone();
    globals.set(
        "__kg_host_call",
        Func::from(
            move |ctx: Ctx<'_>,
                  module: String,
                  function: String,
                  args: Rest<Argument>|
                  -> JsResult<Bridged> {
                let arguments = crate::Args::new(args.0.into_iter().map(|argument| argument.0));
                match call_hosts.call(&module, &function, arguments) {
                    Ok(value) => Ok(Bridged(value)),
                    Err(error) => Err(Exception::throw_message(
                        &ctx,
                        &format!("`{module}.{function}`: {error}"),
                    )),
                }
            },
        ),
    )?;
    let async_hosts = hosts.clone();
    globals.set(
        "__kg_host_async_start",
        Func::from(
            move |ctx: Ctx<'_>,
                  module: String,
                  function: String,
                  args: Rest<Argument>|
                  -> JsResult<String> {
                let arguments = crate::Args::new(args.0.into_iter().map(|argument| argument.0));
                async_hosts
                    .call_async(&module, &function, arguments)
                    .map(crate::host::CallId::key)
                    .map_err(|error| {
                        Exception::throw_message(&ctx, &format!("`{module}.{function}`: {error}"))
                    })
            },
        ),
    )?;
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
