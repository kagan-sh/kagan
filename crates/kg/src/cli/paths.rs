use std::path::{Path, PathBuf};

use kg_domain::{BrowserOp, Op, OpError, PluginOp, PluginPreviewOp, is_git_source};

pub(crate) fn absolute(mut op: Op) -> Result<Op, OpError> {
    let cwd = std::env::current_dir()?;
    let anchor = |path: &mut PathBuf| {
        if path.is_relative() {
            *path = cwd.join(&*path);
        }
    };
    match &mut op {
        Op::Plugin(
            PluginOp::Check { path }
            | PluginOp::Share { path }
            | PluginOp::Dev { path, .. }
            | PluginOp::Types { path }
            | PluginOp::Preview {
                op: PluginPreviewOp::Start { path, .. },
            },
        )
        | Op::Skill(kg_domain::SkillOp::Add { path, .. })
        | Op::Project(kg_domain::ProjectOp::Add { path })
        | Op::Diagnostics(kg_domain::DiagnosticsOp::Export { path: Some(path) })
        | Op::Browser(BrowserOp::Screenshot {
            path: Some(path), ..
        }) => {
            anchor(path);
        }
        Op::Plugin(PluginOp::New { name, dir }) => {
            let path = dir.get_or_insert_with(|| PathBuf::from(name.as_str()));
            anchor(path);
        }
        Op::Plugin(
            PluginOp::Install { source, .. }
            | PluginOp::Index {
                op:
                    kg_domain::IndexOp::Add { location: source }
                    | kg_domain::IndexOp::Remove { location: source },
            },
        ) if !is_git_source(source) && Path::new(source.as_str()).exists() => {
            let mut path = PathBuf::from(&*source);
            anchor(&mut path);
            *source = path
                .to_str()
                .ok_or_else(|| OpError::Invalid("plugin path needs UTF-8".into()))?
                .into();
        }
        _ => {}
    }
    Ok(op)
}
