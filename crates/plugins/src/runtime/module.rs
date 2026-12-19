use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

pub(crate) use kg_script::{Args as HostArguments, HostError, Value as HostValue};

use crate::host::Bridge;

pub(crate) type HostFuture =
    Pin<Box<dyn Future<Output = Result<HostValue, HostError>> + Send + 'static>>;

type SyncFn = Rc<dyn Fn(&HostArguments) -> Result<HostValue, HostError>>;
type AsyncFn = Rc<dyn Fn(&HostArguments) -> Result<HostFuture, HostError>>;

#[derive(Clone)]
pub(crate) struct HostModule {
    name: String,
    declarations: Option<String>,
    functions: Vec<(String, SyncFn)>,
    async_functions: Vec<(String, AsyncFn)>,
}

impl HostModule {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            declarations: None,
            functions: Vec::new(),
            async_functions: Vec::new(),
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn declarations(mut self, text: impl Into<String>) -> Self {
        self.declarations = Some(text.into());
        self
    }

    pub(crate) fn declared(&self) -> Option<&str> {
        self.declarations.as_deref()
    }

    pub(crate) fn function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(&HostArguments) -> Result<HostValue, HostError> + 'static,
    ) -> Self {
        let name = name.into();
        self.async_functions.retain(|(other, _)| other != &name);
        self.functions.retain(|(other, _)| other != &name);
        self.functions.push((name, Rc::new(body)));
        self
    }

    pub(crate) fn async_function<F>(
        mut self,
        name: impl Into<String>,
        body: impl Fn(&HostArguments) -> Result<F, HostError> + 'static,
    ) -> Self
    where
        F: Future<Output = Result<HostValue, HostError>> + Send + 'static,
    {
        let name = name.into();
        self.functions.retain(|(other, _)| other != &name);
        self.async_functions.retain(|(other, _)| other != &name);
        let body: AsyncFn =
            Rc::new(move |args| body(args).map(|future| Box::pin(future) as HostFuture));
        self.async_functions.push((name, body));
        self
    }

    pub(crate) fn bind(self, bridge: &Bridge) -> kg_script::HostModule {
        let mut module = kg_script::HostModule::new(self.name);
        for (name, body) in self.functions {
            module = module.function(name, move |args| body(&args));
        }
        for (name, body) in self.async_functions {
            let bridge = bridge.clone();
            module = module.async_function(name, move |args, call| {
                let future = body(&args)?;
                bridge.resolve_value(call, future);
                Ok(())
            });
        }
        if let Some(declarations) = self.declarations {
            module = module.declarations(declarations);
        }
        module
    }

    #[cfg(test)]
    pub(crate) fn begin(&self, name: &str, args: &HostArguments) -> Result<HostFuture, HostError> {
        self.async_functions
            .iter()
            .find(|(other, _)| other == name)
            .map_or_else(
                || {
                    Err(HostError::new(format!(
                        "HostModule `{}` has no async function `{name}`",
                        self.name
                    )))
                },
                |(_, body)| body(args),
            )
    }
}
