use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use kg_domain::{OpError, OpResult, ProjectId, Skill, SkillOp, SkillSource, ThreadId};

use crate::common::missing;
use crate::host::database::Result;
use crate::runtime::Runtime;
use crate::workspace::{WorkspaceEvent, WorkspaceHandle};

mod bundled;
mod frontmatter;
mod template;

mod catalog;
mod hash_tree;
mod plugin_commands;
pub use hash_tree::hash_tree;

use bundled::BUNDLED;
use catalog::{Catalog, Loaded, materialize, read, reserved, shared, valid_name, write};

pub(crate) async fn catalog(
    handle: &WorkspaceHandle,
    project_id: Option<ProjectId>,
) -> Result<Catalog> {
    let (data_dir, project, database) = handle.update(|workspace, _| -> Result<_> {
        let project = project_id
            .as_ref()
            .map(|id| {
                workspace
                    .projects
                    .get(id)
                    .map(|entity| entity.record.path.clone())
                    .ok_or_else(|| missing("project", id))
            })
            .transpose()?;
        Ok((
            workspace.data_dir.clone(),
            project,
            workspace.database.clone(),
        ))
    })??;
    let active = handle.forward(crate::PluginRequest::SafeModeActive).await?;
    let safe_mode = match active {
        OpResult::Setting(serde_json::Value::Bool(on)) => on,
        _ => matches!(
            database
                .call(|store| store.setting(kg_domain::prefs::PLUGIN_SAFE_MODE))
                .await?,
            Some(serde_json::Value::Bool(true))
        ),
    };
    let plugins = if safe_mode {
        Vec::new()
    } else {
        database.call(|store| store.plugins()).await?
    };
    let OpResult::PluginCommands(commands) = handle.forward(crate::PluginRequest::Commands).await?
    else {
        return Err(OpError::Failed("plugin host returned no commands".into()));
    };
    let generated = plugin_commands::skill(&commands);
    let runtime = handle.runtime()?;
    runtime
        .spawn_blocking(move || {
            let mut files: Vec<(&str, &str, &str)> = BUNDLED
                .iter()
                .flat_map(|&(name, entries)| {
                    entries.iter().map(move |&(path, text)| (name, path, text))
                })
                .collect();
            let mut names: Vec<&str> = BUNDLED.iter().map(|&(name, _)| name).collect();
            if let Some(text) = &generated {
                files.push((plugin_commands::NAME, "SKILL.md", text));
                names.push(plugin_commands::NAME);
            }
            let root = materialize(&data_dir, &files)?;
            let mut catalog = shared(plugins, &root, &names)?;
            catalog.folder(&data_dir.join("skills"), SkillSource::User);
            if let Some(project) = project {
                catalog.folder(&project.join(".kagan/skills"), SkillSource::Project);
            }
            Ok(catalog)
        })
        .await
}
/// The tool core serves itself, so a thread can read a skill without the plugin host.
pub(crate) const SKILL_LOAD: &str = "skill_load";

static MIRROR: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();

pub(crate) async fn mirror(
    handle: &WorkspaceHandle,
    agent: PathBuf,
    project_id: ProjectId,
) -> Result<(PathBuf, Vec<String>, Vec<String>)> {
    let resolved = catalog(handle, Some(project_id)).await?;
    let runtime = handle.runtime()?;
    let turn = Arc::clone(MIRROR.get_or_init(|| Arc::new(tokio::sync::Mutex::new(()))))
        .lock_owned()
        .await;
    runtime
        .spawn_blocking(move || {
            let _turn = turn;
            let names = resolved.skills.keys().cloned().collect();
            let errors = resolved.errors.clone();
            let catalogs = agent.join("catalogs");
            std::fs::create_dir_all(&catalogs)?;
            let temp = catalogs.join(format!(
                ".tmp-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            let result = (|| -> Result<PathBuf> {
                write(&temp.join("skills"), &resolved)?;
                let plugin = temp.join(".claude-plugin");
                std::fs::create_dir_all(&plugin)?;
                std::fs::write(plugin.join("plugin.json"), "{\"name\": \"kagan\"}\n")?;
                let hash = hash_tree(&temp.join("skills"))?;
                let stable = catalogs.join(hash);
                if stable.is_dir() {
                    std::fs::remove_dir_all(&temp)?;
                } else {
                    std::fs::rename(&temp, &stable)?;
                }
                Ok(stable.join("skills"))
            })();
            if result.is_err() {
                // The failure below is the one to report; the temp folder is only tidied.
                let _ = std::fs::remove_dir_all(&temp);
            }
            let root = result?;
            Ok((root, names, errors))
        })
        .await
}

