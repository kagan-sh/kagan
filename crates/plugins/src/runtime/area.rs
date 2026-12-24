use serde::Deserialize;
use serde_json::{Number, Value};

use crate::module::{HostArguments, HostError, HostValue};
pub(crate) fn argument<T: for<'de> Deserialize<'de>>(
    args: &HostArguments,
    ix: usize,
) -> Result<T, HostError> {
    serde_json::from_value(from_host(args.value(ix)?)).map_err(error)
}

pub(crate) fn optional<T: for<'de> Deserialize<'de> + Default>(
    args: &HostArguments,
    ix: usize,
) -> Result<T, HostError> {
    args.get(ix).map_or_else(
        || Ok(T::default()),
        |value| serde_json::from_value(from_host(value)).map_err(error),
    )
}

pub(crate) fn error(error: impl std::fmt::Display) -> HostError {
    HostError::new(error.to_string())
}

pub(crate) fn to_host(value: Value) -> HostValue {
    value.into()
}

pub(crate) fn from_host(value: &HostValue) -> Value {
    match value {
        HostValue::Null | HostValue::Callback(_) => Value::Null,
        HostValue::Bool(flag) => Value::Bool(*flag),
        HostValue::Number(number) => number
            .to_string()
            .parse::<Number>()
            .map_or(Value::Null, Value::Number),
        HostValue::Str(text) => Value::String(text.clone()),
        HostValue::Bytes(bytes) => Value::Array(
            bytes
                .iter()
                .map(|byte| Value::from(u64::from(*byte)))
                .collect(),
        ),
        HostValue::Array(items) => Value::Array(items.iter().map(from_host).collect()),
        HostValue::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), from_host(value)))
                .collect(),
        ),
    }
}

pub(crate) fn byte(number: f64) -> Option<u8> {
    (number.is_finite() && number.fract() == 0.0 && (0.0..=255.0).contains(&number))
        .then(|| number.to_string().parse::<u8>().ok())
        .flatten()
}

pub(crate) fn bytes_from_items(items: &[HostValue], message: &str) -> Result<Vec<u8>, HostError> {
    items
        .iter()
        .map(|item| {
            item.as_number()
                .and_then(byte)
                .ok_or_else(|| HostError::new(message))
        })
        .collect()
}
