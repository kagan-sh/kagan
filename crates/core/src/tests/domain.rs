use kg_domain::{
    ANNOTATION_BODY_MAX, AnnotationKind, Attachment, DiffOp, DiffScope, DiffSide, EnvironmentSpec,
    InstructionsOp, Op, OpResult, PluginId, ThreadId, ThreadOp, Timestamp,
};
use serde_json::{Value, json};

fn round_trip<T>(value: &T, wire: &Value)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(&serde_json::to_value(value).unwrap(), wire);
    assert_eq!(&serde_json::from_value::<T>(wire.clone()).unwrap(), value);
}

// Every `type` tag an old log may hold.

fn run_request(link: kg_domain::Link, program: &str) -> kg_domain::Run {
    kg_domain::Run {
        link,
        project_id: kg_domain::ProjectId("project".into()),
        program: program.into(),
        title: None,
        environment: EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        },
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    }
}

fn automation_add(project_id: kg_domain::ProjectId, name: &str, body: &str) -> Op {
    Op::Automation(kg_domain::AutomationOp::Add {
        name: name.into(),
        body: body.into(),
        project_id,
        program: "claude".into(),
        link: kg_domain::Link::Terminal,
        time: kg_domain::TimeFlags {
            every: Some(5),
            ..kg_domain::TimeFlags::default()
        },
        environment: kg_domain::EnvironmentSpec::ProjectDefault,
        options: Vec::new(),
    })
}

fn default_off_macos_keys(mut check: impl FnMut(&str, kg_domain::KeyPlatform, &str, &str)) {
    use crate::{FIXED_KEYS, SHORTCUTS, default_chord};
    use kg_domain::KeyPlatform;
    for platform in [KeyPlatform::Windows, KeyPlatform::Linux] {
        let built_in = SHORTCUTS
            .iter()
            .filter_map(|shortcut| Some((shortcut.name, default_chord(shortcut.name, platform)?)));
        let fixed = FIXED_KEYS
            .iter()
            .map(|key| (key.name, key.chord(platform).to_owned()));
        for (name, chord) in built_in.chain(fixed) {
            for key in chord.split_whitespace() {
                check(name, platform, &chord, key);
            }
        }
    }
}

#[test]
fn a_theme_without_a_look_keeps_the_default_density_and_type() {
    let file = crate::ThemeFile::parse(theme_file("").as_bytes()).unwrap();
    let look = file.look;
    assert_eq!(look, crate::Look::default());
    assert_eq!(
        [
            look.type_sizes.caption,
            look.type_sizes.body,
            look.type_sizes.title,
            look.type_sizes.display,
            look.type_sizes.mono,
        ],
        [11, 13, 15, 28, 12]
    );
    assert_eq!(look.radius.radius, 8);
    assert_eq!(
        [
            look.space.xs,
            look.space.sm,
            look.space.md,
            look.space.lg,
            look.space.xl,
            look.space.xxl,
        ],
        [4, 8, 12, 16, 24, 32]
    );
    assert_eq!((look.row, look.control), (28, 24));
}

#[test]
fn a_theme_can_set_its_own_density_and_type() {
    let look = r#","look":{
        "space":{"xs":2,"sm":6,"md":10,"lg":14,"xl":20,"xxl":28},
        "radius":{"radius":2},
        "type":{"caption":10,"body":12,"title":14,"display":24,"mono":11},
        "row":24,"control":20
    }"#;
    let file = crate::ThemeFile::parse(theme_file(look).as_bytes()).unwrap();
    assert_eq!(
        [
            file.look.type_sizes.caption,
            file.look.type_sizes.body,
            file.look.type_sizes.title,
            file.look.type_sizes.display,
            file.look.type_sizes.mono,
        ],
        [10, 12, 14, 24, 11]
    );
    assert_eq!(file.look.radius.radius, 2);
    assert_eq!(file.look.space.sm, 6);
    assert_eq!((file.look.row, file.look.control), (24, 20));
    assert_eq!(
        serde_json::to_value(&file).unwrap()["look"]["type"]["body"],
        12
    );
}