fn page_event(op: &SkillOp) -> Option<WorkspaceEvent> {
    match op {
        SkillOp::Open => Some(WorkspaceEvent::Skills),
        SkillOp::Start => Some(WorkspaceEvent::NewSkill),
        _ => None,
    }
}

pub(crate) async fn run(handle: &WorkspaceHandle, op: SkillOp) -> Result<OpResult> {
    if let Some(event) = page_event(&op) {
        handle.update(|_, cx| cx.emit(event))?;
        return Ok(OpResult::Done);
    }
    let project_id = match &op {
        SkillOp::Open | SkillOp::Start => None,
        SkillOp::List { project_id }
        | SkillOp::Show { project_id, .. }
        | SkillOp::Files { project_id, .. }
        | SkillOp::New { project_id, .. }
        | SkillOp::Add { project_id, .. }
        | SkillOp::Update { project_id, .. }
        | SkillOp::Remove { project_id, .. } => project_id.clone(),
    };
    let mut catalog = catalog(handle, project_id.clone()).await?;
    let runtime = handle.runtime()?;
    match op {
        SkillOp::Open | SkillOp::Start => Ok(OpResult::Done),
        SkillOp::List { .. } => Ok(OpResult::Skills {
            skills: catalog
                .skills
                .into_values()
                .map(|loaded| loaded.skill)
                .collect(),
            errors: catalog.errors,
        }),
        SkillOp::Show { name, .. } => {
            let loaded = catalog.get(&name)?;
            let files = loaded.paths();
            Ok(OpResult::Skill {
                skill: loaded.skill,
                body: loaded.body,
                files,
                text: loaded.text,
            })
        }
        SkillOp::Files { name, .. } => Ok(OpResult::Files(catalog.get(&name)?.paths())),
        SkillOp::New {
            name,
            project,
            template,
            ..
        } => {
            if !valid_name(&name) || reserved(&name) {
                return Err(OpError::Invalid(
                    "skill name must be lowercase and hyphenated, and must not start with kg-"
                        .into(),
                ));
            }
            let folder = destination(handle, project, project_id.as_ref())?;
            create(folder, name, template, &runtime).await
        }
        SkillOp::Add { path, project, .. } => {
            let folder = destination(handle, project, project_id.as_ref())?;
            add(folder, path, &runtime).await
        }
        SkillOp::Update {
            name,
            text,
            expected,
            ..
        } => {
            let loaded = catalog.get(&name)?;
            update(loaded, &name, text, expected, &runtime).await
        }
        SkillOp::Remove { name, .. } => remove(catalog.get(&name)?, &runtime).await,
    }
}

async fn create(
    folder: PathBuf,
    name: String,
    template: kg_domain::SkillTemplate,
    runtime: &Runtime,
) -> Result<OpResult> {
    runtime
        .spawn_blocking(move || {
            let root = folder.join(&name);
            std::fs::create_dir_all(&folder)?;
            std::fs::create_dir(&root)?;
            let file = root.join("SKILL.md");
            std::fs::write(&file, template::text(&name, template))?;
            Ok(OpResult::Files(vec![file]))
        })
        .await
}

