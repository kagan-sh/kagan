use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde_json::{Map, Number, Value};

const MAX_DEPTH: usize = 32;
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

#[derive(Debug)]
pub(crate) struct Validator {
    root: Node,
}

#[derive(Debug)]
enum Node {
    Allow,
    Deny,
    Object(Box<ObjectSchema>),
}

#[derive(Debug, Default)]
struct ObjectSchema {
    types: Option<Vec<Type>>,
    enum_values: Option<Vec<Value>>,
    const_value: Option<Value>,
    min_length: Option<usize>,
    max_length: Option<usize>,
    minimum: Option<Number>,
    maximum: Option<Number>,
    exclusive_minimum: Option<Number>,
    exclusive_maximum: Option<Number>,
    multiple_of: Option<Number>,
    items: Option<Box<Node>>,
    min_items: Option<usize>,
    max_items: Option<usize>,
    unique_items: bool,
    required: Vec<String>,
    properties: BTreeMap<String, Node>,
    additional_properties: Option<Box<Node>>,
    min_properties: Option<usize>,
    max_properties: Option<usize>,
    all_of: Vec<Node>,
    any_of: Vec<Node>,
    one_of: Vec<Node>,
    not: Option<Box<Node>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Type {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Array,
    Object,
}

impl Type {
    fn name(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Array => "array",
            Self::Object => "object",
        }
    }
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

fn compile_node(schema: &Value, depth: usize) -> Result<Node, String> {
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

fn validate_node(node: &Node, instance: &Value, path: &str) -> Result<(), String> {
    match node {
        Node::Allow => Ok(()),
        Node::Deny => Err(format!("{path}: no value is allowed")),
        Node::Object(schema) => validate_object(schema, instance, path),
    }
}

fn validate_object(schema: &ObjectSchema, instance: &Value, path: &str) -> Result<(), String> {
    if let Some(types) = &schema.types
        && !types.iter().any(|kind| matches_type(*kind, instance))
    {
        let expected = types
            .iter()
            .map(|kind| kind.name())
            .collect::<Vec<_>>()
            .join(" or ");
        return Err(format!(
            "{path}: expected {expected}, found {}",
            type_name(instance)
        ));
    }
    if let Some(values) = &schema.enum_values
        && !values.iter().any(|value| json_equal(value, instance))
    {
        return Err(format!(
            "{path}: value is not one of the allowed enum values"
        ));
    }
    if let Some(value) = &schema.const_value
        && !json_equal(value, instance)
    {
        return Err(format!("{path}: value does not match const"));
    }
    validate_string(schema, instance, path)?;
    validate_number(schema, instance, path)?;
    validate_array(schema, instance, path)?;
    validate_properties(schema, instance, path)?;
    validate_combinators(schema, instance, path)
}

fn matches_type(kind: Type, instance: &Value) -> bool {
    match kind {
        Type::Null => instance.is_null(),
        Type::Boolean => instance.is_boolean(),
        Type::Integer => matches!(instance, Value::Number(number) if is_integer(number)),
        Type::Number => instance.is_number(),
        Type::String => instance.is_string(),
        Type::Array => instance.is_array(),
        Type::Object => instance.is_object(),
    }
}

fn is_integer(number: &Number) -> bool {
    number.as_i64().is_some()
        || number.as_u64().is_some()
        || number
            .as_f64()
            .is_some_and(|value| value.is_finite() && value.fract() == 0.0)
}

fn type_name(instance: &Value) -> &'static str {
    match instance {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if is_integer(number) => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn validate_string(schema: &ObjectSchema, instance: &Value, path: &str) -> Result<(), String> {
    let Value::String(text) = instance else {
        return Ok(());
    };
    if schema.min_length.is_none() && schema.max_length.is_none() {
        return Ok(());
    }
    let length = text.chars().count();
    if let Some(min) = schema.min_length
        && length < min
    {
        return Err(format!("{path}: string is shorter than {min} characters"));
    }
    if let Some(max) = schema.max_length
        && length > max
    {
        return Err(format!("{path}: string is longer than {max} characters"));
    }
    Ok(())
}

fn validate_number(schema: &ObjectSchema, instance: &Value, path: &str) -> Result<(), String> {
    let Value::Number(number) = instance else {
        return Ok(());
    };
    if let Some(limit) = &schema.minimum
        && cmp_numbers(number, limit) == Ordering::Less
    {
        return Err(format!("{path}: number is below the minimum"));
    }
    if let Some(limit) = &schema.maximum
        && cmp_numbers(number, limit) == Ordering::Greater
    {
        return Err(format!("{path}: number is above the maximum"));
    }
    if let Some(limit) = &schema.exclusive_minimum
        && cmp_numbers(number, limit) != Ordering::Greater
    {
        return Err(format!("{path}: number is not above the exclusive minimum"));
    }
    if let Some(limit) = &schema.exclusive_maximum
        && cmp_numbers(number, limit) != Ordering::Less
    {
        return Err(format!("{path}: number is not below the exclusive maximum"));
    }
    if let Some(divisor) = &schema.multiple_of
        && !is_multiple_of(number, divisor)
    {
        return Err(format!("{path}: number is not a multiple of {divisor}"));
    }
    Ok(())
}

fn is_multiple_of(value: &Number, divisor: &Number) -> bool {
    if let (Some(value), Some(divisor)) = (value.as_u64(), divisor.as_u64()) {
        return divisor != 0 && value % divisor == 0;
    }
    if let (Some(value), Some(divisor)) = (value.as_i64(), divisor.as_i64()) {
        return divisor != 0 && value % divisor == 0;
    }
    let (Some(value), Some(divisor)) = (value.as_f64(), divisor.as_f64()) else {
        return false;
    };
    if !value.is_finite() || !divisor.is_finite() || divisor <= 0.0 {
        return false;
    }
    let quotient = value / divisor;
    if !quotient.is_finite() {
        return false;
    }
    let nearest = quotient.round();
    let tolerance = (f64::EPSILON * 8.0 * quotient.abs().max(1.0)).min(0.25);
    (quotient - nearest).abs() <= tolerance
}

fn cmp_numbers(left: &Number, right: &Number) -> Ordering {
    if let (Some(left), Some(right)) = (left.as_i64(), right.as_i64()) {
        return left.cmp(&right);
    }
    if let (Some(left), Some(right)) = (left.as_u64(), right.as_u64()) {
        return left.cmp(&right);
    }
    match (left.as_f64(), right.as_f64()) {
        (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    }
}

fn validate_array(schema: &ObjectSchema, instance: &Value, path: &str) -> Result<(), String> {
    let Value::Array(items) = instance else {
        return Ok(());
    };
    if let Some(min) = schema.min_items
        && items.len() < min
    {
        return Err(format!("{path}: array has fewer than {min} items"));
    }
    if let Some(max) = schema.max_items
        && items.len() > max
    {
        return Err(format!("{path}: array has more than {max} items"));
    }
    if schema.unique_items {
        for (index, item) in items.iter().enumerate() {
            if items.iter().take(index).any(|seen| json_equal(seen, item)) {
                return Err(format!("{path}[{index}]: duplicate array item"));
            }
        }
    }
    if let Some(child) = &schema.items {
        for (index, item) in items.iter().enumerate() {
            validate_node(child, item, &format!("{path}[{index}]"))?;
        }
    }
    Ok(())
}

fn validate_properties(schema: &ObjectSchema, instance: &Value, path: &str) -> Result<(), String> {
    let Value::Object(object) = instance else {
        return Ok(());
    };
    if let Some(min) = schema.min_properties
        && object.len() < min
    {
        return Err(format!("{path}: object has fewer than {min} properties"));
    }
    if let Some(max) = schema.max_properties
        && object.len() > max
    {
        return Err(format!("{path}: object has more than {max} properties"));
    }
    for key in &schema.required {
        if !object.contains_key(key) {
            return Err(format!("{path}: missing required property {key:?}"));
        }
    }
    for (key, value) in object {
        let child = schema
            .properties
            .get(key)
            .or(schema.additional_properties.as_deref());
        if let Some(child) = child {
            validate_node(child, value, &format!("{path}.{key}"))?;
        }
    }
    Ok(())
}

fn validate_combinators(schema: &ObjectSchema, instance: &Value, path: &str) -> Result<(), String> {
    for child in &schema.all_of {
        validate_node(child, instance, path)?;
    }
    if !schema.any_of.is_empty()
        && !schema
            .any_of
            .iter()
            .any(|child| validate_node(child, instance, path).is_ok())
    {
        return Err(format!("{path}: value matches none of anyOf"));
    }
    if !schema.one_of.is_empty() {
        let matches = schema
            .one_of
            .iter()
            .filter(|child| validate_node(child, instance, path).is_ok())
            .count();
        if matches != 1 {
            return Err(format!(
                "{path}: value matches {matches} of oneOf, expected 1"
            ));
        }
    }
    if let Some(child) = &schema.not
        && validate_node(child, instance, path).is_ok()
    {
        return Err(format!("{path}: value must not match not"));
    }
    Ok(())
}

fn json_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => cmp_numbers(left, right) == Ordering::Equal,
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| json_equal(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left.iter().all(|(key, value)| {
                    right.get(key).is_some_and(|other| json_equal(value, other))
                })
        }
        _ => left == right,
    }
}

#[cfg(test)]
mod tests;