#[test]
fn a_partial_look_keeps_every_other_default() {
    let file = crate::ThemeFile::parse(theme_file(r#","look":{"row":24}"#).as_bytes()).unwrap();
    let look = file.look;
    assert_eq!(look.row, 24);
    assert_eq!(look.control, crate::Look::default().control);
    assert_eq!(look.space, crate::Space::default());
    assert_eq!(look.radius, kg_domain::Radius::default());
    assert_eq!(look.type_sizes, kg_domain::TypeSizes::default());
    assert_eq!(serde_json::to_value(&file).unwrap()["look"]["row"], 24);
}

#[test]
fn an_unknown_field_inside_a_look_group_is_refused() {
    for field in [
        r#""space":{"tiny":2}"#,
        r#""radius":{"xl":8}"#,
        r#""type":{"link":12}"#,
    ] {
        let error =
            crate::ThemeFile::parse(theme_file(&format!(r#","look":{{{field}}}"#)).as_bytes())
                .unwrap_err()
                .to_string();
        assert!(error.contains("unknown field"), "{field}: {error}");
    }
}

#[test]
fn a_look_value_that_is_not_a_whole_number_is_refused() {
    for (group, value) in [("row", "24.5"), ("row", "-1"), ("type", r#"{"body":null}"#)] {
        let look = format!(r#","look":{{"{group}":{value}}}"#);
        let error = crate::ThemeFile::parse(theme_file(&look).as_bytes())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("invalid type") || error.contains("invalid value"),
            "{value}: {error}"
        );
    }
}

#[test]
fn a_look_value_outside_its_range_is_refused_with_its_field() {
    for (look, field, min, max) in [
        (r#","look":{"row":0}"#, "look.row", 16, 64),
        (r#","look":{"control":65535}"#, "look.control", 16, 64),
        (r#","look":{"type":{"body":7}}"#, "look.type.body", 8, 48),
        (r#","look":{"type":{"title":49}}"#, "look.type.title", 8, 48),
        (r#","look":{"space":{"xs":65}}"#, "look.space.xs", 0, 64),
        (
            r#","look":{"radius":{"radius":33}}"#,
            "look.radius.radius",
            0,
            32,
        ),
    ] {
        let error = crate::ThemeFile::parse(theme_file(look).as_bytes())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(field)
                && error.contains(&min.to_string())
                && error.contains(&max.to_string()),
            "{look}: {error}"
        );
    }
    for look in [
        r#","look":{"row":16}"#,
        r#","look":{"control":64}"#,
        r#","look":{"space":{"xs":0}}"#,
        r#","look":{"radius":{"radius":32}}"#,
        r#","look":{"type":{"body":8}}"#,
        r#","look":{"type":{"title":48}}"#,
    ] {
        assert!(
            crate::ThemeFile::parse(theme_file(look).as_bytes()).is_ok(),
            "{look} is on the edge of its range"
        );
    }
}

#[test]
fn a_look_field_this_version_does_not_know_is_refused() {
    let error = crate::ThemeFile::parse(theme_file(r#","look":{"shadow":4}"#).as_bytes())
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown field"), "{error}");
}

#[test]
fn selection_defaults_to_the_accent_and_input_to_the_line_color() {
    let file = crate::ThemeFile::parse(theme_file("").as_bytes()).unwrap();
    assert_eq!(file.light.selection(), file.light.accent);
    assert_eq!(file.light.input(), file.light.line);
    assert_eq!(file.light.selection, None);
    assert_eq!(file.light.input, None);

    let palette = r##"{
        "bg": "#ffffff", "surface": "#eeeeee", "raised": "#dddddd",
        "ink": "#111111", "muted": "#555555", "line": "#cccccc",
        "accent": "#aa0000", "primaryForeground": "#ffffff",
        "working": "#0000aa", "needs": "#aa8800", "failed": "#aa0000",
        "idle": "#777777", "selection": "#112233", "input": "#445566"
    }"##;
    let text = format!(r#"{{"name":"Test","light":{palette},"dark":{palette}}}"#);
    let file = crate::ThemeFile::parse(text.as_bytes()).unwrap();
    assert_eq!(file.light.selection(), crate::Color::new(0x11_2233));
    assert_eq!(file.light.input(), crate::Color::new(0x44_5566));
}

#[test]
fn a_theme_color_holds_only_rgb() {
    let color = crate::Color::new(0x1ff_ffff);
    assert_eq!(color.rgb(), 0xff_ffff);
    assert_eq!(color.hex(), "#ffffff");
}

fn theme_file(highlight: &str) -> String {
    let palette = r##"{
        "bg": "#ffffff", "surface": "#eeeeee", "raised": "#dddddd",
        "ink": "#111111", "muted": "#555555", "line": "#cccccc",
        "accent": "#aa0000", "primaryForeground": "#ffffff",
        "working": "#0000aa", "needs": "#aa8800", "failed": "#aa0000",
        "idle": "#777777"
    }"##;
    format!(r#"{{"name":"Test","light":{palette},"dark":{palette}{highlight}}}"#)
}

#[test]
fn a_theme_can_carry_syntax_colors_per_mode() {
    let light = r##"{"name":"Light ink","appearance":"light","style":{
        "syntax":{"keyword":{"color":"#112233"},"comment":{"color":"#445566","font_style":"italic","font_weight":700}},
        "editor.background":"#ffffff","warning":"#aa8800"}}"##;
    let dark = r##"{"name":"Dark ink","style":{"syntax":{"keyword":{"color":"#aabbcc"}}}}"##;
    let text = theme_file(&format!(
        r#","highlight":{{"light":{light},"dark":{dark}}}"#
    ));
    let file = crate::ThemeFile::parse(text.as_bytes()).unwrap();
    let highlight = file.highlight.as_ref().unwrap();
    assert_eq!(highlight.light.as_ref().unwrap()["name"], "Light ink");
    assert_eq!(highlight.dark.as_ref().unwrap()["name"], "Dark ink");
    assert_eq!(
        serde_json::to_value(&file).unwrap()["highlight"]["dark"]["name"],
        "Dark ink"
    );
}

#[test]
fn a_zed_theme_with_null_fields_parses() {
    let light = r##"{"name":"Zed one light","appearance":"light","style":{
        "syntax":{"attribute":{"color":"#74ade8","font_style":null,"font_weight":null},
                  "keyword":{"color":null}},
        "panel.focused_border":null,"editor.background":"#ffffff"}}"##;
    let text = theme_file(&format!(r#","highlight":{{"light":{light}}}"#));
    let file = crate::ThemeFile::parse(text.as_bytes()).unwrap();
    assert_eq!(
        file.highlight.as_ref().unwrap().light.as_ref().unwrap()["name"],
        "Zed one light"
    );
}

#[test]
fn a_bad_highlight_is_refused_with_its_field() {
    for (highlight, want) in [
        (
            r#","highlight":{"dark":7}"#,
            "highlight.dark must be an object",
        ),
        (
            r#","highlight":{"light":{"style":{"syntax":{}}}}"#,
            "highlight.light.name must be a string",
        ),
        (
            r#","highlight":{"dark":{"name":"d","appearance":"sepia","style":{"syntax":{}}}}"#,
            "highlight.dark.appearance",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{}}}"#,
            "highlight.dark.style.syntax must be an object",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{"keyword":{"color":"nope"}}}}}"#,
            "highlight.dark.style.syntax.keyword.color",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{"keyword":{"font_weight":750}}}}}"#,
            "highlight.dark.style.syntax.keyword.font_weight",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{},"error":4}}}"#,
            "highlight.dark.style.error",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{}}},"other":1}"#,
            "unknown field",
        ),
    ] {
        let error = crate::ThemeFile::parse(theme_file(highlight).as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains(want), "{highlight}: {error}");
    }
}

