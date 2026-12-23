use serde_json::Value;

mod compile;
mod node;
mod validate;

use compile::compile_node;
use node::Node;
use validate::validate_node;

#[derive(Debug)]
pub(crate) struct Validator {
    root: Node,
}

impl Validator {
    pub(crate) fn compile(schema: &Value) -> Result<Self, String> {
        Ok(Self {
            root: compile_node(schema, 0)?,
        })
    }

    pub(crate) fn validate(&self, instance: &Value) -> Result<(), String> {
        validate_node(&self.root, instance, "$")
    }
}

#[cfg(test)]
mod tests;
