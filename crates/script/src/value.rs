use std::{fmt, sync::Arc};

use rquickjs::{
    Array, Ctx, Exception, FromJs, Function, IntoJs, Object, Result as JsResult, TypedArray,
    Value as JsValue, function::Rest,
};

use crate::HostError;

const MAX_DEPTH: usize = 16;
const MAX_ARRAY_ITEMS: usize = 10_000;
const MAX_BRIDGE_NODES: usize = MAX_ARRAY_ITEMS + 1;
const MAX_BRIDGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct BridgeBudget {
    nodes: usize,
    bytes: usize,
}

impl BridgeBudget {
    fn charge_node(&mut self, ctx: &Ctx<'_>) -> JsResult<()> {
        self.nodes += 1;
        if self.nodes > MAX_BRIDGE_NODES {
            return Err(Exception::throw_range(
                ctx,
                &format!("a host argument may not exceed {MAX_BRIDGE_NODES} nodes"),
            ));
        }
        Ok(())
    }

    fn charge_bytes(&mut self, ctx: &Ctx<'_>, bytes: usize) -> JsResult<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > MAX_BRIDGE_BYTES {
            return Err(Exception::throw_range(
                ctx,
                &format!(
                    "a host argument may not exceed {} MiB",
                    MAX_BRIDGE_BYTES >> 20
                ),
            ));
        }
        Ok(())
    }
}

