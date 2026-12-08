//! The op a draft names: what its words become, and what it is still missing.

use kg_domain::{AutomationOp, Clock, Cron, INTERVAL_MAX, Link, Op, OptionChoice, acp_command};

use super::draft::Draft;
use super::words::{Kind, Missing};

/// The one time flag the draft names, as `AutomationOp` spreads it.
#[derive(Default)]
struct TimeFlags {
    every: Option<u16>,
    daily: Option<Clock>,
    weekdays: Option<Clock>,
    cron: Option<String>,
    in_minutes: Option<u16>,
}

impl Draft {
    /// The op the sentence names, or the first word it is still missing.
    pub(super) fn op(&self, cx: &gpui_kit::App) -> Result<Op, Missing> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err(Missing::Name);
        }
        let flags = self.time_flags(cx)?;
        let program = self.program.read(cx).value().trim().to_owned();
        if program.is_empty() {
            return Err(Missing::Program);
        }
        let body = self.text.read(cx).value().to_string();
        if body.trim().is_empty() {
            return Err(Missing::Text);
        }
        let agent = acp_command(&program).is_some();
        let options = if agent {
            option_choices(self.options.read(cx).value().as_ref())?
        } else {
            Vec::new()
        };
        let link = if agent { self.link } else { Link::Terminal };
        let environment = self.folder.spec();
        Ok(match &self.editing {
            Some(id) => Op::Automation(AutomationOp::Update {
                id: id.clone(),
                name: Some(name),
                text: Some(body),
                program: Some(program),
                every: flags.every,
                daily: flags.daily,
                weekdays: flags.weekdays,
                cron: flags.cron,
                in_minutes: flags.in_minutes,
                environment: Some(environment),
                link: Some(link),
                options: Some(options),
            }),
            None => Op::Automation(AutomationOp::Add {
                name,
                body,
                project_id: self.project.clone(),
                program,
                link,
                every: flags.every,
                daily: flags.daily,
                weekdays: flags.weekdays,
                cron: flags.cron,
                in_minutes: flags.in_minutes,
                environment,
                options,
            }),
        })
    }

    /// The sentence's missing word, when it has one. The options field says its own word.
    pub(super) fn missing(&self, cx: &gpui_kit::App) -> Option<Missing> {
        self.op(cx)
            .err()
            .filter(|missing| *missing != Missing::Options)
    }

    /// Whether Save would write: every word including the options field's.
    pub(super) fn saveable(&self, cx: &gpui_kit::App) -> bool {
        self.op(cx).is_ok()
    }

    fn time_flags(&self, cx: &gpui_kit::App) -> Result<TimeFlags, Missing> {
        let text = self.value.read(cx).value().trim().to_owned();
        if self
            .seeded
            .as_ref()
            .is_some_and(|(kind, seeded)| *kind == self.kind && *seeded == text)
            && self.origin.is_some()
        {
            return Ok(TimeFlags::default());
        }
        if text.is_empty() {
            return Err(Missing::Time);
        }
        Ok(match self.kind {
            Kind::Every => TimeFlags {
                every: Some(minutes(&text)?),
                ..TimeFlags::default()
            },
            Kind::Once => TimeFlags {
                in_minutes: Some(minutes(&text)?),
                ..TimeFlags::default()
            },
            Kind::Daily => TimeFlags {
                daily: Some(clock(&text)?),
                ..TimeFlags::default()
            },
            Kind::Weekdays => TimeFlags {
                weekdays: Some(clock(&text)?),
                ..TimeFlags::default()
            },
            Kind::Cron => {
                Cron::parse(&text).map_err(|_| Missing::Time)?;
                TimeFlags {
                    cron: Some(text),
                    ..TimeFlags::default()
                }
            }
        })
    }
}

pub(super) fn minutes(text: &str) -> Result<u16, Missing> {
    let value: u16 = text.trim().parse().map_err(|_| Missing::Time)?;
    if (1..=INTERVAL_MAX).contains(&value) {
        Ok(value)
    } else {
        Err(Missing::Time)
    }
}

fn clock(text: &str) -> Result<Clock, Missing> {
    text.trim().parse().map_err(|_| Missing::Time)
}

pub(super) fn option_choices(text: &str) -> Result<Vec<OptionChoice>, Missing> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (id, value) = part.split_once('=').ok_or(Missing::Options)?;
            let (id, value) = (id.trim(), value.trim());
            if id.is_empty() || value.is_empty() {
                return Err(Missing::Options);
            }
            Ok(OptionChoice {
                id: id.to_owned(),
                value: value.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::option_choices;

    #[test]
    fn a_typed_option_pair_reads_as_an_id_and_a_value() {
        let options = option_choices("model=opus, effort=high").unwrap();
        assert_eq!(options.len(), 2);
        assert_eq!(options[1].id, "effort");
        assert_eq!(options[1].value, "high");
    }

    #[test]
    fn an_option_without_a_value_is_refused() {
        assert!(option_choices("model").is_err());
        assert!(option_choices("=opus").is_err());
    }
}
