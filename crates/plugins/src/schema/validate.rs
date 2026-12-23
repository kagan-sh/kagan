use std::cmp::Ordering;

use serde_json::{Number, Value};

use super::node::{Node, ObjectSchema, Type};

pub(super) fn validate_node(node: &Node, instance: &Value, path: &str) -> Result<(), String> {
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
