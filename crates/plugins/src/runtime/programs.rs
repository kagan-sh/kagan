use std::path::{Component, Path, PathBuf};

use crate::module::{HostArguments, HostError, HostModule, HostValue};
use kg_domain::{Op, OpResult, ProgramOp, ProgramSource};
use serde::{Deserialize, Serialize};

use crate::area::{argument, awaited, dispatch, error, to_host, with_app};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedProgramInput {
    name: String,
    line: String,
    #[serde(default)]
    acp: bool,
    #[serde(default)]
    icon: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgramEntry<'a> {
    command: &'a str,
    label: &'a str,
    source: ProgramSource,
    installed: bool,
    pinned: bool,
    acp: bool,
}

pub(crate) fn module(data: &Path) -> HostModule {
    let data = data.to_owned();
    HostModule::new("kagan/programs")
        .declarations(include_str!("programs.d.ts"))
        .async_function("list", |_| list())
        .async_function("save", move |args| {
            let data = data.clone();
            save(args, &data)
        })
        .async_function("remove", remove)
}

fn list() -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let listed = with_app(|cx| {
        awaited(
            kg_core::Workspace::dispatch(Op::Program(ProgramOp::Discover { project_id: None }), cx),
            cx,
        )
    })?;
    Ok(async move {
        let result = listed.await?.map_err(error)?;
        let OpResult::Programs(list) = result else {
            return Err(HostError::new("the program list did not read as programs"));
        };
        let entries: Vec<ProgramEntry<'_>> = list
            .programs
            .iter()
            .map(|program| ProgramEntry {
                command: &program.command,
                label: &program.label,
                source: program.source,
                installed: program.installed(),
                pinned: program.pinned,
                acp: program.acp,
            })
            .collect();
        Ok(to_host(serde_json::to_value(entries).map_err(error)?))
    })
}

fn save(
    args: &HostArguments,
    data: &Path,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let input: SavedProgramInput = argument(args, 0)?;
    let icon = match input.icon {
        Some(rel) => Some(confine_icon(data, &rel)?),
        None => None,
    };
    let op = Op::Program(ProgramOp::Save {
        name: input.name,
        line: input.line,
        acp: input.acp,
        icon,
    });
    dispatch(op)
}

fn remove(
    args: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let name: String = argument(args, 0)?;
    dispatch(Op::Program(ProgramOp::Remove { name }))
}

pub(crate) fn confine_icon(data: &Path, rel: &str) -> Result<PathBuf, HostError> {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(HostError::new("the icon must be a relative .svg path"));
    }
    let candidate = Path::new(rel);
    if candidate
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(HostError::new("the icon must be a relative .svg path"));
    }
    let root = dunce::canonicalize(data).map_err(error)?;
    let joined = dunce::canonicalize(root.join(candidate)).map_err(error)?;
    if joined == root || !joined.starts_with(&root) {
        return Err(HostError::new("the icon must be a relative .svg path"));
    }
    Ok(joined)
}
