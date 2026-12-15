#[cfg(unix)]
use super::fake_program;
use super::{Fixture, op};
use gpui_kit::TestAppContext;
#[cfg(unix)]
use kg_domain::ProjectOp;
use kg_domain::{Op, OpError, OpResult, Program, ProgramOp, ProgramSource};

const CAREFUL: &str = "claude --model claude-opus-5-5 --effort high";

fn save(name: &str, line: &str) -> Op {
    Op::Program(ProgramOp::Save {
        name: name.into(),
        line: line.into(),
        acp: false,
        icon: None,
    })
}

async fn saved_list(cx: &mut TestAppContext) -> Vec<Program> {
    let OpResult::Programs(list) = op(Op::Program(ProgramOp::Discover { project_id: None }), cx)
        .await
        .unwrap()
    else {
        panic!("programs");
    };
    list.programs
        .into_iter()
        .filter(|program| program.source == ProgramSource::Saved)
        .collect()
}

#[gpui_kit::test]
async fn a_saved_program_is_listed_by_name_with_its_whole_line(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("Claude, careful", CAREFUL), cx).await.unwrap();
    let saved = saved_list(cx).await;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].label, "Claude, careful");
    assert_eq!(saved[0].command, CAREFUL);
    assert!(!saved[0].pinned);
}

#[gpui_kit::test]
async fn saving_a_taken_name_takes_the_new_line_and_keeps_the_pin(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("Careful", CAREFUL), cx).await.unwrap();
    op(
        Op::Program(ProgramOp::Pin {
            name: "Careful".into(),
            pinned: true,
        }),
        cx,
    )
    .await
    .unwrap();
    op(save("careful", "codex --full-auto"), cx).await.unwrap();
    let saved = saved_list(cx).await;
    assert_eq!(saved.len(), 1, "a name is saved once, whatever its case");
    assert_eq!(saved[0].command, "codex --full-auto");
    assert!(saved[0].pinned);
}

#[gpui_kit::test]
async fn pinned_programs_are_listed_first_and_rename_keeps_the_line(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("Zulu", "codex"), cx).await.unwrap();
    op(save("Alpha", CAREFUL), cx).await.unwrap();
    op(
        Op::Program(ProgramOp::Pin {
            name: "Zulu".into(),
            pinned: true,
        }),
        cx,
    )
    .await
    .unwrap();
    let names: Vec<_> = saved_list(cx)
        .await
        .into_iter()
        .map(|program| program.label)
        .collect();
    assert_eq!(names, ["Zulu", "Alpha"]);

    op(
        Op::Program(ProgramOp::Rename {
            name: "Alpha".into(),
            to: "Claude, careful".into(),
        }),
        cx,
    )
    .await
    .unwrap();
    let renamed = saved_list(cx).await;
    assert_eq!(renamed[1].label, "Claude, careful");
    assert_eq!(renamed[1].command, CAREFUL);
}