async fn add(folder: PathBuf, path: PathBuf, runtime: &Runtime) -> Result<OpResult> {
    runtime
        .spawn_blocking(move || {
            let loaded = read(&path, SkillSource::User)?;
            if reserved(&loaded.skill.name) {
                return Err(OpError::Invalid(
                    "a skill name must not start with kg-".into(),
                ));
            }
            let target = folder.join(&loaded.skill.name);
            std::fs::create_dir_all(&folder)?;
            std::fs::create_dir(&target)?;
            for file in loaded.files {
                let destination = target.join(&file);
                if let Some(parent) = destination.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(path.join(file), destination)?;
            }
            Ok(OpResult::Done)
        })
        .await
}

async fn update(
    loaded: Loaded,
    name: &str,
    text: String,
    expected: Option<String>,
    runtime: &Runtime,
) -> Result<OpResult> {
    let source = loaded.skill.source;
    if !matches!(source, SkillSource::User | SkillSource::Project) {
        return Err(OpError::Invalid(
            "only user and project skills can be edited".into(),
        ));
    }
    let path = loaded
        .skill
        .path
        .ok_or_else(|| OpError::Invalid("skill file is missing".into()))?;
    parse_skill(name, &text, source, None)?;
    runtime
        .spawn_blocking(move || {
            if let Some(expected) = expected
                && std::fs::read_to_string(&path)? != expected
            {
                return Err(OpError::Invalid(
                    "SKILL.md changed since you opened it".into(),
                ));
            }
            std::fs::write(path, text)?;
            Ok(OpResult::Done)
        })
        .await
}

async fn remove(loaded: Loaded, runtime: &Runtime) -> Result<OpResult> {
    if !matches!(
        loaded.skill.source,
        SkillSource::User | SkillSource::Project
    ) {
        return Err(OpError::Invalid(
            "only user and project skills can be removed".into(),
        ));
    }
    let path = loaded
        .skill
        .path
        .and_then(|path| path.parent().map(Path::to_owned))
        .ok_or_else(|| OpError::Invalid("skill folder is missing".into()))?;
    runtime
        .spawn_blocking(move || {
            std::fs::remove_dir_all(path)?;
            Ok(OpResult::Done)
        })
        .await
}

fn destination(handle: &WorkspaceHandle, project: bool, id: Option<&ProjectId>) -> Result<PathBuf> {
    handle.update(|workspace, _| {
        if project {
            let id = id.ok_or_else(|| {
                OpError::Invalid("--project needs KG_PROJECT_ID or --project-id".into())
            })?;
            let project = workspace
                .projects
                .get(id)
                .ok_or_else(|| missing("project", id))?;
            Ok(project.record.path.join(".kagan/skills"))
        } else {
            Ok(workspace.data_dir.join("skills"))
        }
    })?
}

pub(crate) async fn tools(handle: &WorkspaceHandle, id: &ThreadId) -> Result<OpResult> {
    let (project_id, provider, link, instruct) = handle.read_thread(id, |thread| {
        (
            thread.record.project_id.clone(),
            thread.record.provider.clone(),
            thread.record.link,
            thread.instruct.clone(),
        )
    })?;
    let catalog = catalog(handle, Some(project_id.clone())).await?;
    let instructions = crate::instructions::for_thread(handle, &project_id).await?;
    let note = crate::thread::note_with(&id.0, &instructions, instruct.as_deref().unwrap_or(""));
    let note_in_session = handle.update(|workspace, _| {
        workspace
            .runs
            .get(id)
            .and_then(|run| run.acp.as_ref())
            .is_some_and(|acp| acp.note)
    })?;
    let result = handle
        .forward(crate::PluginRequest::Tools {
            thread_id: id.clone(),
        })
        .await?;
    let OpResult::Tools {
        instructions,
        mut tools,
    } = result
    else {
        return Err(OpError::Failed("plugin host returned no tools".into()));
    };
    tools.retain(|tool| tool.name != SKILL_LOAD);
    tools.push(skill_load_tool(&catalog));
    let note = crate::thread::agent::note_in_mcp(&provider, link, note_in_session).then_some(note);
    // The skills come first, because an agent cuts a long instructions text at its end.
    let parts = [
        catalog.prompt(),
        note.unwrap_or_default(),
        instructions.unwrap_or_default(),
    ];
    Ok(OpResult::Tools {
        instructions: Some(
            parts
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
        ),
        tools,
    })
}

