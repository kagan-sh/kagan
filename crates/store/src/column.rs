use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

pub(crate) struct Text<T>(pub T);

impl<T: Serialize> ToSql for Text<T> {
    fn to_sql(&self, a: Assign<'_>) -> rusqlite::Result<()> {
        match serde_json::to_value(&self.0) {
            Ok(Value::String(text)) => a.assign_transient_text(text),
            Ok(Value::Null) => a.assign_null(),
            Ok(other) => Err(rusqlite::Error::ToSqlConversionFailure(
                format!("not a text column value: {other}").into(),
            )),
            Err(error) => Err(rusqlite::Error::ToSqlConversionFailure(error.into())),
        }
    }
}

impl<T: DeserializeOwned> FromSql for Text<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let value = match value {
            ValueRef::Null => Value::Null,
            other => Value::String(other.as_str()?.to_owned()),
        };
        serde_json::from_value(value)
            .map(Text)
            .map_err(FromSqlError::other)
    }
}

pub(crate) struct Json<T>(pub T);

impl<T: Serialize> ToSql for Json<T> {
    fn to_sql(&self, a: Assign<'_>) -> rusqlite::Result<()> {
        let text = serde_json::to_string(&self.0)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
        a.assign_transient_text(text)
    }
}

impl<T: DeserializeOwned> FromSql for Json<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?)
            .map(Json)
            .map_err(FromSqlError::other)
    }
}
