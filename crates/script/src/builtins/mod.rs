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
    module::{Declarations, Exports, ModuleDef},
};

use crate::{
    host::{GlobalBinding, HostModules, HostState, HostTarget, LogLevel, ScriptData},
    timers::{self, SharedTimers},
    value::{Argument, Bridged, Printable},
};

pub(crate) struct Installed {
    pub(crate) timers: SharedTimers,
    pub(crate) run_timer: Persistent<Function<'static>>,
}

const PRELUDE: &str = include_str!("../prelude.js");

const CONSOLE_SOURCE: &str = "export default globalThis.console;";
const PROCESS_SOURCE: &str = "const p = globalThis.process;\n\
export default p;\n\
export const env = p.env;\n\
export const platform = p.platform;\n\
export const arch = p.arch;\n\
export const dataDir = p.dataDir;";
const OS_EXPORTS: &[&str] = &["platform", "arch", "EOL", "homedir", "tmpdir"];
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
        "process" => Some(PROCESS_SOURCE),
        _ => None,
    }
}

pub(super) struct OsModule;

impl ModuleDef for OsModule {
    fn declare(declarations: &Declarations<'_>) -> JsResult<()> {
        for name in OS_EXPORTS {
            declarations.declare(*name)?;
        }
        declarations.declare("default")?;
        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> JsResult<()> {
        let os = os_object(ctx)?;
        for name in OS_EXPORTS {
            exports.export(*name, os.get::<_, JsValue<'js>>(*name)?)?;
        }
        exports.export("default", os)?;
        Ok(())
    }
}

pub(crate) use path::PathModule;

pub(crate) fn install(ctx: &Ctx<'_>, state: Rc<HostState>) -> JsResult<Installed> {
    ctx.store_userdata(ScriptData {
        state: state.clone(),
    })
    .map_err(|_| Exception::throw_internal(ctx, "the script runtime is already in use"))?;
    install_values(ctx, &state)?;
    encoding::install(ctx)?;
    url::install(ctx)?;
    crypto::install(ctx)?;
    let timers = timers::shared();
    timers::install(ctx, timers.clone())?;
    ctx.globals()
        .set("queueMicrotask", Func::from(queue_microtask))?;
    let setup: Object = ctx.eval(PRELUDE)?;
    install_globals(ctx, state.hosts(), &setup)?;
    let run_timer: Function = setup.get("runTimer")?;
    let run_timer = Persistent::save(ctx, run_timer);
    Ok(Installed { timers, run_timer })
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

fn install_globals<'js>(ctx: &Ctx<'js>, hosts: &HostModules, setup: &Object<'js>) -> JsResult<()> {
    let define: Function = setup.get("defineGlobals")?;
    let entries = Array::new(ctx.clone())?;
    for (index, (name, binding)) in hosts.globals().enumerate() {
        let entry = Array::new(ctx.clone())?;
        entry.set(0, name)?;
        match binding {
            GlobalBinding::Function(_) => {
                entry.set(1, 1_u8)?;
                entry.set(2, JsValue::new_null(ctx.clone()))?;
            }
            GlobalBinding::AsyncFunction(_) => {
                entry.set(1, 2_u8)?;
                entry.set(2, JsValue::new_null(ctx.clone()))?;
            }
            GlobalBinding::Object(global) => {
                entry.set(1, 3_u8)?;
                let methods = Array::new(ctx.clone())?;
                for (method_index, (method, is_async)) in global.methods().into_iter().enumerate() {
                    let pair = Array::new(ctx.clone())?;
                    pair.set(0, method)?;
                    pair.set(1, is_async)?;
                    methods.set(method_index, pair)?;
                }
                entry.set(2, methods)?;
            }
        }
        entries.set(index, entry)?;
    }
    define.call::<_, ()>((entries,))?;
    Ok(())
}

fn os_object<'js>(ctx: &Ctx<'js>) -> JsResult<Object<'js>> {
    let os = Object::new(ctx.clone())?;
    os.set("platform", Func::from(|| std::env::consts::OS))?;
    os.set("arch", Func::from(|| std::env::consts::ARCH))?;
    os.set("EOL", if cfg!(windows) { "\r\n" } else { "\n" })?;
    os.set("homedir", Func::from(home_dir))?;
    os.set(
        "tmpdir",
        Func::from(|| std::env::temp_dir().to_string_lossy().into_owned()),
    )?;
    Ok(os)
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
