use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, OpResult, ProjectId, Skill, SkillOp, SkillSource};

use crate::host::database::Result;
use crate::runtime::Runtime;
use crate::workspace::core::Workspace;
use crate::workspace::{clock::closed, clock::missing, core::WorkspaceEvent};

mod template;

const BUNDLED: &[(&str, &[(&str, &str)])] = &[
    (
        "kg-browser",
        &[("SKILL.md", include_str!("../../skills/kg-browser/SKILL.md"))],
    ),
    (
        "kg-cli",
        &[("SKILL.md", include_str!("../../skills/kg-cli/SKILL.md"))],
    ),
    (
        "kg-automations",
        &[(
            "SKILL.md",
            include_str!("../../skills/kg-automations/SKILL.md"),
        )],
    ),
    (
        "kg-customize",
        &[(
            "SKILL.md",
            include_str!("../../skills/kg-customize/SKILL.md"),
        )],
    ),
    (
        "kg-plugin-authoring",
        &[
            (
                "SKILL.md",
                include_str!("../../skills/kg-plugin-authoring/SKILL.md"),
            ),
            (
                "references/check.md",
                include_str!("../../skills/kg-plugin-authoring/references/check.md"),
            ),
            (
                "references/chat.md",
                include_str!("../../skills/kg-plugin-authoring/references/chat.md"),
            ),
            (
                "references/host-and-jobs.md",
                include_str!("../../skills/kg-plugin-authoring/references/host-and-jobs.md"),
            ),
            (
                "references/manifest.md",
                include_str!("../../skills/kg-plugin-authoring/references/manifest.md"),
            ),
            (
                "references/share.md",
                include_str!("../../skills/kg-plugin-authoring/references/share.md"),
            ),
            (
                "references/ui-controls.md",
                include_str!("../../skills/kg-plugin-authoring/references/ui-controls.md"),
            ),
        ],
    ),
    (
        "kg-skill-creator",
        &[(
            "SKILL.md",
            include_str!("../../skills/kg-skill-creator/SKILL.md"),
        )],
    ),
    (
        "kg-prototype",
        &[(
            "SKILL.md",
            include_str!("../../skills/kg-prototype/SKILL.md"),
        )],
    ),
    (
        "kg-threads",
        &[("SKILL.md", include_str!("../../skills/kg-threads/SKILL.md"))],
    ),
    (
        "kg-ui",
        &[("SKILL.md", include_str!("../../skills/kg-ui/SKILL.md"))],
    ),
];

mod catalog;
mod hash_tree;
mod plugin_commands;
pub use hash_tree::hash_tree;

use catalog::{Catalog, Loaded, materialize, read, shared, valid_name, write};