/// A value crossing the host boundary: the JSON shape, with ordered object fields.
#[derive(Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
    Callback(Arc<dyn Fn(Args) -> Result<Value, HostError> + Send + Sync>),
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => f.write_str("Null"),
            Value::Bool(value) => f.debug_tuple("Bool").field(value).finish(),
            Value::Number(value) => f.debug_tuple("Number").field(value).finish(),
            Value::Str(value) => f.debug_tuple("Str").field(value).finish(),
            Value::Bytes(value) => f.debug_tuple("Bytes").field(value).finish(),
            Value::Array(values) => f.debug_tuple("Array").field(values).finish(),
            Value::Object(fields) => f.debug_tuple("Object").field(fields).finish(),
            Value::Callback(_) => f.write_str("Callback(<function>)"),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(left), Value::Bool(right)) => left == right,
            (Value::Number(left), Value::Number(right)) => left == right,
            (Value::Str(left), Value::Str(right)) => left == right,
            (Value::Bytes(left), Value::Bytes(right)) => left == right,
            (Value::Array(left), Value::Array(right)) => left == right,
            (Value::Object(left), Value::Object(right)) => left == right,
            (Value::Callback(left), Value::Callback(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}

impl Value {
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(value) => Some(value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(value) => Some(value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(values) => Some(values),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(fields) => Some(fields),
            _ => None,
        }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object()?
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    #[must_use]
    pub fn describe(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "a boolean",
            Value::Number(_) => "a number",
            Value::Str(_) => "a string",
            Value::Bytes(_) => "a byte array",
            Value::Array(_) => "an array",
            Value::Object(_) => "an object",
            Value::Callback(_) => "a function",
        }
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

macro_rules! from_lossless_number {
    ($($type:ty),* $(,)?) => {
        $(
            impl From<$type> for Value {
                fn from(value: $type) -> Self {
                    Value::Number(f64::from(value))
                }
            }
        )*
    };
}

from_lossless_number!(f32, f64, i8, i16, i32, u8, u16, u32);

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Number(serde_json::Number::from(value).as_f64().unwrap_or(f64::NAN))
    }
}

impl From<u64> for Value {
    fn from(value: u64) -> Self {
        Value::Number(serde_json::Number::from(value).as_f64().unwrap_or(f64::NAN))
    }
}

impl From<isize> for Value {
    fn from(value: isize) -> Self {
        Value::from(i64::try_from(value).unwrap_or(i64::MIN))
    }
}

impl From<usize> for Value {
    fn from(value: usize) -> Self {
        Value::from(u64::try_from(value).unwrap_or(u64::MIN))
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::Str(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::Str(value.to_owned())
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(values: Vec<T>) -> Self {
        Value::Array(values.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Value::Null, Into::into)
    }
}

impl From<serde_json::Value> for Value {
    fn from(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(flag) => Value::Bool(flag),
            serde_json::Value::Number(number) => number.as_f64().map_or(Value::Null, Value::Number),
            serde_json::Value::String(text) => Value::Str(text),
            serde_json::Value::Array(values) => {
                Value::Array(values.into_iter().map(Into::into).collect())
            }
            serde_json::Value::Object(map) => {
                Value::Object(map.into_iter().map(|(k, v)| (k, v.into())).collect())
            }
        }
    }
}

impl From<Value> for serde_json::Value {
    fn from(value: Value) -> Self {
        match value {
            Value::Null | Value::Callback(_) => serde_json::Value::Null,
            Value::Bool(flag) => serde_json::Value::Bool(flag),
            Value::Number(number) => serde_json::Number::from_f64(number)
                .map_or(serde_json::Value::Null, serde_json::Value::Number),
            Value::Str(text) => serde_json::Value::String(text),
            Value::Bytes(bytes) => {
                serde_json::Value::Array(bytes.into_iter().map(Into::into).collect())
            }
            Value::Array(values) => {
                serde_json::Value::Array(values.into_iter().map(Into::into).collect())
            }
            Value::Object(fields) => {
                serde_json::Value::Object(fields.into_iter().map(|(k, v)| (k, v.into())).collect())
            }
        }
    }
}

/// The positional arguments of one host call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    values: Vec<Value>,
}

impl Args {
    pub fn new(values: impl IntoIterator<Item = Value>) -> Self {
        Self {
            values: values.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the call passed no arguments.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The argument at `index`, if it was passed.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Value> {
        self.values.get(index)
    }

    /// The argument at `index`.
    ///
    /// # Errors
    ///
    /// Returns a host error naming the missing position.
    pub fn value(&self, index: usize) -> Result<&Value, HostError> {
        self.values.get(index).ok_or_else(|| {
            HostError::new(format!(
                "argument {} is missing; {} were passed",
                index + 1,
                self.values.len()
            ))
        })
    }

    /// The argument at `index` as a string.
    ///
    /// # Errors
    ///
    /// Returns a host error when the argument is missing or not a string.
    pub fn string(&self, index: usize) -> Result<&str, HostError> {
        let value = self.value(index)?;
        value
            .as_str()
            .ok_or_else(|| mistyped(index, "a string", value))
    }

    /// The argument at `index` as a number.
    ///
    /// # Errors
    ///
    /// Returns a host error when the argument is missing or not a number.
    pub fn number(&self, index: usize) -> Result<f64, HostError> {
        let value = self.value(index)?;
        value
            .as_number()
            .ok_or_else(|| mistyped(index, "a number", value))
    }

    /// The argument at `index` as a whole number.
    ///
    /// # Errors
    ///
    /// Returns a host error when the argument is missing, not an integer or outside the `i64` range.
    pub fn integer(&self, index: usize) -> Result<i64, HostError> {
        let number = self.number(index)?;
        if number.fract() != 0. {
            return Err(HostError::new(format!(
                "argument {} must be a whole number, got {number}",
                index + 1
            )));
        }
        format!("{number:.0}").parse::<i64>().map_err(|_| {
            HostError::new(format!(
                "argument {} is outside the integer range",
                index + 1
            ))
        })
    }

    /// The argument at `index` as a boolean.
    ///
    /// # Errors
    ///
    /// Returns a host error when the argument is missing or not a boolean.
    pub fn boolean(&self, index: usize) -> Result<bool, HostError> {
        let value = self.value(index)?;
        value
            .as_bool()
            .ok_or_else(|| mistyped(index, "a boolean", value))
    }
}

fn mistyped(index: usize, expected: &str, got: &Value) -> HostError {
    HostError::new(format!(
        "argument {} must be {expected}, got {}",
        index + 1,
        got.describe()
    ))
}

fn from_js<'js>(
    ctx: &Ctx<'js>,
    value: &JsValue<'js>,
    depth: usize,
    budget: &mut BridgeBudget,
) -> JsResult<Value> {
    if depth > MAX_DEPTH {
        return Err(Exception::throw_type(
            ctx,
            &format!("a host argument may not nest more than {MAX_DEPTH} levels deep"),
        ));
    }
    budget.charge_node(ctx)?;
    if value.is_null() || value.is_undefined() {
        return Ok(Value::Null);
    }
    if let Some(flag) = value.as_bool() {
        return Ok(Value::Bool(flag));
    }
    if let Some(number) = value.as_number() {
        return Ok(Value::Number(number));
    }
    if let Some(text) = value.as_string() {
        let text = text.to_string()?;
        budget.charge_bytes(ctx, text.len())?;
        return Ok(Value::Str(text));
    }
    if let Some(bytes) = value
        .as_object()
        .and_then(|object| object.as_typed_array::<u8>())
    {
        // SAFETY: the bytes are copied before any JavaScript can run again.
        let bytes = unsafe { bytes.as_bytes() }
            .ok_or_else(|| Exception::throw_type(ctx, "a typed array is detached"))?;
        budget.charge_bytes(ctx, bytes.len())?;
        return Ok(Value::Bytes(bytes.to_vec()));
    }
    if let Some(array) = value.as_array() {
        let length = array.len();
        if length > MAX_ARRAY_ITEMS {
            return Err(Exception::throw_range(
                ctx,
                &format!("array has {length} items, over the {MAX_ARRAY_ITEMS}-item bridge limit"),
            ));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(length)
            .map_err(|_| Exception::throw_range(ctx, "host array could not be reserved"))?;
        for index in 0..length {
            let item = array.get(index)?;
            values.push(from_js(ctx, &item, depth + 1, budget)?);
        }
        return Ok(Value::Array(values));
    }
    if value.as_function().is_some() {
        return Err(Exception::throw_type(
            ctx,
            "a host function cannot be passed a callback; host calls take and return plain data only",
        ));
    }
    if let Some(object) = value.as_object() {
        let mut fields = Vec::new();
        for entry in object.props::<String, JsValue>() {
            let (key, value) = entry?;
            budget.charge_bytes(ctx, key.len())?;
            fields.push((key, from_js(ctx, &value, depth + 1, budget)?));
        }
        return Ok(Value::Object(fields));
    }
    Err(Exception::throw_type(
        ctx,
        "unsupported host argument; expected null, a boolean, a number, a string, an array or a plain object",
    ))
}

pub(crate) fn into_js<'js>(ctx: &Ctx<'js>, value: Value) -> JsResult<JsValue<'js>> {
    Ok(match value {
        Value::Null => JsValue::new_null(ctx.clone()),
        Value::Bool(flag) => JsValue::new_bool(ctx.clone(), flag),
        Value::Number(number) => JsValue::new_number(ctx.clone(), number),
        Value::Str(text) => rquickjs::String::from_str(ctx.clone(), &text)?.into_value(),
        Value::Bytes(bytes) => TypedArray::<u8>::new_copy(ctx.clone(), &bytes)?.into_value(),
        Value::Callback(callback) => {
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, args: Rest<Argument>| {
                let args = Args::new(args.0.into_iter().map(|argument| argument.0));
                match callback(args) {
                    Ok(value) => Ok(Bridged(value)),
                    Err(error) => Err(Exception::throw_message(&ctx, error.message())),
                }
            })?
            .into_value()
        }
        Value::Array(values) => {
            let array = Array::new(ctx.clone())?;
            for (index, value) in values.into_iter().enumerate() {
                array.set(index, into_js(ctx, value)?)?;
            }
            array.into_value()
        }
        Value::Object(fields) => {
            let object = Object::new(ctx.clone())?;
            for (key, value) in fields {
                object.set(key, into_js(ctx, value)?)?;
            }
            object.into_value()
        }
    })
}

pub(crate) struct Argument(pub Value);

impl<'js> FromJs<'js> for Argument {
    fn from_js(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<Self> {
        let mut budget = BridgeBudget::default();
        Ok(Self(from_js(ctx, &value, 0, &mut budget)?))
    }
}

pub(crate) struct Bridged(pub Value);

impl<'js> IntoJs<'js> for Bridged {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<JsValue<'js>> {
        into_js(ctx, self.0)
    }
}

pub(crate) struct Printable(pub String);

impl<'js> FromJs<'js> for Printable {
    fn from_js(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<Self> {
        if let Some(text) = value.as_string() {
            return Ok(Self(text.to_string()?));
        }
        if value.is_undefined() {
            return Ok(Self("undefined".into()));
        }
        if value.is_null() {
            return Ok(Self("null".into()));
        }
        if value.as_function().is_some() {
            return Ok(Self("[function]".into()));
        }
        if let Some(text) = ctx
            .json_stringify(value.clone())
            .ok()
            .flatten()
            .and_then(|text| text.to_string().ok())
        {
            return Ok(Self(text));
        }
        Ok(Self(value.type_name().to_owned()))
    }
}