#[test]
fn every_platform_keeps_the_same_effective_bindings() {
    use crate::{SHORTCUTS, default_chord};
    use kg_domain::KeyPlatform;
    let chord = |name, platform| default_chord(name, platform).expect("a built-in shortcut");
    for shortcut in SHORTCUTS {
        assert_eq!(
            chord(shortcut.name, KeyPlatform::Windows),
            chord(shortcut.name, KeyPlatform::Linux),
            "{}",
            shortcut.name
        );
    }
    for (name, mac, other) in [
        ("NewThread", "secondary-n", "ctrl-shift-n"),
        (
            "ArchiveThread",
            "secondary-shift-backspace",
            "ctrl-shift-backspace",
        ),
        ("NextThreadNeedingYou", "secondary-shift-j", "ctrl-shift-j"),
        (
            "PreviousThreadNeedingYou",
            "secondary-shift-k",
            "ctrl-shift-h",
        ),
        ("NextThread", "ctrl-tab", "ctrl-tab"),
        ("PreviousThread", "ctrl-shift-tab", "ctrl-shift-tab"),
        ("NextTerminal", "secondary-shift-]", "ctrl-pagedown"),
        ("PreviousTerminal", "secondary-shift-[", "ctrl-pageup"),
        ("OpenCommandList", "secondary-shift-p", "ctrl-shift-p"),
        ("TogglePinned", "secondary-shift-d", "ctrl-shift-d"),
        ("SearchThreads", "secondary-shift-f", "ctrl-shift-f"),
        ("ToggleActivityLog", "secondary-shift-y", "ctrl-shift-y"),
        ("AddProject", "secondary-shift-a", "ctrl-shift-a"),
        ("PrevMatch", "secondary-shift-g", "ctrl-shift-g"),
        ("RenameThread", "f2", "f2"),
        ("FocusTerminal", "ctrl-`", "ctrl-`"),
        ("SendChat", "secondary-enter", "ctrl-enter"),
        ("SendReview", "secondary-enter", "ctrl-enter"),
        ("NextHunk", "alt-]", "f8"),
        ("PrevHunk", "alt-[", "shift-f8"),
        ("OpenSkills", "secondary-alt-k", "ctrl-shift-k k"),
        ("OpenSettings", "secondary-,", "ctrl-,"),
        ("StopThread", "secondary-.", "ctrl-."),
        ("Thread3", "secondary-3", "ctrl-3"),
        ("Bigger", "secondary-=", "ctrl-shift-up"),
        ("Smaller", "secondary--", "ctrl-shift-down"),
    ] {
        assert_eq!(chord(name, KeyPlatform::Mac), mac, "{name}");
        assert_eq!(chord(name, KeyPlatform::Windows), other, "{name}");
    }
}

// The modifier words a chord starts with, in order, so a test can judge one keystroke.
fn modifiers_of(key: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = key;
    while let Some((head, tail)) = rest.split_once('-')
        && matches!(
            head,
            "primary" | "secondary" | "ctrl" | "shift" | "alt" | "cmd"
        )
    {
        found.push(head);
        rest = tail;
    }
    found
}

fn key_of(chord: &str) -> &str {
    let modifiers = modifiers_of(chord);
    let mut rest = chord;
    for _ in &modifiers {
        rest = rest.split_once('-').map_or(rest, |(_, tail)| tail);
    }
    rest
}

#[test]
fn no_default_off_macos_needs_three_modifiers() {
    default_off_macos_keys(|name, platform, chord, key| {
        let modifiers = modifiers_of(key);
        assert!(
            !(modifiers.contains(&"ctrl")
                && modifiers.contains(&"shift")
                && modifiers.contains(&"alt")),
            "{name} needs three modifiers on {platform:?}: {chord}"
        );
    });
}

#[test]
fn no_default_off_macos_is_a_windows_or_super_chord() {
    default_off_macos_keys(|name, platform, chord, key| {
        assert!(
            !modifiers_of(key).contains(&"cmd"),
            "{name} is a platform key on {platform:?}: {chord}"
        );
    });
}

#[test]
fn no_default_off_macos_needs_layout_dependent_punctuation() {
    default_off_macos_keys(|name, platform, chord, key| {
        let key = key_of(key);
        assert!(
            !matches!(key, "[" | "]" | "="),
            "{name} needs a layout key on {platform:?}: {chord}"
        );
        // The right sidebar keeps the backslash: it is macOS's own chord, and the F6 /
        // section keys reach the panel where a layout needs AltGr to type it.
        assert!(
            key != "\\" || name == "ToggleRightSidebar",
            "{name} takes the backslash on {platform:?}: {chord}"
        );
    });
}

#[test]
fn the_bare_control_window_keys_are_the_ones_a_terminal_ignores() {
    use crate::{SHORTCUTS, ShortcutScope, default_chord};
    use kg_domain::KeyPlatform;
    let mut bare: Vec<String> = SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.scope == ShortcutScope::Window)
        .filter_map(|shortcut| default_chord(shortcut.name, KeyPlatform::Linux))
        .filter_map(|chord| chord.split_whitespace().next().map(str::to_owned))
        .filter(|key| {
            let modifiers = modifiers_of(key);
            modifiers.contains(&"ctrl")
                && !modifiers.contains(&"shift")
                && !modifiers.contains(&"alt")
        })
        .collect();
    bare.sort_unstable();
    bare.dedup();
    assert_eq!(
        bare,
        [
            "ctrl-,",
            "ctrl-.",
            "ctrl-1",
            "ctrl-2",
            "ctrl-3",
            "ctrl-4",
            "ctrl-5",
            "ctrl-6",
            "ctrl-7",
            "ctrl-8",
            "ctrl-9",
            "ctrl-`",
            "ctrl-pagedown",
            "ctrl-pageup",
            "ctrl-tab"
        ],
        "a window default takes a key the terminal program may read"
    );
}

#[test]
fn no_two_default_shortcuts_share_a_key_on_any_platform() {
    use crate::{FIXED_KEYS, SHORTCUTS, default_chord};
    use kg_domain::KeyPlatform;
    fn keys(chord: &str) -> (Vec<&str>, &str) {
        let mut modifiers = Vec::new();
        let mut rest = chord;
        while let Some((modifier, key)) = rest.split_once('-')
            && !key.is_empty()
            && ["secondary", "ctrl", "shift", "alt", "cmd"].contains(&modifier)
        {
            modifiers.push(modifier);
            rest = key;
        }
        modifiers.sort_unstable();
        (modifiers, rest)
    }
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        let chords: Vec<_> = SHORTCUTS
            .iter()
            .filter_map(|shortcut| {
                let chord = default_chord(shortcut.name, platform)?;
                (!chord.is_empty()).then_some((shortcut.name, chord, shortcut.scope))
            })
            .chain(FIXED_KEYS.iter().filter_map(|key| {
                let chord = key.chord(platform);
                (!chord.is_empty()).then_some((
                    key.name,
                    chord.to_owned(),
                    crate::ShortcutScope::Window,
                ))
            }))
            .collect();
        let duplicate = chords
            .iter()
            .enumerate()
            .find_map(|(at, (name, chord, scope))| {
                chords[at + 1..]
                    .iter()
                    .find_map(|(other, other_chord, other_scope)| {
                        (name != other
                            && scope.context() == other_scope.context()
                            && keys(chord) == keys(other_chord))
                        .then_some(((*name, *scope), (*other, *other_scope)))
                    })
            });
        assert!(
            duplicate.is_none(),
            "duplicate shortcut on {platform:?}: {duplicate:?}"
        );
    }
}

