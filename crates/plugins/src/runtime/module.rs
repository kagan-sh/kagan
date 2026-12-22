use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

pub(crate) use kg_script::{Args as HostArguments, HostError, Value as HostValue};

pub(crate) type HostFuture =
    Pin<Box<dyn Future<Output = Result<HostValue, HostError>> + Send + 'static>>;

type SyncFn = Rc<dyn Fn(&HostArguments) -> Result<HostValue, HostError>>;
type AsyncFn = Rc<dyn Fn(&HostArguments) -> Result<HostFuture, HostError>>;

#[derive(Clone)]
pub(crate) struct HostModule {
    pub(super) name: String,
    pub(super) declarations: Option<String>,
    pub(super) functions: Vec<(String, SyncFn)>,
    pub(super) async_functions: Vec<(String, AsyncFn)>,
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