pub(crate) async fn catalog(
    this: &WeakEntity<Workspace>,
    project_id: Option<ProjectId>,
    cx: &mut AsyncApp,
) -> Result<Catalog> {
    let (data_dir, project, database) = this
        .update(cx, |workspace, cx| -> Result<_> {
            let project = project_id
                .as_ref()
                .map(|id| {
                    workspace
                        .projects
                        .get(id)
                        .map(|entity| entity.read(cx).record.path.clone())
                        .ok_or_else(|| missing("project", id))
                })
                .transpose()?;
            Ok((
                workspace.data_dir.clone(),
                project,
                workspace.database.clone(),
            ))
        })
        .map_err(closed)??;
    let active = crate::workspace::plugins::forward(
        this,
        crate::workspace::core::PluginRequest::SafeModeActive,
        cx,
    )
    .await?;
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
    let OpResult::PluginCommands(commands) = crate::workspace::plugins::forward(
        this,
        crate::workspace::core::PluginRequest::Commands,
        cx,
    )
    .await?
    else {
        return Err(OpError::Failed("plugin host returned no commands".into()));
    };
    let generated = plugin_commands::skill(&commands);
    let runtime = crate::workspace::clock::runtime(this, cx)?;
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

/// Skills named `kg-…` are kagan's own; a person's or a project's skill cannot take the name.
pub(crate) fn reserved(name: &str) -> bool {
    name.starts_with("kg-")
}

static MIRROR: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();

pub(crate) async fn mirror(
    this: &WeakEntity<Workspace>,
    agent: PathBuf,
    project_id: ProjectId,
    cx: &mut AsyncApp,
) -> Result<(PathBuf, Vec<String>, Vec<String>)> {
    let resolved = catalog(this, Some(project_id), cx).await?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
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

#[expect(
    clippy::too_many_lines,
    reason = "one arm per SkillOp variant; the router is a flat table"
)]
pub(crate) async fn run(
    this: &WeakEntity<Workspace>,
    op: SkillOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if let Some(event) = page_event(&op) {
        this.update(cx, |_, cx| cx.emit(event)).map_err(closed)?;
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
    let mut catalog = catalog(this, project_id.clone(), cx).await?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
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
            let root = destination(this, project, project_id.as_ref(), cx)?.join(&name);
            runtime
                .spawn_blocking(move || {
                    std::fs::create_dir_all(
                        root.parent()
                            .ok_or_else(|| OpError::Invalid("skill parent is missing".into()))?,
                    )?;
                    std::fs::create_dir(&root)?;
                    std::fs::write(root.join("SKILL.md"), template::text(&name, template))?;
                    Ok(OpResult::Files(vec![root.join("SKILL.md")]))
                })
                .await
        }
        SkillOp::Add { path, project, .. } => {
            let target = destination(this, project, project_id.as_ref(), cx)?;
            runtime
                .spawn_blocking(move || {
                    let loaded = read(&path, SkillSource::User)?;
                    if reserved(&loaded.skill.name) {
                        return Err(OpError::Invalid(
                            "a skill name must not start with kg-".into(),
                        ));
                    }
                    let target = target.join(&loaded.skill.name);
                    std::fs::create_dir_all(
                        target
                            .parent()
                            .ok_or_else(|| OpError::Invalid("skill parent is missing".into()))?,
                    )?;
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
    Skill::parse(name, &text, source, None)?;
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

fn destination(
    this: &WeakEntity<Workspace>,
    project: bool,
    id: Option<&ProjectId>,
    cx: &mut AsyncApp,
) -> Result<PathBuf> {
    this.update(cx, |workspace, cx| {
        if project {
            let id = id.ok_or_else(|| {
                OpError::Invalid("--project needs KG_PROJECT_ID or --project-id".into())
            })?;
            let project: &Entity<crate::workspace::entity::Project> = workspace
                .projects
                .get(id)
                .ok_or_else(|| missing("project", id))?;
            Ok(project.read(cx).record.path.join(".kagan/skills"))
        } else {
            Ok(workspace.data_dir.join("skills"))
        }
    })
    .map_err(closed)?
}

pub(crate) async fn tools(
    this: &WeakEntity<Workspace>,
    thread: &Entity<crate::workspace::entity::Thread>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let (id, project_id, provider, link) = thread.read_with(cx, |thread, _| {
        (
            thread.record.id.clone(),
            thread.record.project_id.clone(),
            thread.record.provider.clone(),
            thread.record.link,
        )
    });
    let catalog = catalog(this, Some(project_id.clone()), cx).await?;
    let instruct = thread.read_with(cx, |thread, _| thread.instruct.clone());
    let instructions = crate::instructions::for_thread(this, &project_id, cx).await?;
    let note =
        crate::thread::agent::note_with(&id.0, &instructions, instruct.as_deref().unwrap_or(""));
    let note_in_session = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(&id)
                .and_then(|run| run.acp.as_ref())
                .is_some_and(|acp| acp.note)
        })
        .map_err(closed)?;
    let result = crate::workspace::plugins::forward(
        this,
        crate::workspace::core::PluginRequest::Tools { thread_id: id },
        cx,
    )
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
    this: &WeakEntity<Workspace>,
    thread: &Entity<crate::workspace::entity::Thread>,
    input: &serde_json::Value,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let name = input
        .get("name")
        .and_then(serde_json::Value::as_str)
        .filter(|_| input.as_object().is_some_and(|fields| fields.len() == 1))
        .ok_or_else(|| OpError::Invalid("skill_load needs only a string name".into()))?;
    let project_id = thread.read_with(cx, |thread, _| thread.record.project_id.clone());
    let result = run(
        this,
        SkillOp::Show {
            name: name.into(),
            project_id: Some(project_id),
        },
        cx,
    )
    .await?;
    Ok(OpResult::ToolReply {
        text: serde_json::to_string(&result)?,
        is_error: false,
    })
}

#[cfg(test)]
mod tests;