#[gpui_kit::test]
async fn a_rename_onto_another_saved_name_is_refused(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("Alpha", CAREFUL), cx).await.unwrap();
    op(save("Beta", "codex"), cx).await.unwrap();
    let taken = op(
        Op::Program(ProgramOp::Rename {
            name: "Alpha".into(),
            to: "beta".into(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(taken, OpError::Invalid(_)), "{taken}");
    let names: Vec<_> = saved_list(cx)
        .await
        .into_iter()
        .map(|program| program.label)
        .collect();
    assert_eq!(names, ["Alpha", "Beta"], "a refused rename changes nothing");
}

#[gpui_kit::test]
async fn remove_deletes_the_name_and_a_missing_name_is_not_found(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("Alpha", CAREFUL), cx).await.unwrap();
    let removal = cx.update(|cx| {
        crate::Workspace::dispatch(
            Op::Program(ProgramOp::Remove {
                name: "Alpha".into(),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    approve_removal(cx).await;
    removal.await.unwrap();
    assert!(saved_list(cx).await.is_empty());
    let missing = op(
        Op::Program(ProgramOp::Remove {
            name: "Alpha".into(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(missing, OpError::NotFound(_)), "{missing}");
}

async fn approve_removal(cx: &mut TestAppContext) {
    let approval = cx.read(|cx| {
        crate::Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .unwrap()
            .id
            .clone()
    });
    cx.update(|cx| crate::Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
}

#[gpui_kit::test]
async fn a_bad_name_or_line_is_refused_before_it_is_saved(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let blank = op(save("   ", CAREFUL), cx).await.unwrap_err();
    assert!(matches!(blank, OpError::Invalid(_)), "{blank}");
    let quote = op(save("Broken", "'claude"), cx).await.unwrap_err();
    assert!(matches!(quote, OpError::Invalid(_)), "{quote}");
    let long = "x".repeat(kg_domain::SAVED_NAME_MAX + 1);
    let too_long = op(save(&long, "codex"), cx).await.unwrap_err();
    assert!(matches!(too_long, OpError::Invalid(_)), "{too_long}");
    assert!(saved_list(cx).await.is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_project_can_default_to_a_saved_program(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let bin = fixture.dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    fake_program(&bin, "tool", "true");
    fake_program(&bin, "claude", "true");
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(&bin, std::path::Path::new("/bin/sh"));
    });
    op(save("Fast tool", "tool --fast"), cx).await.unwrap();
    op(
        Op::Project(ProjectOp::SetProgram {
            id: fixture.project.clone(),
            program: Some("tool --fast".into()),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Programs(list) = op(
        Op::Program(ProgramOp::Discover {
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("programs");
    };
    assert_eq!(list.default.as_deref(), Some("tool --fast"));
    let rows: Vec<_> = list
        .programs
        .iter()
        .filter(|program| program.command == "tool --fast")
        .collect();
    assert_eq!(rows.len(), 1, "the project's saved line is one row");
    assert_eq!(rows[0].label, "Fast tool");
    assert!(rows[0].installed());
}

#[gpui_kit::test]
async fn renaming_a_missing_name_is_not_found_even_when_the_new_name_is_taken(
    cx: &mut TestAppContext,
) {
    let _fixture = Fixture::new(cx).await;
    op(save("Beta", "codex"), cx).await.unwrap();
    let missing = op(
        Op::Program(ProgramOp::Rename {
            name: "Ghost".into(),
            to: "Beta".into(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(missing, OpError::NotFound(_)), "{missing}");
}

#[gpui_kit::test]
async fn a_saved_line_is_stored_trimmed(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("Padded", "  claude  "), cx).await.unwrap();
    let saved = saved_list(cx).await;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].command, "claude");
}

#[gpui_kit::test]
async fn a_rename_onto_a_taken_name_says_so(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(save("alpha", "/bin/echo a"), cx).await.unwrap();
    op(save("beta", "/bin/echo b"), cx).await.unwrap();
    let error = op(
        Op::Program(ProgramOp::Rename {
            name: "alpha".into(),
            to: "beta".into(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "a saved program named beta already exists"
    );
}

#[test]
fn an_icon_is_valid_only_as_a_small_safe_svg_file() {
    let dir = tempfile::tempdir().unwrap();
    let valid = dir.path().join("agent.svg");
    std::fs::write(&valid, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();
    assert!(crate::host::saved_program::validate_icon(&valid).is_ok());
    let (canonical, bytes) = crate::host::saved_program::read_validated_icon(&valid).unwrap();
    assert_eq!(canonical, dunce::canonicalize(&valid).unwrap());
    assert!(!bytes.is_empty());

    let prologue = dir.path().join("prologue.svg");
    std::fs::write(
        &prologue,
        "<?xml version=\"1.0\"?><!-- icon --><SVG><rect/></SVG>",
    )
    .unwrap();
    assert!(crate::host::saved_program::validate_icon(&prologue).is_ok());

    for (name, contents) in [
        ("script.svg", "<svg><script>alert(1)</script></svg>"),
        (
            "namespaced.svg",
            "<svg><evil:script xmlns:evil=\"x\">alert(1)</evil:script></svg>",
        ),
        ("foreign.svg", "<svg><foreignObject>x</foreignObject></svg>"),
        (
            "image.svg",
            "<svg><image href=\"https://example.com/x.png\"/></svg>",
        ),
        (
            "feimage.svg",
            "<svg><filter><feImage href=\"/x.png\"/></filter></svg>",
        ),
        ("handler.svg", "<svg onload=\"alert(1)\"></svg>"),
        ("handler-space.svg", "<svg onload =\"x\"></svg>"),
        (
            "handler-ns.svg",
            "<svg><g evil:onclick=\"x\" xmlns:evil=\"y\"/></svg>",
        ),
        ("js.svg", "<svg><a href=\"javascript:alert(1)\">x</a></svg>"),
        ("data.svg", "<svg><image href=\"data:text/html,x\"/></svg>"),
        (
            "external-use.svg",
            "<svg><use href=\"https://example.com/x.svg#y\"/></svg>",
        ),
        (
            "doctype.svg",
            "<!DOCTYPE svg [<!ENTITY x \"y\">]><svg>&x;</svg>",
        ),
        (
            "import.svg",
            "<svg><style>@import url(https://example.com/x.css);</style></svg>",
        ),
        (
            "import-comment.svg",
            "<svg><style>@im/**/port u/**/rl(https://example.com/x.css);</style></svg>",
        ),
        (
            "import-escape.svg",
            "<svg><style>@\\69mport u\\72l(https://example.com/x.css);</style></svg>",
        ),
        (
            "style-escape.svg",
            "<svg><rect style=\"fill: u\\72l(https://example.com/x.png)\"/></svg>",
        ),
        ("nosvg.svg", "<div></div>"),
        ("empty.svg", ""),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        assert!(
            crate::host::saved_program::validate_icon(&path).is_err(),
            "{name} is refused"
        );
    }
    let big = dir.path().join("big.svg");
    let mut svg = vec![b'<', b's', b'v', b'g', b'>'];
    svg.resize(kg_domain::SAVED_ICON_MAX_BYTES + 2, b'x');
    svg.extend_from_slice(b"</svg>");
    std::fs::write(&big, svg).unwrap();
    assert!(crate::host::saved_program::validate_icon(&big).is_err());

    let binary = dir.path().join("binary.svg");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert!(crate::host::saved_program::validate_icon(&binary).is_err());

    let text = dir.path().join("icon.txt");
    std::fs::write(&text, "<svg></svg>").unwrap();
    assert!(crate::host::saved_program::validate_icon(&text).is_err());
}

#[test]
fn an_icon_keeps_internal_references_and_refuses_bombs() {
    use std::fmt::Write as _;
    let dir = tempfile::tempdir().unwrap();
    for (name, contents) in [
        (
            "internal-use.svg",
            "<svg><defs><circle id=\"a\"/></defs><use href=\"#a\"/></svg>",
        ),
        (
            "fragment-fill.svg",
            "<svg><defs><linearGradient id=\"a\"/></defs><rect fill=\"url(#a)\"/></svg>",
        ),
        (
            "import-fragment.svg",
            "<svg><style>.a { fill: url(#a); }</style></svg>",
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        assert!(
            crate::host::saved_program::validate_icon(&path).is_ok(),
            "{name} is refused"
        );
    }
    let many = dir.path().join("many.svg");
    std::fs::write(&many, format!("<svg>{}</svg>", "<rect/>".repeat(6000))).unwrap();
    assert!(crate::host::saved_program::validate_icon(&many).is_err());
    let uses = dir.path().join("uses.svg");
    std::fs::write(
        &uses,
        format!(
            "<svg><circle id=\"a\"/>{}</svg>",
            "<use href=\"#a\"/>".repeat(201)
        ),
    )
    .unwrap();
    assert!(crate::host::saved_program::validate_icon(&uses).is_err());
    let mut chain = String::from("<svg><circle id=\"leaf\"/>");
    for index in 0..17 {
        let next = if index == 16 {
            "leaf".to_owned()
        } else {
            format!("u{}", index + 1)
        };
        let _ = write!(chain, "<use id=\"u{index}\" href=\"#{next}\"/>");
    }
    chain.push_str("</svg>");
    let deep = dir.path().join("deep.svg");
    std::fs::write(&deep, &chain).unwrap();
    assert!(crate::host::saved_program::validate_icon(&deep).is_err());

    let missing = dir.path().join("missing.svg");
    assert!(crate::host::saved_program::validate_icon(&missing).is_err());

    let folder = dir.path().join("folder.svg");
    std::fs::create_dir(&folder).unwrap();
    assert!(crate::host::saved_program::validate_icon(&folder).is_err());

    assert!(
        crate::host::saved_program::validate_icon(std::path::Path::new("relative.svg")).is_err()
    );
}

#[test]
fn an_icon_xml_parser_refuses_entities_malformed_documents_and_deep_nesting() {
    let dir = tempfile::tempdir().unwrap();
    let good = [
        (
            "entities.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"&quot;1&quot;\"/>&amp;</svg>",
        ),
        (
            "cdata.svg",
            "<svg><style><![CDATA[.a { fill: url(#a); }]]></style></svg>",
        ),
        (
            "misc.svg",
            "<?xml version=\"1.0\"?><!-- a --><svg><!-- b --><rect/></svg><!-- c -->",
        ),
        (
            "namespaced.svg",
            "<svg xmlns:svg=\"http://www.w3.org/2000/svg\"><svg:rect svg:fill=\"url(#a)\"/></svg>",
        ),
    ];
    for (name, contents) in good {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        assert!(
            crate::host::saved_program::validate_icon(&path).is_ok(),
            "{name} should be accepted"
        );
    }
    let many = format!("<svg>{}</svg>", "<g>".repeat(300)) + &"</g>".repeat(300);
    let bad = [
        ("mismatch.svg", "<svg><g></svg></g>".to_owned()),
        ("duplicate.svg", "<svg a=\"1\" a=\"2\"></svg>".to_owned()),
        (
            "duplicate-ns.svg",
            "<svg xmlns:a=\"u\" xmlns:b=\"u\" a:x=\"1\" b:x=\"2\"></svg>".to_owned(),
        ),
        ("unknown-prefix.svg", "<svg><evil:rect/></svg>".to_owned()),
        ("unclosed-comment.svg", "<svg><!-- x </svg>".to_owned()),
        ("unclosed-cdata.svg", "<svg><![CDATA[x</svg>".to_owned()),
        ("bad-comment.svg", "<svg><!-- a -- b --></svg>".to_owned()),
        ("bad-entity.svg", "<svg>&unknown;</svg>".to_owned()),
        ("bad-entity2.svg", "<svg a=\"&missing;\"/>".to_owned()),
        ("bad-tag.svg", "<svg><g/></svg><svg/>".to_owned()),
        ("bad-attr.svg", "<svg a=\"1\"b=\"2\"/>".to_owned()),
        ("doctype2.svg", "<!DOCTYPE svg><svg/>".to_owned()),
        ("entity2.svg", "<!ENTITY x \"y\"><svg/>".to_owned()),
        ("too-deep.svg", many),
        (
            "style-entity.svg",
            "<svg><style>&#x40;import url(https://x);</style></svg>".to_owned(),
        ),
        (
            "handler-entity.svg",
            "<svg><a href=\"&#106;avascript:alert(1)\"/></svg>".to_owned(),
        ),
        (
            "cdata-import.svg",
            "<svg><style><![CDATA[@import url(https://x);]]></style></svg>".to_owned(),
        ),
    ];
    for (name, contents) in bad {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        assert!(
            crate::host::saved_program::validate_icon(&path).is_err(),
            "{name} should be refused"
        );
    }
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_saved_acp_program_runs_over_acp_and_a_plain_unknown_line_does_not(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = super::acp::Agent::new(&["ses_saved"], &[]);
    let line = agent.program();
    let icon = fixture.dir.path().join("agent.svg");
    std::fs::write(&icon, "<svg></svg>").unwrap();
    op(
        Op::Program(ProgramOp::Save {
            name: "Agent".into(),
            line: line.clone(),
            acp: true,
            icon: Some(icon),
        }),
        cx,
    )
    .await
    .unwrap();
    let saved = saved_list(cx).await;
    assert_eq!(saved.len(), 1);
    assert!(saved[0].acp);
    assert!(saved[0].icon.is_some());

    let acp = Op::Thread(kg_domain::ThreadOp::Run(Box::new(kg_domain::Run {
        link: kg_domain::Link::Acp,
        project_id: fixture.project.clone(),
        program: line,
        title: None,
        environment: kg_domain::EnvironmentSpec::ProjectDefault,
        visibility: None,
        parent_thread_id: None,
        quiet: true,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    })));
    let started = op(acp, cx).await.unwrap();
    assert!(matches!(started, OpResult::Thread(_)));

    op(
        Op::Program(ProgramOp::Save {
            name: "Plain".into(),
            line: "kg-no-such-program-xyz".into(),
            acp: false,
            icon: None,
        }),
        cx,
    )
    .await
    .unwrap();
    let refused = op(
        Op::Thread(kg_domain::ThreadOp::Run(Box::new(kg_domain::Run {
            link: kg_domain::Link::Acp,
            project_id: fixture.project.clone(),
            program: "kg-no-such-program-xyz".into(),
            title: None,
            environment: kg_domain::EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: true,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }))),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(refused, OpError::Invalid(_)), "{refused}");
}
