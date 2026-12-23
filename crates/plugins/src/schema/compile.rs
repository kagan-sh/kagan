use std::collections::BTreeMap;

use serde_json::{Map, Number, Value};

use super::node::{Node, ObjectSchema, Type};

pub(super) const MAX_DEPTH: usize = 32;
const UNSUPPORTED_KEYWORDS: [&str; 12] = [
    "pattern",
    "patternProperties",
    "$ref",
    "$dynamicRef",
    "if",
    "then",
    "else",
    "prefixItems",
    "contains",
    "propertyNames",
    "dependentRequired",
    "dependentSchemas",
];

pub(super) fn compile_node(schema: &Value, depth: usize) -> Result<Node, String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "schema is nested more than {MAX_DEPTH} levels deep"
        ));
    }
    match schema {
        Value::Bool(true) => Ok(Node::Allow),
        Value::Bool(false) => Ok(Node::Deny),
        Value::Object(fields) => {
            if let Some(keyword) = fields
                .keys()
                .find(|key| UNSUPPORTED_KEYWORDS.contains(&key.as_str()))
            {
                return Err(format!("unsupported schema keyword {keyword:?}"));
            }
            Ok(Node::Object(Box::new(compile_object(fields, depth)?)))
        }
        _ => Err("schema must be a boolean or a JSON object".into()),
    }
}

fn compile_object(fields: &Map<String, Value>, depth: usize) -> Result<ObjectSchema, String> {
    Ok(ObjectSchema {
        types: fields.get("type").map(compile_types).transpose()?,
        enum_values: fields
            .get("enum")
            .map(|value| -> Result<Vec<Value>, String> {
                match value {
                    Value::Array(values) => Ok(values.clone()),
                    _ => Err("enum must be an array".into()),
                }
            })
            .transpose()?,
        const_value: fields.get("const").cloned(),
        min_length: optional_count(fields, "minLength")?,
        max_length: optional_count(fields, "maxLength")?,
        minimum: optional_number(fields, "minimum")?,
        maximum: optional_number(fields, "maximum")?,
        exclusive_minimum: optional_number(fields, "exclusiveMinimum")?,
        exclusive_maximum: optional_number(fields, "exclusiveMaximum")?,
        multiple_of: optional_multiple_of(fields)?,
        items: optional_schema(fields, "items", depth)?,
        min_items: optional_count(fields, "minItems")?,
        max_items: optional_count(fields, "maxItems")?,
        unique_items: match fields.get("uniqueItems") {
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err("uniqueItems must be a boolean".into()),
            None => false,
        },
        required: compile_required(fields)?,
        properties: compile_properties(fields.get("properties"), depth)?,
        additional_properties: optional_schema(fields, "additionalProperties", depth)?,
        min_properties: optional_count(fields, "minProperties")?,
        max_properties: optional_count(fields, "maxProperties")?,
        all_of: compile_schema_list(fields, "allOf", depth)?,
        any_of: compile_schema_list(fields, "anyOf", depth)?,
        one_of: compile_schema_list(fields, "oneOf", depth)?,
        not: optional_schema(fields, "not", depth)?,
    })
}

fn compile_types(value: &Value) -> Result<Vec<Type>, String> {
    match value {
        Value::String(name) => Ok(vec![parse_type(name)?]),
        Value::Array(names) if names.is_empty() => Err("type array must not be empty".into()),
        Value::Array(names) => names
            .iter()
            .map(|name| match name {
                Value::String(name) => parse_type(name),
                _ => Err("type entries must be strings".into()),
            })
            .collect(),
        _ => Err("type must be a string or an array of strings".into()),
    }
}

fn parse_type(name: &str) -> Result<Type, String> {
    match name {
        "null" => Ok(Type::Null),
        "boolean" => Ok(Type::Boolean),
        "integer" => Ok(Type::Integer),
        "number" => Ok(Type::Number),
        "string" => Ok(Type::String),
        "array" => Ok(Type::Array),
        "object" => Ok(Type::Object),
        other => Err(format!("unknown type {other:?}")),
    }
}

fn optional_count(fields: &Map<String, Value>, keyword: &str) -> Result<Option<usize>, String> {
    fields.get(keyword).map_or(Ok(None), |value| {
        non_negative_usize(value)
            .map(Some)
            .ok_or_else(|| format!("{keyword} must be a non-negative integer"))
    })
}

fn non_negative_usize(value: &Value) -> Option<usize> {
    let Value::Number(number) = value else {
        return None;
    };
    let value = number.as_u64()?;
    usize::try_from(value).ok()
}

fn optional_number(fields: &Map<String, Value>, keyword: &str) -> Result<Option<Number>, String> {
    fields.get(keyword).map_or(Ok(None), |value| match value {
        Value::Number(number) if number.as_f64().is_some_and(f64::is_finite) => {
            Ok(Some(number.clone()))
        }
        _ => Err(format!("{keyword} must be a finite number")),
    })
}

fn optional_multiple_of(fields: &Map<String, Value>) -> Result<Option<Number>, String> {
    let Some(value) = fields.get("multipleOf") else {
        return Ok(None);
    };
    let Value::Number(number) = value else {
        return Err("multipleOf must be a positive finite number".into());
    };
    let valid = number
        .as_f64()
        .is_some_and(|value| value.is_finite() && value > 0.0);
    if !valid {
        return Err("multipleOf must be a positive finite number".into());
    }
    Ok(Some(number.clone()))
}

fn optional_schema(
    fields: &Map<String, Value>,
    keyword: &str,
    depth: usize,
) -> Result<Option<Box<Node>>, String> {
    fields
        .get(keyword)
        .map(|schema| {
            compile_node(schema, depth + 1)
                .map(Box::new)
                .map_err(|error| format!("{keyword}: {error}"))
        })
        .transpose()
}

fn compile_required(fields: &Map<String, Value>) -> Result<Vec<String>, String> {
    let Some(value) = fields.get("required") else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = value else {
        return Err("required must be an array of strings".into());
    };
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "required must be an array of strings".to_owned())
        })
        .collect()
}

fn compile_properties(
    value: Option<&Value>,
    depth: usize,
) -> Result<BTreeMap<String, Node>, String> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let Value::Object(properties) = value else {
        return Err("properties must be an object".into());
    };
    properties
        .iter()
        .map(|(name, schema)| {
            compile_node(schema, depth + 1)
                .map(|node| (name.clone(), node))
                .map_err(|error| format!("property {name:?}: {error}"))
        })
        .collect()
}

fn compile_schema_list(
    fields: &Map<String, Value>,
    keyword: &str,
    depth: usize,
) -> Result<Vec<Node>, String> {
    let Some(value) = fields.get(keyword) else {
        return Ok(Vec::new());
    };
    let Value::Array(schemas) = value else {
        return Err(format!("{keyword} must be an array of schemas"));
    };
    if schemas.is_empty() {
        return Err(format!("{keyword} must not be empty"));
    }
    schemas
        .iter()
        .map(|schema| {
            compile_node(schema, depth + 1).map_err(|error| format!("{keyword}: {error}"))
        })
        .collect()
}