#[test]
fn a_stop_rejects_a_thread_id_with_a_space_and_a_run_has_none() {
    let stop = Op::Thread(ThreadOp::Stop {
        id: ThreadId("not plain".into()),
    });
    assert_eq!(
        crate::check(&stop),
        Err("thread id must be a plain identifier".into())
    );
    let run = Op::Thread(ThreadOp::Run(Box::new(run_request(
        kg_domain::Link::Terminal,
        "sh",
    ))));
    assert_eq!(crate::check(&run), Ok(()));
}

#[test]
fn a_run_prompt_reaches_only_a_chat_thread() {
    let run = |link: kg_domain::Link, prompt: Option<&str>, file: Option<&str>| {
        Op::Thread(ThreadOp::Run(Box::new(kg_domain::Run {
            program: if link == kg_domain::Link::Acp {
                "opencode".into()
            } else {
                "sh".into()
            },
            prompt: prompt.map(Into::into),
            prompt_file: file.map(Into::into),
            ..run_request(link, "")
        })))
    };
    assert_eq!(crate::check(&run(kg_domain::Link::Acp, None, None)), Ok(()));
    assert_eq!(
        crate::check(&run(kg_domain::Link::Acp, Some("hi"), None)),
        Ok(())
    );
    assert_eq!(
        crate::check(&run(kg_domain::Link::Terminal, Some("hi"), None)),
        Err("a prompt needs a chat thread; run with --link acp".into())
    );
    assert_eq!(
        crate::check(&run(kg_domain::Link::Acp, Some("hi"), Some("notes.txt"))),
        Err("pass the prompt or --prompt-file, not both".into())
    );
    assert_eq!(
        crate::check(&run(kg_domain::Link::Acp, None, Some("notes.txt"))),
        Err("send the text, not a path".into())
    );
    assert_eq!(
        crate::check(&run(kg_domain::Link::Acp, Some("  "), None)),
        Err("a prompt needs text".into())
    );
    assert_eq!(
        crate::check(&run(
            kg_domain::Link::Acp,
            Some(&"x".repeat(kg_domain::TEXT_MAX + 1)),
            None
        )),
        Err(format!("text is over {} MiB", kg_domain::TEXT_MAX >> 20).into())
    );
}

#[test]
fn a_run_names_each_of_its_own_options_once_and_only_on_a_chat_thread() {
    let run = |link: kg_domain::Link, options: Vec<kg_domain::OptionChoice>| {
        Op::Thread(ThreadOp::Run(Box::new(kg_domain::Run {
            program: if link == kg_domain::Link::Acp {
                "opencode".into()
            } else {
                "sh".into()
            },
            options,
            ..run_request(link, "")
        })))
    };
    let choice = |id: &str, value: &str| kg_domain::OptionChoice {
        id: id.into(),
        value: value.into(),
    };
    assert_eq!(
        crate::check(&run(
            kg_domain::Link::Acp,
            vec![choice("model", "opus"), choice("effort", "high")]
        )),
        Ok(())
    );
    assert_eq!(
        crate::check(&run(
            kg_domain::Link::Terminal,
            vec![choice("model", "opus")]
        )),
        Err(
            "options belong to a chat agent; a terminal thread sets them in its program line"
                .into()
        )
    );
    assert_eq!(
        crate::check(&run(
            kg_domain::Link::Acp,
            vec![choice("model", "opus"), choice("model", "sonnet")]
        )),
        Err("--option model is set twice".into())
    );
    assert_eq!(
        crate::check(&run(kg_domain::Link::Acp, vec![choice("model", " ")])),
        Err("an option needs a name and a value".into())
    );
}

#[test]
fn an_acp_run_accepts_any_program_and_core_resolves_it() {
    let acp = |program: &str| {
        Op::Thread(ThreadOp::Run(Box::new(run_request(
            kg_domain::Link::Acp,
            program,
        ))))
    };
    assert_eq!(crate::check(&acp("opencode")), Ok(()));
    assert_eq!(crate::check(&acp("/opt/bin/opencode --model fast")), Ok(()));
    assert_eq!(
        crate::check(&acp("agy --model gemini-4-neon-medium")),
        Ok(())
    );
    assert_eq!(crate::check(&acp("bash")), Ok(()));
    let command = |line: &str| kg_domain::chat_command(line).map(|command| command.program);
    let args = |line: &str| kg_domain::chat_command(line).map(|command| command.args);
    assert_eq!(command("opencode"), Some("opencode"));
    assert_eq!(args("opencode"), Some(&["acp"][..]));
    assert_eq!(
        command("/usr/local/bin/opencode --model x"),
        Some("opencode")
    );
    assert_eq!(command("claude --model sonnet"), Some("npx"));
    assert_eq!(
        args("claude --model sonnet"),
        Some(&["-y", "@agentclientprotocol/claude-agent-acp@0.119.0"][..])
    );
    assert_eq!(command("agy"), Some("agy"));
    assert_eq!(args("agy"), Some(&["acp"][..]));
    assert_eq!(
        command("/Users/me/.local/bin/agy --effort medium"),
        Some("agy")
    );
    assert_eq!(command("kimi"), Some("kimi"));
    assert_eq!(command("pi --model llama.cpp/qwen4:low"), None);
    assert_eq!(command("/opt/bin/pi.exe"), None);
    assert_eq!(command("bash"), None);
    assert_eq!(command("'opencode"), None);
}

