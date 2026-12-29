use super::*;

fn choice(id: &str, role: Option<OptionRole>) -> InteractionOption {
    InteractionOption {
        description: None,
        label: id.into(),
        id: id.into(),
        role,
    }
}

fn digit(key: &str, modifiers: gpui::Modifiers) -> gpui::Keystroke {
    gpui::Keystroke {
        modifiers,
        key: key.into(),
        key_char: None,
    }
}

#[test]
fn number_keys_pick_a_one_based_choice_without_modifiers() {
    let zero = digit("0", gpui::Modifiers::default());
    assert_eq!(number_key(&zero, 3), None);
    let plain = digit("2", gpui::Modifiers::default());
    assert_eq!(number_key(&plain, 3), Some(1));
    assert_eq!(number_key(&plain, 1), None);
    let over = digit("4", gpui::Modifiers::default());
    assert_eq!(number_key(&over, 3), None);
    let shifted = digit(
        "2",
        gpui::Modifiers {
            shift: true,
            ..gpui::Modifiers::default()
        },
    );
    assert_eq!(number_key(&shifted, 3), None);
    let command = digit(
        "2",
        gpui::Modifiers {
            platform: true,
            ..gpui::Modifiers::default()
        },
    );
    assert_eq!(number_key(&command, 3), None);
}

#[test]
fn opening_option_prefers_safe_and_primary_roles() {
    let options = vec![
        choice("primary", Some(OptionRole::Primary)),
        choice("safe", Some(OptionRole::Safe)),
        choice("danger", Some(OptionRole::Destructive)),
        choice("plain", None),
    ];
    assert_eq!(
        opening_option(&options, true).map(|option| option.id.as_str()),
        Some("safe")
    );
    assert_eq!(
        opening_option(&options, false).map(|option| option.id.as_str()),
        Some("primary")
    );
    let fallback = vec![
        choice("danger", Some(OptionRole::Destructive)),
        choice("plain", None),
    ];
    assert_eq!(
        opening_option(&fallback, true).map(|option| option.id.as_str()),
        Some("danger")
    );
    assert_eq!(
        opening_option(&fallback, false).map(|option| option.id.as_str()),
        Some("danger")
    );
    assert!(opening_option(&[], true).is_none());
}

#[test]
fn permission_answers_order_reject_answer_and_commit() {
    let options = vec![
        choice("approve", None),
        choice("decline", Some(OptionRole::Destructive)),
        choice("note", Some(OptionRole::Safe)),
    ];
    let ordered = ordered(&options, true);
    let ids: Vec<_> = ordered.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, ["decline", "note", "approve"]);
    let filled: Vec<_> = answers(&options, true)
        .into_iter()
        .map(|(option, fill)| (option.id, fill))
        .collect();
    assert_eq!(
        filled,
        vec![
            ("decline".into(), Fill::Quiet),
            ("note".into(), Fill::Quiet),
            ("approve".into(), Fill::Action),
        ]
    );
}

#[test]
fn a_question_keeps_its_options_and_fills_its_primary() {
    let options = vec![
        choice("later", Some(OptionRole::Safe)),
        choice("now", Some(OptionRole::Primary)),
        choice("other", None),
    ];
    let ordered = ordered(&options, false);
    let ids: Vec<_> = ordered.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, ["later", "now", "other"]);
    let filled: Vec<_> = answers(&options, false)
        .into_iter()
        .map(|(option, fill)| (option.id, fill))
        .collect();
    assert_eq!(
        filled,
        vec![
            ("later".into(), Fill::Quiet),
            ("now".into(), Fill::Action),
            ("other".into(), Fill::Quiet),
        ]
    );
}

#[test]
fn short_path_keeps_the_last_three_folders() {
    let sep = std::path::MAIN_SEPARATOR;
    let long = format!("a{sep}b{sep}c{sep}d{sep}file.rs");
    assert_eq!(short_path(&long), format!("…{sep}c{sep}d{sep}file.rs"));
    let short = format!("a{sep}b{sep}file.rs");
    assert_eq!(short_path(&short), short);
    let home = format!("~{sep}a{sep}b{sep}c{sep}d{sep}file.rs");
    assert_eq!(
        short_path(&home),
        format!("~{sep}…{sep}c{sep}d{sep}file.rs")
    );
    let home_short = format!("~{sep}a{sep}file.rs");
    assert_eq!(short_path(&home_short), home_short);
}

#[test]
fn a_question_carries_its_region_and_permission_flag() {
    let transient = Question::from_parts(
        PendingInteractionId("pn_1".into()),
        "Install it?".into(),
        Some(ApprovalDetail::default()),
        Vec::new(),
    );
    assert_eq!(transient.region, "");
    assert!(transient.asks_permission());
    assert_eq!(transient.element("answer", "yes"), "answer-pn_1-yes");
    let transcript = Question {
        region: "chat-",
        ..transient
    };
    assert_eq!(transcript.element("answer", "yes"), "answer-chat-pn_1-yes");
}
