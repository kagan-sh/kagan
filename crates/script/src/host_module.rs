use rquickjs::{
    Ctx, Error as JsError, Exception, Function, Module, Persistent, Promise, Result as JsResult,
    Value as JsValue,
    function::Rest,
    module::{Declarations, Declared, Exports, ModuleDef},
};

use crate::{
    host::{HostTarget, ScriptData},
    value::{Argument, Bridged},
};

pub(crate) struct HostModuleDef;

impl HostModuleDef {
    fn host_name(module: &Module<'_, Declared>) -> JsResult<String> {
        let name: String = module.name()?;
        name.strip_prefix("host:")
            .map(ToOwned::to_owned)
            .ok_or(JsError::Unknown)
    }
}

impl ModuleDef for HostModuleDef {
    fn declare(declarations: &Declarations<'_>) -> JsResult<()> {
        let ctx = declarations.module().ctx();
        let host = Self::host_name(declarations.module())?;
        let data = ctx.userdata::<ScriptData>().ok_or(JsError::Unknown)?;
        let module = data
            .state
            .hosts()
            .find_module(&host)
            .ok_or(JsError::Unknown)?;
        for function in module.function_names() {
            declarations.declare(function)?;
        }
        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> JsResult<()> {
        let host = Self::host_name(exports.module())?;
        let state = {
            let data = ctx.userdata::<ScriptData>().ok_or(JsError::Unknown)?;
            data.state.clone()
        };
        let (sync_names, async_names) = {
            let module = state.hosts().find_module(&host).ok_or(JsError::Unknown)?;
            (
                module
                    .sync_declarations()
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>(),
                module
                    .async_declarations()
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>(),
            )
        };
        for function in sync_names {
            let state = state.clone();
            let module_name = host.clone();
            let function_name = function.clone();
            let wrapper = Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, args: Rest<Argument>| -> JsResult<Bridged> {
                    let target = HostTarget::Module {
                        module: module_name.clone(),
                        function: function_name.clone(),
                    };
                    let arguments = crate::Args::new(args.0.into_iter().map(|argument| argument.0));
                    state
                        .call_sync(&target, arguments)
                        .map(Bridged)
                        .map_err(|error| {
                            Exception::throw_message(&ctx, &format!("{}: {error}", target.label()))
                        })
                },
            )?;
            exports.export(function.as_str(), wrapper)?;
        }
        for function in async_names {
            let state = state.clone();
            let module_name = host.clone();
            let function_name = function.clone();
            let wrapper = Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>, args: Rest<Argument>| -> JsResult<JsValue<'js>> {
                    let target = HostTarget::Module {
                        module: module_name.clone(),
                        function: function_name.clone(),
                    };
                    let arguments = crate::Args::new(args.0.into_iter().map(|argument| argument.0));
                    let (promise, resolve, reject) = Promise::new(&ctx)?;
                    let resolve = Persistent::save(&ctx, resolve);
                    let reject = Persistent::save(&ctx, reject);
                    let kept_reject = reject.clone();
                    if let Err(error) = state.start_async(&ctx, &target, arguments, resolve, reject)
                    {
                        let reason = if matches!(error, JsError::Exception) {
                            ctx.catch()
                        } else {
                            Exception::from_message(ctx.clone(), &error.to_string())?.into_value()
                        };
                        kept_reject.restore(&ctx)?.call::<_, ()>((reason,))?;
                    }
                    Ok(promise.into_value())
                },
            )?;
            exports.export(function.as_str(), wrapper)?;
        }
        Ok(())
    }
}