pub(crate) fn skill_load_tool(catalog: &Catalog) -> kg_domain::AgentTool {
    let mut name = serde_json::json!({ "type": "string" });
    if !catalog.skills.is_empty() {
        name["enum"] = serde_json::json!(catalog.skills.keys().collect::<Vec<_>>());
    }
    kg_domain::AgentTool {
        name: SKILL_LOAD.into(),
        description: "Load a kagan skill's full instructions and exact kg CLI commands. Call this BEFORE running unfamiliar kg commands or substituting built-in tools.".into(),
        input_schema: serde_json::json!({ "type": "object", "properties": { "name": name }, "required": ["name"], "additionalProperties": false }),
    }
}

pub(crate) async fn load(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    input: &serde_json::Value,
) -> Result<OpResult> {
    let name = input
        .get("name")
        .and_then(serde_json::Value::as_str)
        .filter(|_| input.as_object().is_some_and(|fields| fields.len() == 1))
        .ok_or_else(|| OpError::Invalid("skill_load needs only a string name".into()))?;
    let project_id = handle.read_thread(id, |thread| thread.record.project_id.clone())?;
    let result = run(
        handle,
        SkillOp::Show {
            name: name.into(),
            project_id: Some(project_id),
        },
    )
    .await?;
    Ok(OpResult::ToolReply {
        text: serde_json::to_string(&result)?,
        is_error: false,
    })
}

#[cfg(test)]
#[path = "frontmatter_tests.rs"]
mod frontmatter_tests;

/// Parses a `SKILL.md` with YAML frontmatter into its record and body.
///
/// # Errors
/// When frontmatter is missing, invalid, or names a different folder.
pub fn parse_skill(
    name: &str,
    text: &str,
    source: SkillSource,
    path: Option<PathBuf>,
) -> std::result::Result<(Skill, String), OpError> {
    #[derive(serde::Deserialize)]
    struct Header {
        name: String,
        description: String,
        #[serde(default, rename = "disable-model-invocation")]
        disable_model_invocation: bool,
        #[serde(default, rename = "argument-hint")]
        argument_hint: Option<String>,
    }
    let text = text.replace("\r\n", "\n");
    let (yaml, body) = text
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
        .ok_or_else(|| OpError::Invalid("SKILL.md needs YAML frontmatter".into()))?;
    let value = frontmatter::parse(yaml).map_err(|error| OpError::Invalid(error.to_string()))?;
    let header: Header =
        serde_json::from_value(value).map_err(|error| OpError::Invalid(error.to_string()))?;
    let valid = !name.is_empty()
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        });
    if header.name != name
        || !valid
        || header.description.trim().is_empty()
        || header.description.chars().any(kg_domain::unsafe_char)
    {
        return Err(OpError::Invalid("skill name must match its lowercase hyphenated folder; description must be one nonempty line".into()));
    }
    let hint = header
        .argument_hint
        .map(|hint| hint.trim().to_owned())
        .filter(|hint| !hint.is_empty());
    if hint
        .as_ref()
        .is_some_and(|hint| hint.chars().any(kg_domain::unsafe_char))
    {
        return Err(OpError::Invalid("argument-hint must be one line".into()));
    }
    Ok((
        Skill {
            name: header.name,
            description: header.description,
            disable_model_invocation: header.disable_model_invocation,
            hint,
            source,
            path,
        },
        body.trim().to_owned(),
    ))
}

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test"))]
#[must_use]
pub fn bundled_skills() -> &'static [(&'static str, &'static [(&'static str, &'static str)])] {
    BUNDLED
}
