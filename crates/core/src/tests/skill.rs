use super::{Fixture, op};
use crate::PluginRequest;
use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::{Op, OpError, OpResult, PluginCommand, PluginId, Skill, SkillOp};
use std::path::Path;

#[cfg(unix)]
use super::install_plugin;

fn write_skill(root: &Path, name: &str) {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: A test skill.\n---\n\nDo it.\n"),
    )
    .unwrap();
}

async fn listed(fixture: &Fixture, cx: &mut TestAppContext) -> Vec<Skill> {
    let OpResult::Skills { skills, .. } = op(
        Op::Skill(SkillOp::List {
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("skills")
    };
    skills
}

#[kg_test]
async fn a_bundled_skill_lists_files_that_exist_on_disk(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Files(files) = op(
        Op::Skill(SkillOp::Files {
            name: "kg-cli".into(),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("files")
    };
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].ends_with("SKILL.md"), "{files:?}");
    assert_eq!(
        std::fs::read_to_string(&files[0]).unwrap(),
        include_str!("../../skills/kg-cli/SKILL.md")
    );
}

#[kg_test]
async fn plugin_commands_become_a_generated_skill(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    assert!(
        listed(&fixture, cx)
            .await
            .iter()
            .all(|skill| skill.name != "kg-plugin-commands")
    );
    fixture.workspace.update(cx, |workspace, _| {
        workspace.plugins = Some(std::sync::Arc::new(|request: PluginRequest| {
            let result = match request {
                PluginRequest::Commands => OpResult::PluginCommands(vec![PluginCommand {
                    plugin: PluginId("dev.test.probe".into()),
                    group: "probe".into(),
                    command: "hang".into(),
                    usage: Some("hang <seconds>".into()),
                }]),
                _ => OpResult::Warnings(Vec::new()),
            };
            let ready: std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<OpResult, OpError>> + Send>,
            > = Box::pin(std::future::ready(Ok(result)));
            ready
        }));
    });
    let OpResult::Skill { body, .. } = op(
        Op::Skill(SkillOp::Show {
            name: "kg-plugin-commands".into(),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("skill")
    };
    assert!(
        body.contains("- `kg probe hang <seconds>`, from dev.test.probe"),
        "{body}"
    );
}

#[kg_test]
async fn a_split_skill_lists_the_reference_files_it_names(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Files(files) = op(
        Op::Skill(SkillOp::Files {
            name: "kg-plugin-authoring".into(),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("files")
    };
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("references/manifest.md")),
        "{files:?}"
    );
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("references/design-and-prototype.md")),
        "{files:?}"
    );
    assert!(files.iter().all(|file| file.exists()), "{files:?}");
}

#[kg_test]
async fn skills_outside_the_four_sources_are_not_read(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let outside = tempfile::tempdir().unwrap();
    write_skill(&outside.path().join("skills"), "outside-skill");
    // The project folder is a thread folder; another app's folder in it is not a source.
    write_skill(
        &fixture.dir.path().join(".elsewhere/skills"),
        "folder-skill",
    );
    let skills = listed(&fixture, cx).await;
    for name in ["outside-skill", "folder-skill"] {
        assert!(skills.iter().all(|skill| skill.name != name), "{skills:?}");
        let text = format!("---\nname: {name}\ndescription: Edited.\n---\n\nNew body.\n");
        assert!(matches!(
            update(&fixture, name, &text, cx).await,
            Err(OpError::NotFound(_))
        ));
    }
    assert!(
        fixture
            .dir
            .path()
            .join(".elsewhere/skills/folder-skill/SKILL.md")
            .exists()
    );
}

async fn update(
    fixture: &Fixture,
    name: &str,
    text: &str,
    cx: &mut TestAppContext,
) -> Result<OpResult, OpError> {
    op(
        Op::Skill(SkillOp::Update {
            name: name.into(),
            text: text.into(),
            expected: None,
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
}

#[kg_test]
async fn update_replaces_a_user_skill_text(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    write_skill(&fixture.dir.path().join("skills"), "mine");
    let text = "---\nname: mine\ndescription: Edited.\n---\n\nNew body.\n";
    assert!(matches!(
        update(&fixture, "mine", text, cx).await,
        Ok(OpResult::Done)
    ));
    let written = std::fs::read_to_string(fixture.dir.path().join("skills/mine/SKILL.md")).unwrap();
    assert_eq!(written, text);
}

#[kg_test]
#[cfg(unix)]
async fn update_refuses_a_plugin_skill(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    install_plugin(fixture.dir.path(), true);
    let text = "---\nname: demo\ndescription: Edited.\n---\n\nNew body.\n";
    assert!(matches!(
        update(&fixture, "demo", text, cx).await,
        Err(OpError::Invalid(_))
    ));
    let written =
        std::fs::read_to_string(fixture.dir.path().join("demo-plugin/skills/demo/SKILL.md"))
            .unwrap();
    assert!(written.contains("A demo skill."), "{written}");
}

#[cfg(unix)]
#[kg_test]
async fn remove_refuses_a_plugin_skill(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    install_plugin(fixture.dir.path(), true);
    let removed = op(
        Op::Skill(SkillOp::Remove {
            name: "demo".into(),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await;
    assert!(matches!(removed, Err(OpError::Invalid(_))));
    assert!(
        fixture
            .dir
            .path()
            .join("demo-plugin/skills/demo/SKILL.md")
            .exists()
    );
}

#[kg_test]
async fn update_refuses_a_file_changed_since_it_was_read(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    write_skill(&fixture.dir.path().join("skills"), "mine");
    let path = fixture.dir.path().join("skills/mine/SKILL.md");
    let before = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, before.replace("A test skill.", "Changed elsewhere.")).unwrap();
    let text = "---\nname: mine\ndescription: Edited.\n---\n\nNew body.\n";
    let refused = op(
        Op::Skill(SkillOp::Update {
            name: "mine".into(),
            text: text.into(),
            expected: Some(before),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await;
    assert!(matches!(refused, Err(OpError::Invalid(_))));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Changed elsewhere.")
    );
    let current = std::fs::read_to_string(&path).unwrap();
    let saved = op(
        Op::Skill(SkillOp::Update {
            name: "mine".into(),
            text: text.into(),
            expected: Some(current),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await;
    assert!(matches!(saved, Ok(OpResult::Done)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[cfg(unix)]
fn link_skill(fixture: &Fixture) -> std::path::PathBuf {
    write_skill(&fixture.dir.path().join("elsewhere"), "mine");
    std::fs::create_dir_all(fixture.dir.path().join("skills")).unwrap();
    let link = fixture.dir.path().join("skills/mine");
    std::os::unix::fs::symlink(fixture.dir.path().join("elsewhere/mine"), &link).unwrap();
    link
}

#[cfg(unix)]
#[kg_test]
async fn a_linked_skill_folder_is_not_listed_or_touched(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let link = link_skill(&fixture);
    assert!(
        listed(&fixture, cx)
            .await
            .iter()
            .all(|skill| skill.name != "mine")
    );
    let text = "---\nname: mine\ndescription: Edited.\n---\n\nNew body.\n";
    assert!(matches!(
        update(&fixture, "mine", text, cx).await,
        Err(OpError::NotFound(_))
    ));
    let removed = op(
        Op::Skill(SkillOp::Remove {
            name: "mine".into(),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await;
    assert!(matches!(removed, Err(OpError::NotFound(_))));
    assert!(std::fs::symlink_metadata(&link).is_ok());
    assert!(
        std::fs::read_to_string(fixture.dir.path().join("elsewhere/mine/SKILL.md"))
            .unwrap()
            .contains("A test skill.")
    );
}

#[kg_test]
async fn update_refuses_text_with_another_name(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    write_skill(&fixture.dir.path().join("skills"), "mine");
    let text = "---\nname: kg-stolen\ndescription: Edited.\n---\n\nNew body.\n";
    assert!(matches!(
        update(&fixture, "mine", text, cx).await,
        Err(OpError::Invalid(_))
    ));
    assert!(
        std::fs::read_to_string(fixture.dir.path().join("skills/mine/SKILL.md"))
            .unwrap()
            .contains("name: mine")
    );
}

#[kg_test]
async fn open_asks_the_window_for_the_skills_page(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let _asks = {
        let asked = asked.clone();
        fixture.workspace.handle().subscribe(move |event| {
            if matches!(event, crate::WorkspaceEvent::Skills) {
                asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
    };
    assert!(matches!(
        op(Op::Skill(SkillOp::Open), cx).await,
        Ok(OpResult::Done)
    ));
    cx.run_until_parked();
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[kg_test]
async fn a_new_skill_starts_from_the_template_it_names(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Skill(SkillOp::New {
            name: "review-changes".into(),
            project: true,
            template: kg_domain::SkillTemplate::ReviewPr,
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Skill {
        skill, body, text, ..
    } = op(
        Op::Skill(SkillOp::Show {
            name: "review-changes".into(),
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap()
    else {
        panic!("skill")
    };
    assert!(
        skill.description.starts_with("Review a pull request"),
        "{skill:?}"
    );
    assert!(body.contains("gh pr diff"), "{body}");
    let path = skill.path.expect("a user skill has a file path");
    assert_eq!(text, std::fs::read_to_string(path).unwrap());
}