#[test]
fn input_and_report_stop_at_the_text_cap() {
    let id = ThreadId("thread".into());
    let input = |text: String| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: id.clone(),
            text,
            terminal: None,
            attachments: Vec::new(),
        }))
    };
    let report = |bytes: usize| {
        crate::check(&Op::Thread(ThreadOp::Report {
            id: id.clone(),
            terminal: None,
            bytes: vec![0; bytes],
        }))
    };
    assert_eq!(input("x".repeat(kg_domain::TEXT_MAX)), Ok(()));
    assert!(input("x".repeat(kg_domain::TEXT_MAX + 1)).is_err());
    assert_eq!(report(kg_domain::TEXT_MAX), Ok(()));
    assert!(report(kg_domain::TEXT_MAX + 1).is_err());
}

#[test]
fn an_attachment_at_the_cap_rides_and_one_past_it_is_refused() {
    let id = ThreadId("thread".into());
    let files = |attachment| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: vec![attachment],
        }))
    };
    let at_cap = Attachment::Image {
        name: "big.png".into(),
        mime_type: "image/png".into(),
        // 35 MiB of bytes, padded once; the cap counts the bytes and not the base64 padding.
        data: format!("{}=", "A".repeat(48_933_547)),
        uri: None,
        size: 0,
    };
    assert_eq!(files(at_cap), Ok(()));
    let over = Attachment::File {
        name: "big.bin".into(),
        uri: "/tmp/big.bin".into(),
        mime_type: Some("application/octet-stream".into()),
        size: kg_domain::ATTACHMENT_MAX_BYTES + 1,
    };
    assert!(
        files(over).is_err_and(|error| error.to_string().contains("big.bin")),
        "the over-cap file is named"
    );
}

#[test]
fn a_uri_backed_image_counts_its_size_and_needs_a_source() {
    let check = |data: &str, uri: Option<&str>, size: u64| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: ThreadId("thread".into()),
            terminal: None,
            text: "look".into(),
            attachments: vec![Attachment::Image {
                name: "big.png".into(),
                mime_type: "image/png".into(),
                data: data.into(),
                uri: uri.map(str::to_owned),
                size,
            }],
        }))
    };
    assert_eq!(
        check("", Some("/tmp/big.png"), kg_domain::ATTACHMENT_MAX_BYTES),
        Ok(())
    );
    assert!(
        check(
            "",
            Some("/tmp/big.png"),
            kg_domain::ATTACHMENT_MAX_BYTES + 1
        )
        .is_err_and(|error| error.to_string().contains("big.png")),
        "a URI-backed image over the cap is named"
    );
    assert!(
        check("", None, 0).is_err(),
        "an image with neither data nor a path is refused"
    );
    assert!(
        check("", Some("   "), 0).is_err(),
        "an image with a blank path is refused"
    );
}

#[test]
fn a_message_takes_ten_files_and_refuses_an_eleventh() {
    let id = ThreadId("thread".into());
    let files = |count: usize| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: (0..count)
                .map(|index| Attachment::File {
                    name: format!("{index}.txt"),
                    uri: format!("/tmp/{index}.txt"),
                    mime_type: Some("text/plain".into()),
                    size: 1,
                })
                .collect(),
        }))
    };
    assert_eq!(files(kg_domain::ATTACHMENT_LIMIT), Ok(()));
    assert!(
        files(kg_domain::ATTACHMENT_LIMIT + 1)
            .is_err_and(|error| error.to_string().contains("at most 10 files")),
        "the eleventh file is refused"
    );
}

#[test]
fn a_steer_names_its_text_or_a_waiting_message_and_nothing_else() {
    let id = ThreadId("thread".into());
    let steer = |text: Option<String>, message: Option<u64>| {
        crate::check(&Op::Thread(ThreadOp::Steer {
            id: id.clone(),
            text,
            message,
            attachments: Vec::new(),
        }))
    };
    assert_eq!(steer(Some("now".into()), None), Ok(()));
    assert_eq!(steer(None, Some(3)), Ok(()));
    assert_eq!(
        steer(Some("now".into()), Some(3)),
        Err("pass the text or --message, not both".into())
    );
    assert_eq!(
        steer(None, None),
        Err("pass the text or a --message to steer".into())
    );
    let with_files = crate::check(&Op::Thread(ThreadOp::Steer {
        id: id.clone(),
        text: None,
        message: Some(3),
        attachments: vec![Attachment::File {
            name: "note.txt".into(),
            uri: "/tmp/note.txt".into(),
            mime_type: Some("text/plain".into()),
            size: 6,
        }],
    }));
    assert!(
        with_files.is_err_and(|error| error.to_string().contains("files ride new text")),
        "files with a waiting message are refused rather than dropped"
    );
    assert_eq!(
        steer(Some("  ".into()), None),
        Err("a queued message needs text".into())
    );
    assert_eq!(
        steer(Some("x".repeat(kg_domain::TEXT_MAX + 1)), None),
        Err(format!("text is over {} MiB", kg_domain::TEXT_MAX >> 20).into())
    );
    let edit = |text: String| {
        crate::check(&Op::Thread(ThreadOp::EditQueued {
            id: id.clone(),
            message: 1,
            text,
        }))
    };
    assert_eq!(edit("kept".into()), Ok(()));
    // An empty edit is allowed only when the row keeps a file; the queue enforces that, not check.
    assert_eq!(edit(" ".into()), Ok(()));
    assert!(edit("x".repeat(kg_domain::TEXT_MAX + 1)).is_err());
}

#[test]
fn a_setup_revision_may_not_start_with_a_dash() {
    let setup = |rev: &str| {
        crate::check(&Op::Environment(kg_domain::EnvironmentOp::Setup {
            project_id: kg_domain::ProjectId("project".into()),
            rev: rev.into(),
        }))
    };
    assert_eq!(setup("main"), Ok(()));
    assert_eq!(setup("-x"), Err("a revision cannot start with -".into()));
}

