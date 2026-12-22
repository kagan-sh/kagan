use serde_json::Value;

/// The most bytes a paste, a send, a steer, a queued edit, an input, a report or a browser fill carries.
pub const TEXT_MAX: usize = 1024 * 1024;

// Text a paste or a fill carries. A client reads `--file` and sends the text, never the path.
pub(super) fn carried_text<P>(text: Option<&String>, file: Option<&P>) -> Result<(), String> {
    match (text, file) {
        (Some(_), Some(_)) => Err("pass the text or --file, not both".into()),
        (None, None) => Err("pass the text or --file".into()),
        (None, Some(_)) => Err("send the text, not a path".into()),
        (Some(text), None) if text.len() > TEXT_MAX => Err(over_cap()),
        (Some(_), None) => Ok(()),
    }
}

pub(super) fn over_cap() -> String {
    format!("text is over {} MiB", TEXT_MAX >> 20)
}

pub(super) fn json(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}
