use kg_domain::OpError;

use crate::host::database::Result;

const MAX_ID: usize = 64;
const MAX_LABEL: usize = 128;
const MAX_TEXT: usize = kg_domain::ASK_TEXT_MAX_CHARS;

pub(super) fn validate_fields(
    fields: Vec<kg_domain::AskField>,
) -> Result<Vec<kg_domain::AskField>> {
    if fields.len() > 32 {
        return Err(OpError::Invalid("ask allows at most 32 fields".into()));
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut cleaned = Vec::with_capacity(fields.len());
    for field in fields {
        let cleaned_field = match field {
            kg_domain::AskField::String {
                id,
                label,
                placeholder,
                default,
            } => {
                let id = trim_id(&id, "field")?;
                let label = trim_label(&label, "field")?;
                kg_domain::AskField::String {
                    id,
                    label,
                    placeholder: trim_text(placeholder, "placeholder")?,
                    default: trim_text(default, "default")?,
                }
            }
            kg_domain::AskField::Boolean { id, label, default } => kg_domain::AskField::Boolean {
                id: trim_id(&id, "field")?,
                label: trim_label(&label, "field")?,
                default,
            },
            kg_domain::AskField::Number { id, label, default } => kg_domain::AskField::Number {
                id: trim_id(&id, "field")?,
                label: trim_label(&label, "field")?,
                default,
            },
            kg_domain::AskField::Select {
                id,
                label,
                choices,
                default,
                required,
            } => {
                let choices: Vec<_> = choices
                    .into_iter()
                    .map(|choice| {
                        Ok(kg_domain::InteractionOption {
                            id: trim_id(&choice.id, "choice")?,
                            label: trim_label(&choice.label, "choice")?,
                            description: None,
                            role: None,
                        })
                    })
                    .collect::<Result<_>>()?;
                if choices.is_empty() {
                    return Err(OpError::Invalid(
                        "a select field needs at least one choice, each with an id and a label"
                            .into(),
                    ));
                }
                if choices.len() > 32 {
                    return Err(OpError::Invalid(
                        "a select field allows at most 32 choices".into(),
                    ));
                }
                let mut choice_ids = std::collections::BTreeSet::new();
                for choice in &choices {
                    if !choice_ids.insert(choice.id.clone()) {
                        return Err(OpError::Invalid(format!(
                            "select choice id {} is repeated",
                            choice.id
                        )));
                    }
                }
                let default = trim_text(default, "default")?;
                if let Some(default) = &default
                    && !choices.iter().any(|choice| choice.id == *default)
                {
                    return Err(OpError::Invalid(
                        "a select field default must be one of its choices".into(),
                    ));
                }
                kg_domain::AskField::Select {
                    id: trim_id(&id, "field")?,
                    label: trim_label(&label, "field")?,
                    choices,
                    default,
                    required,
                }
            }
        };
        if !ids.insert(cleaned_field.id().to_owned()) {
            return Err(OpError::Invalid(format!(
                "ask field id {} is repeated",
                cleaned_field.id()
            )));
        }
        cleaned.push(cleaned_field);
    }
    Ok(cleaned)
}

fn trim_id(id: &str, kind: &str) -> Result<String> {
    let id = id.trim();
    if id.is_empty() {
        return Err(OpError::Invalid(format!("{kind} needs an id")));
    }
    if id.chars().count() > MAX_ID {
        return Err(OpError::Invalid(format!(
            "{kind} id is at most {MAX_ID} characters"
        )));
    }
    Ok(id.to_owned())
}

pub(super) fn trim_label(label: &str, kind: &str) -> Result<String> {
    let label = label.trim();
    if label.is_empty() {
        return Err(OpError::Invalid(format!("{kind} needs a label")));
    }
    if label.chars().count() > MAX_LABEL {
        return Err(OpError::Invalid(format!(
            "{kind} label is at most {MAX_LABEL} characters"
        )));
    }
    Ok(label.to_owned())
}

fn trim_text(value: Option<String>, kind: &str) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_TEXT {
        return Err(OpError::Invalid(format!(
            "ask {kind} is at most {MAX_TEXT} characters"
        )));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(super) fn capped_answer(text: String) -> Result<String> {
    if text.chars().count() > MAX_TEXT {
        return Err(OpError::Invalid(format!(
            "ask answer text is at most {MAX_TEXT} characters"
        )));
    }
    Ok(text)
}

pub(super) fn check_answer_fields(
    declared: &[kg_domain::AskField],
    mut fields: std::collections::BTreeMap<String, serde_json::Value>,
) -> Result<std::collections::BTreeMap<String, serde_json::Value>> {
    let mut cleaned = std::collections::BTreeMap::new();
    for field in declared {
        let value = fields.remove(field.id()).ok_or_else(|| {
            OpError::Invalid(format!("ask answer is missing field {}", field.id()))
        })?;
        let value = match (field, value) {
            (kg_domain::AskField::String { .. }, serde_json::Value::String(text)) => {
                serde_json::Value::String(capped_answer(text)?)
            }
            (kg_domain::AskField::Boolean { .. }, serde_json::Value::Bool(flag)) => {
                serde_json::Value::Bool(flag)
            }
            (kg_domain::AskField::Number { .. }, serde_json::Value::Number(number))
                if number.as_i64().is_some() =>
            {
                serde_json::Value::Number(number)
            }
            (kg_domain::AskField::Select { choices, .. }, serde_json::Value::String(choice))
                if choices.iter().any(|option| option.id == choice) =>
            {
                serde_json::Value::String(capped_answer(choice)?)
            }
            (
                kg_domain::AskField::Select {
                    required: false, ..
                },
                serde_json::Value::Null,
            ) => serde_json::Value::Null,
            (kg_domain::AskField::Select { required: true, .. }, serde_json::Value::Null) => {
                return Err(OpError::Invalid(format!(
                    "ask answer field {} needs a choice",
                    field.id()
                )));
            }
            _ => {
                return Err(OpError::Invalid(format!(
                    "ask answer field {} has the wrong kind of value",
                    field.id()
                )));
            }
        };
        cleaned.insert(field.id().to_owned(), value);
    }
    if let Some(extra) = fields.keys().next() {
        return Err(OpError::Invalid(format!(
            "ask answer has unknown field {extra}"
        )));
    }
    Ok(cleaned)
}