#[test]
fn surface_ids_and_window_indexes_match_the_documented_checks() {
    use kg_domain::{SurfaceOp, WindowOp};
    let open = |id: &str| {
        crate::check(&Op::Surface(SurfaceOp::Open {
            plugin: PluginId("dev.example".into()),
            id: id.into(),
        }))
    };
    assert_eq!(open(""), Err("surface id must be a plain name".into()));
    assert_eq!(open("a\nb"), Err("surface id must be a plain name".into()));
    assert_eq!(open("notes"), Ok(()));
    assert_eq!(
        crate::check(&Op::Window(WindowOp::Thread { index: 0 })),
        Err("thread index must be between 1 and 9".into())
    );
    assert_eq!(
        crate::check(&Op::Window(WindowOp::Thread { index: 10 })),
        Err("thread index must be between 1 and 9".into())
    );
    assert_eq!(
        crate::check(&Op::Window(WindowOp::Thread { index: 9 })),
        Ok(())
    );
}

#[test]
fn a_surface_page_verb_names_its_panel_and_checks_its_text() {
    use kg_domain::{PageAction, SurfaceOp};
    let plugin = PluginId("dev.example".into());
    let click = SurfaceOp::Click {
        plugin: plugin.clone(),
        id: "notes".into(),
        ref_id: 7,
    };
    assert_eq!(crate::check(&Op::Surface(click.clone())), Ok(()));
    assert_eq!(
        click.act(),
        Some(kg_domain::SurfaceAct {
            plugin: &plugin,
            id: "notes",
            action: Some(PageAction::Click { ref_id: 7 }),
        })
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Click {
            plugin: plugin.clone(),
            id: String::new(),
            ref_id: 1,
        })),
        Err("surface id must be a plain name".into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Type {
            plugin: plugin.clone(),
            id: "notes".into(),
            text: String::new(),
        })),
        Err("text must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Fill {
            plugin: plugin.clone(),
            id: "notes".into(),
            ref_id: 1,
            text: "x".repeat(kg_domain::TEXT_MAX + 1),
        })),
        Err(format!("text is over {} MiB", kg_domain::TEXT_MAX >> 20).into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Press {
            plugin: plugin.clone(),
            id: "notes".into(),
            key: " ".into(),
        })),
        Err("key must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Scroll {
            plugin,
            id: "notes".into(),
            dy: f32::INFINITY,
        })),
        Err("scroll must be a number".into())
    );
}

#[test]
fn a_browser_op_needs_a_plain_thread_and_a_web_address() {
    use kg_domain::BrowserOp;
    let open = |url: &str| {
        crate::check(&Op::Browser(BrowserOp::Open {
            url: url.into(),
            thread_id: ThreadId("thr_1".into()),
            tab: None,
        }))
    };
    assert_eq!(
        open("  "),
        Err("type a web address, such as example.com".into())
    );
    assert_eq!(open("example.com"), Ok(()));
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Goto {
            url: "example.com".into(),
            thread_id: ThreadId("not plain".into()),
            tab: None,
        })),
        Err("thread id must be a plain identifier".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Snapshot {
            thread_id: ThreadId("thr_1".into()),
            tab: None,
        })),
        Ok(())
    );
}

