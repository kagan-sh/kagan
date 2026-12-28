use kg_domain::{
    EnvironmentId, EnvironmentSpec, InteractionOption, OptionChoice, ProjectBranch,
    valid_theme_choice, valid_theme_id,
};
use serde_json::Value;

pub(super) fn json(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

fn split_kv(raw: &str, trim: bool, usage: &'static str) -> Result<(String, String), &'static str> {
    let (key, value) = raw.split_once('=').ok_or(usage)?;
    let (key, value) = if trim {
        (key.trim(), value.trim())
    } else {
        (key, value)
    };
    if key.is_empty() || value.is_empty() {
        return Err(usage);
    }
    Ok((key.to_owned(), value.to_owned()))
}

pub(super) fn parse_option(raw: &str) -> Result<InteractionOption, &'static str> {
    let (id, label) = split_kv(raw, false, "an option is id=label")?;
    Ok(InteractionOption {
        id,
        label,
        description: None,
        role: None,
    })
}

pub(super) fn parse_detail(raw: &str) -> Result<(String, String), &'static str> {
    split_kv(raw, false, "a description is id=text")
}

pub(super) fn parse_choice(raw: &str) -> Result<OptionChoice, &'static str> {
    let (id, value) = split_kv(raw, true, "an option is id=value")?;
    Ok(OptionChoice { id, value })
}

pub(super) fn environment_spec(text: &str) -> Result<EnvironmentSpec, String> {
    match text.split_once(':') {
        None if text == "project-default" => Ok(EnvironmentSpec::ProjectDefault),
        Some(("project-on", rest)) => project_on(text, rest),
        None if text == "personal" => Ok(EnvironmentSpec::Personal),
        None if text == "worktree" => Ok(EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        }),
        Some(("worktree", rest)) => {
            let (base, branch) = match rest.split_once(':') {
                Some((base, branch)) => (present(base), present(branch)),
                None => (present(rest), None),
            };
            Ok(EnvironmentSpec::Worktree {
                base_branch: base,
                branch,
            })
        }
        Some(("reuse", id)) => Ok(EnvironmentSpec::Reuse {
            environment_id: EnvironmentId(id.to_owned()),
        }),
        _ => Err(format!("unknown environment {text:?}")),
    }
}

fn project_on(text: &str, rest: &str) -> Result<EnvironmentSpec, String> {
    let (kind, name) = rest
        .split_once(':')
        .ok_or_else(|| format!("project-on needs checkout:<branch> or new:<base>, not {text:?}"))?;
    let branch = match kind {
        "checkout" | "new" if name.is_empty() => {
            return Err(format!("project-on needs a branch, not {text:?}"));
        }
        "checkout" => ProjectBranch::Checkout {
            name: name.to_owned(),
        },
        "new" => ProjectBranch::New {
            base: name.to_owned(),
        },
        _ => return Err(format!("project-on needs checkout or new, not {text:?}")),
    };
    Ok(EnvironmentSpec::ProjectOn { branch })
}

fn present(text: &str) -> Option<String> {
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}

pub(super) fn theme_id(id: &str) -> Result<String, String> {
    if valid_theme_id(id) {
        Ok(id.to_owned())
    } else {
        Err("theme id must contain only lowercase letters, digits and dashes".into())
    }
}

pub(super) fn theme_choice(id: &str) -> Result<String, String> {
    if valid_theme_choice(id) {
        Ok(id.to_owned())
    } else {
        Err(
            "theme must be an id of lowercase letters, digits and dashes, or <plugin id>/<id>"
                .into(),
        )
    }
}

#[cfg(test)]
mod parse_tests {
    use kg_domain::{InteractionOption, OptionChoice};

    use super::{parse_choice, parse_option};

    #[test]
    fn an_option_is_a_nonempty_id_and_label() {
        assert_eq!(
            parse_option("allow=Allow once"),
            Ok(InteractionOption {
                id: "allow".into(),
                label: "Allow once".into(),
                description: None,
                role: None,
            })
        );
        for raw in ["allow", "=label", "id=", "="] {
            assert_eq!(parse_option(raw), Err("an option is id=label"), "{raw:?}");
        }
    }

    #[test]
    fn a_run_option_is_a_nonempty_id_and_value() {
        assert_eq!(
            parse_choice("model = opencode-go/deepseek-v4.1-flash"),
            Ok(OptionChoice {
                id: "model".into(),
                value: "opencode-go/deepseek-v4.1-flash".into(),
            })
        );
        for raw in ["model", "=opus", "model=", "="] {
            assert_eq!(parse_choice(raw), Err("an option is id=value"), "{raw:?}");
        }
    }
}

#[cfg(test)]
mod env_tests {
    use kg_domain::{EnvironmentId, EnvironmentSpec, ProjectBranch};

    use super::environment_spec;

    #[test]
    fn an_environment_word_names_its_kind() {
        assert_eq!(
            environment_spec("project-default"),
            Ok(EnvironmentSpec::ProjectDefault)
        );
        assert_eq!(
            environment_spec("project-on:checkout:topic"),
            Ok(EnvironmentSpec::ProjectOn {
                branch: ProjectBranch::Checkout {
                    name: "topic".into()
                }
            })
        );
        assert_eq!(
            environment_spec("project-on:new:main"),
            Ok(EnvironmentSpec::ProjectOn {
                branch: ProjectBranch::New {
                    base: "main".into()
                }
            })
        );
        assert_eq!(environment_spec("personal"), Ok(EnvironmentSpec::Personal));
        assert_eq!(
            environment_spec("worktree"),
            Ok(EnvironmentSpec::Worktree {
                base_branch: None,
                branch: None
            })
        );
        assert_eq!(
            environment_spec("worktree:main:thread-1"),
            Ok(EnvironmentSpec::Worktree {
                base_branch: Some("main".into()),
                branch: Some("thread-1".into())
            })
        );
        assert_eq!(
            environment_spec("worktree::thread-1"),
            Ok(EnvironmentSpec::Worktree {
                base_branch: None,
                branch: Some("thread-1".into())
            })
        );
        assert_eq!(
            environment_spec("reuse:env_1"),
            Ok(EnvironmentSpec::Reuse {
                environment_id: EnvironmentId("env_1".into())
            })
        );
    }

    #[test]
    fn an_unknown_environment_is_refused() {
        assert_eq!(
            environment_spec("elsewhere"),
            Err("unknown environment \"elsewhere\"".into())
        );
        assert_eq!(
            environment_spec("project-on:foo:"),
            Err("project-on needs checkout or new, not \"project-on:foo:\"".into())
        );
        assert_eq!(
            environment_spec("project-on:checkout:"),
            Err("project-on needs a branch, not \"project-on:checkout:\"".into())
        );
    }
}