#[test]
fn browser_acting_ops_are_checked_and_named_on_the_wire() {
    use kg_domain::BrowserOp;
    let thread_id = || ThreadId("thr_1".into());
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: String::new(),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("text must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: "x".repeat(1024 * 1024 + 1),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("text is over 1 MiB".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: Some("x".into()),
            file: Some("a".into()),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("pass the text or --file, not both".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: None,
            file: None,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("pass the text or --file".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: Some("x".repeat(1024 * 1024 + 1)),
            file: None,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("text is over 1 MiB".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: Some("ada@example.com".into()),
            file: None,
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Press {
            key: " ".into(),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("key must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Scroll {
            dy: f32::NAN,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("scroll must be a number".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Scroll {
            dy: f32::INFINITY,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("scroll must be a number".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Click {
            ref_id: 2,
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    let fill = serde_json::to_value(Op::Browser(BrowserOp::Fill {
        ref_id: 2,
        text: Some("ada".into()),
        file: None,
        thread_id: thread_id(),
        tab: None,
    }))
    .unwrap();
    assert_eq!(fill["browser"]["fill"]["ref"], 2);
    assert!(fill["browser"]["fill"].get("refId").is_none());
}

#[test]
fn browser_input_at_the_edges_is_accepted() {
    use kg_domain::BrowserOp;
    let thread_id = || ThreadId("thr_1".into());
    let press = |key: &str| {
        Op::Browser(BrowserOp::Press {
            key: key.into(),
            thread_id: thread_id(),
            tab: None,
        })
    };
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: "x".repeat(1024 * 1024),
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: "a".into(),
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    assert_eq!(crate::check(&press("Enter")), Ok(()));
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Scroll {
            dy: 120.0,
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
}

#[test]
fn browser_hover_wait_console_and_eval_round_trip_and_check() {
    use kg_domain::BrowserOp;
    let thread_id = || ThreadId("thr_1".into());
    let hover = BrowserOp::Hover {
        ref_id: 3,
        tab: Some(2),
        thread_id: thread_id(),
    };
    assert_eq!(
        hover.action(),
        Some(kg_domain::PageAction::Hover { ref_id: 3 })
    );
    assert_eq!(hover.thread(), &thread_id());
    assert_eq!(hover.tab(), Some(2));
    round_trip(
        &Op::Browser(hover),
        &json!({"browser":{"hover":{"ref":3,"tab":2,"threadId":"thr_1"}}}),
    );

    let wait = BrowserOp::Wait {
        text: Some("Ready".into()),
        selector: None,
        timeout_ms: 10_000,
        tab: None,
        thread_id: thread_id(),
    };
    round_trip(
        &Op::Browser(wait),
        &json!({"browser":{"wait":{"text":"Ready","timeoutMs":10000,"threadId":"thr_1"}}}),
    );
    let defaulted: Op =
        serde_json::from_value(json!({"browser":{"wait":{"threadId":"thr_1"}}})).unwrap();
    assert_eq!(
        defaulted,
        Op::Browser(BrowserOp::Wait {
            text: None,
            selector: None,
            timeout_ms: 10_000,
            tab: None,
            thread_id: thread_id(),
        })
    );
    let Op::Browser(wait) = &defaulted else {
        panic!("a browser wait");
    };
    assert_eq!(wait.thread(), &thread_id());

    let console = BrowserOp::Console {
        clear: true,
        tab: Some(4),
        thread_id: thread_id(),
    };
    assert_eq!(console.action(), None);
    assert_eq!(console.tab(), Some(4));
    round_trip(
        &Op::Browser(console),
        &json!({"browser":{"console":{"clear":true,"tab":4,"threadId":"thr_1"}}}),
    );
    assert_eq!(
        serde_json::from_value::<Op>(json!({"browser":{"console":{"threadId":"thr_1"}}})).unwrap(),
        Op::Browser(BrowserOp::Console {
            clear: false,
            tab: None,
            thread_id: thread_id(),
        })
    );

    let eval = BrowserOp::Eval {
        js: "document.title".into(),
        tab: None,
        thread_id: thread_id(),
    };
    assert_eq!(eval.action(), None);
    round_trip(
        &Op::Browser(eval),
        &json!({"browser":{"eval":{"js":"document.title","threadId":"thr_1"}}}),
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Eval {
            js: "x".repeat(1024 * 1024 + 1),
            tab: None,
            thread_id: thread_id(),
        })),
        Err("text is over 1 MiB".into())
    );
    let result = OpResult::BrowserConsole(vec![kg_domain::BrowserConsoleEntry {
        level: "log".into(),
        message: "hi".into(),
    }]);
    round_trip(
        &result,
        &json!({"browser-console":[{"level":"log","message":"hi"}]}),
    );
    round_trip(
        &OpResult::BrowserEval(json!({"ok":true})),
        &json!({"browser-eval":{"ok":true}}),
    );
}

#[test]
fn a_paste_carries_text_or_a_file_not_both() {
    let paste = |text: Option<&str>, file: Option<&str>| {
        Op::Thread(ThreadOp::Paste {
            id: ThreadId("thr_1".into()),
            terminal: None,
            text: text.map(Into::into),
            file: file.map(Into::into),
        })
    };
    assert_eq!(crate::check(&paste(Some("hi"), None)), Ok(()));
    assert_eq!(
        crate::check(&paste(Some("hi"), Some("notes.txt"))),
        Err("pass the text or --file, not both".into())
    );
}

#[test]
fn a_send_carries_text_or_a_file_not_both() {
    let send = |text: Option<&str>, file: Option<&str>| {
        Op::Thread(ThreadOp::Send {
            id: ThreadId("thr_1".into()),
            text: text.map(Into::into),
            file: file.map(Into::into),
        })
    };
    assert_eq!(crate::check(&send(Some("hi"), None)), Ok(()));
    assert_eq!(
        crate::check(&send(Some("hi"), Some("notes.txt"))),
        Err("pass the text or --file, not both".into())
    );
    assert_eq!(
        crate::check(&send(None, None)),
        Err("pass the text or --file".into())
    );
    assert_eq!(
        crate::check(&send(None, Some("notes.txt"))),
        Err("send the text, not a path".into())
    );
}

#[test]
fn a_resize_outside_the_terminal_limits_is_refused() {
    let resize = |cols, rows| {
        Op::Thread(ThreadOp::Resize {
            id: ThreadId("thr_1".into()),
            cols,
            rows,
            terminal: None,
        })
    };
    let refused: Result<(), crate::CheckError> =
        Err("terminal size must be 2 to 1000 columns and 1 to 500 rows".into());
    for (cols, rows) in [
        (0, 24),
        (1, 24),
        (80, 0),
        (1001, 24),
        (80, 501),
        (65535, 65535),
    ] {
        assert_eq!(crate::check(&resize(cols, rows)), refused, "{cols}x{rows}");
    }
    for (cols, rows) in [(2, 1), (80, 24), (1000, 500)] {
        assert_eq!(crate::check(&resize(cols, rows)), Ok(()), "{cols}x{rows}");
    }
}

#[test]
fn search_refusals_name_their_limits() {
    use kg_domain::{SEARCH_LIMIT, SEARCH_TEXT_MAX};
    let search = |text: String, limit| {
        crate::check(&Op::Thread(ThreadOp::Search {
            text,
            limit,
            archived: false,
        }))
    };
    assert_eq!(
        search("x".repeat(SEARCH_TEXT_MAX + 1), None)
            .unwrap_err()
            .to_string(),
        format!("search text is longer than {SEARCH_TEXT_MAX} characters")
    );
    assert!(search("x".repeat(SEARCH_TEXT_MAX), None).is_ok());
    assert_eq!(
        search("x".into(), Some(SEARCH_LIMIT + 1))
            .unwrap_err()
            .to_string(),
        format!("--limit must be from 1 to {SEARCH_LIMIT}")
    );
    assert!(search("x".into(), Some(SEARCH_LIMIT)).is_ok());
}

#[test]
fn rules_refuse_a_control_character_but_keep_line_breaks_and_tabs() {
    let set = |text: &str| {
        crate::check(&Op::Instructions(InstructionsOp::Set {
            text: Some(text.into()),
            file: None,
            project: None,
            expected: None,
        }))
    };
    assert_eq!(set("first line\n\tindented"), Ok(()));
    assert_eq!(set("first line\r\nsecond line"), Ok(()));
    assert!(set("a\0b").is_err());
}

#[test]
fn an_automation_name_with_a_control_character_says_so() {
    let add = |name: &str| {
        crate::check(&automation_add(
            kg_domain::ProjectId("prj_1".into()),
            name,
            "text",
        ))
    };
    assert_eq!(add("nightly"), Ok(()));
    assert_eq!(
        add("night\tly"),
        Err("an automation name cannot hold a control or bidi character".into())
    );
}

#[test]
fn bidi_overrides_are_refused_in_names_like_control_characters() {
    use kg_domain::{ProjectId, SavedPromptOp, SectionId, SectionOp};
    for mark in ['\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}'] {
        let reversed = format!("live {mark}evil");
        assert!(kg_domain::saved_name(&reversed).is_err(), "{mark:?}");
        assert!(!kg_domain::prefs::valid_font_name(&reversed), "{mark:?}");
        assert!(
            crate::check(&Op::SavedPrompt(SavedPromptOp::Add {
                title: reversed.clone(),
                body: Some("body".into()),
                file: None,
            }))
            .is_err(),
            "{mark:?}"
        );
        assert!(
            crate::check(&automation_add(ProjectId::personal(), &reversed, "body")).is_err(),
            "{mark:?}"
        );
        assert!(
            crate::check(&Op::Section(SectionOp::Create {
                name: reversed.clone(),
                thread_id: None,
            }))
            .is_err(),
            "section create {mark:?}"
        );
        assert!(
            crate::check(&Op::Section(SectionOp::Rename {
                id: SectionId("sec_1".into()),
                name: reversed,
            }))
            .is_err(),
            "section rename {mark:?}"
        );
    }
    assert!(kg_domain::unsafe_char('\u{2069}'));
    assert!(!kg_domain::unsafe_char('é'));
}

#[test]
fn a_continue_title_is_plain_text_and_an_edit_is_bounded() {
    let titled = |title: Option<&str>| {
        crate::check(&Op::Thread(ThreadOp::Continue {
            id: ThreadId("thr_1".into()),
            after: None,
            title: title.map(str::to_owned),
        }))
    };
    assert_eq!(titled(None), Ok(()));
    assert_eq!(titled(Some("Onward")), Ok(()));
    assert_eq!(titled(Some("   ")), Err("a thread needs a title".into()));
    assert_eq!(
        titled(Some(&"x".repeat(kg_domain::TITLE_MAX + 1))),
        Err(format!(
            "a thread title is longer than {} characters",
            kg_domain::TITLE_MAX
        )
        .into())
    );
    let edited = |text: &str| {
        crate::check(&Op::Thread(ThreadOp::EditSent {
            id: ThreadId("thr_1".into()),
            seq: 3,
            text: text.into(),
        }))
    };
    assert_eq!(
        edited(""),
        Ok(()),
        "an empty edit may carry the message's files"
    );
    assert_eq!(edited("again"), Ok(()));
    assert!(edited(&"x".repeat(kg_domain::TEXT_MAX + 1)).is_err());
}

#[test]
fn diff_annotation_ops_are_checked() {
    let thread = ThreadId("thr_1".into());
    let open = |line| {
        crate::check(&Op::Diff(DiffOp::Open {
            thread_id: thread.clone(),
            scope: None,
            base: None,
            rev: None,
            worktree: None,
            path: Some("notes.txt".into()),
            line,
            side: Some(DiffSide::New),
        }))
    };
    assert_eq!(open(None), Ok(()));
    assert_eq!(open(Some(1)), Ok(()));
    assert!(open(Some(0)).is_err());

    let annotate = |path: &str, line, end, body: String| {
        crate::check(&Op::Diff(DiffOp::Annotate {
            thread_id: thread.clone(),
            scope: DiffScope::Uncommitted,
            path: path.into(),
            line,
            end,
            side: DiffSide::New,
            kind: AnnotationKind::Note,
            body,
        }))
    };
    assert_eq!(annotate("notes.txt", 2, None, "ok".into()), Ok(()));
    assert_eq!(annotate("notes.txt", 2, Some(4), "ok".into()), Ok(()));
    assert!(annotate("", 2, None, "ok".into()).is_err());
    assert!(annotate("notes.txt", 2, None, "   ".into()).is_err());
    assert!(annotate("notes.txt", 0, None, "ok".into()).is_err());
    assert!(annotate("notes.txt", 3, Some(2), "ok".into()).is_err());
    assert!(annotate("notes.txt", 1, None, "x".repeat(ANNOTATION_BODY_MAX + 1)).is_err());
    assert_eq!(
        annotate("notes.txt", 1, None, "x".repeat(ANNOTATION_BODY_MAX)),
        Ok(())
    );

    let list = |thread: ThreadId| {
        crate::check(&Op::Diff(DiffOp::Annotations {
            thread_id: thread,
            scope: Some(DiffScope::Branch),
            path: Some("notes.txt".into()),
        }))
    };
    assert_eq!(list(thread.clone()), Ok(()));
    assert!(list(ThreadId("bad id".into())).is_err());

    let clear = |id: Option<&str>, path: Option<&str>, all| {
        crate::check(&Op::Diff(DiffOp::Clear {
            thread_id: thread.clone(),
            id: id.map(str::to_owned),
            path: path.map(str::to_owned),
            all,
        }))
    };
    assert!(clear(None, None, false).is_err());
    assert_eq!(clear(Some("ann_1"), None, false), Ok(()));
    assert_eq!(clear(None, Some("notes.txt"), false), Ok(()));
    assert_eq!(clear(None, None, true), Ok(()));
}

#[test]
fn a_diff_clear_refuses_a_blank_id_or_path() {
    let clear = |id: Option<&str>, path: Option<&str>| {
        crate::check(&Op::Diff(DiffOp::Clear {
            thread_id: ThreadId("thr_1".into()),
            id: id.map(str::to_owned),
            path: path.map(str::to_owned),
            all: false,
        }))
    };
    assert!(clear(Some(""), None).is_err());
    assert!(clear(Some("   "), None).is_err());
    assert!(clear(None, Some("")).is_err());
    assert!(clear(None, Some("  \t")).is_err());
    assert_eq!(clear(Some("ann_1"), None), Ok(()));
    assert_eq!(clear(None, Some("notes.txt")), Ok(()));
}

#[cfg(unix)]
#[test]
fn an_unreadable_icon_file_is_reported_as_unreadable() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("icon.svg");
    std::fs::write(&path, "<svg/>").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let loaded = crate::svg::load(&path);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(loaded, Err(crate::svg::Error::Unreadable));
}

#[test]
fn time_flags_name_exactly_one_time() {
    let now = Timestamp(1_000);
    let every = kg_domain::TimeFlags {
        every: Some(5),
        ..kg_domain::TimeFlags::default()
    };
    let twice = kg_domain::TimeFlags {
        in_minutes: Some(5),
        ..every.clone()
    };
    assert_eq!(
        crate::automation::time_flags(&every, now),
        Ok(kg_domain::AutomationTime::Every { minutes: 5 })
    );
    assert!(crate::automation::time_flags(&twice, now).is_err());
    assert!(crate::automation::time_flags(&kg_domain::TimeFlags::default(), now).is_err());
}
