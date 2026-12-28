use super::*;

fn option(id: &str, role: Option<OptionRole>) -> InteractionOption {
    InteractionOption {
        id: id.into(),
        label: id.into(),
        description: None,
        role,
    }
}

#[test]
fn a_permission_card_reads_deny_then_always_allow_then_allow_once() {
    let agent = vec![
        option("allow-once", Some(OptionRole::Primary)),
        option("allow-always", None),
        option("reject-once", Some(OptionRole::Destructive)),
    ];
    let ids: Vec<_> = ordered(&agent, true)
        .into_iter()
        .map(|option| option.id)
        .collect();
    assert_eq!(ids, ["reject-once", "allow-always", "allow-once"]);
}

#[test]
fn a_question_keeps_the_order_it_was_asked_in() {
    let agent = vec![
        option("allow-once", Some(OptionRole::Primary)),
        option("reject-once", Some(OptionRole::Destructive)),
    ];
    let ids: Vec<_> = ordered(&agent, false)
        .into_iter()
        .map(|option| option.id)
        .collect();
    assert_eq!(ids, ["allow-once", "reject-once"]);
}

#[test]
fn a_confirm_draws_cancel_first_and_its_commit_last_on_the_action_fill() {
    let confirm = vec![
        option(InteractionOption::DECLINE, Some(OptionRole::Safe)),
        option(InteractionOption::APPROVE, Some(OptionRole::Destructive)),
    ];
    let drawn = answers(&confirm, true);
    let ids: Vec<_> = drawn.iter().map(|(option, _)| option.id.as_str()).collect();
    let fills: Vec<_> = drawn.iter().map(|(_, fill)| *fill).collect();
    assert_eq!(
        ids,
        ["decline", "approve"],
        "Delete is never the first hand"
    );
    assert_eq!(
        fills,
        [Fill::Quiet, Fill::Action],
        "Delete takes the action fill and Cancel stays a ghost"
    );
    // The option list is the one the render consumes: no later branch can change the fill.
    assert_eq!(
        opening_option(&confirm, true).map(|option| option.id.as_str()),
        Some("decline"),
        "the card still opens on Cancel"
    );
}

// K8: the card draws what this list says, so the test reads the fill and the order a person sees.
#[test]
fn an_agents_permission_draws_its_reject_first_and_its_grant_last() {
    let agent = vec![
        option("allow-once", Some(OptionRole::Primary)),
        option("allow-always", None),
        option("reject-once", Some(OptionRole::Destructive)),
    ];
    let drawn = answers(&agent, true);
    let pairs: Vec<_> = drawn
        .iter()
        .map(|(option, fill)| (option.id.as_str(), *fill))
        .collect();
    assert_eq!(
        pairs,
        [
            ("reject-once", Fill::Quiet),
            ("allow-always", Fill::Quiet),
            ("allow-once", Fill::Action),
        ]
    );
}

// An answer id `approve` is kagan's name for its own confirm, not a fill: a question's answer takes
// the fill only when its asker marked it primary.
#[test]
fn a_questions_answer_named_approve_takes_no_fill() {
    let asked = vec![
        option(InteractionOption::APPROVE, None),
        option("ship-it", Some(OptionRole::Primary)),
    ];
    let drawn = answers(&asked, false);
    let pairs: Vec<_> = drawn
        .iter()
        .map(|(option, fill)| (option.id.as_str(), *fill))
        .collect();
    assert_eq!(
        pairs,
        [("approve", Fill::Quiet), ("ship-it", Fill::Action)],
        "a question keeps the order it was asked in and fills only its primary"
    );
}

#[test]
fn only_an_approval_or_a_question_without_fields_asks_permission() {
    let asked = |fields| PendingInteraction {
        id: PendingInteractionId("pn_1".into()),
        thread_id: ThreadId("thr".into()),
        title: "Which one?".into(),
        options: vec![option("left", None), option("right", None)],
        fields,
        detail: None,
        other: false,
        created_at: kg_domain::Timestamp(1),
    };
    assert!(!Question::from_thread(&asked(Some(Vec::new()))).asks_permission());
    assert!(Question::from_thread(&asked(None)).asks_permission());
    let approval = Approval {
        id: PendingInteractionId("pn_2".into()),
        title: "Install this plugin?".into(),
        detail: None,
        options: vec![option("install", Some(OptionRole::Primary))],
    };
    assert!(
        Question::from_parts(
            approval.id,
            approval.title,
            approval.detail,
            approval.options
        )
        .asks_permission()
    );
}

#[test]
fn a_permission_card_opens_on_the_option_that_grants_nothing() {
    let options = vec![
        option("allow-once", Some(OptionRole::Primary)),
        option("allow-always", None),
        option("reject-once", Some(OptionRole::Destructive)),
    ];
    assert_eq!(
        opening_option(&options, true).map(|option| option.id.as_str()),
        Some("reject-once"),
        "a permission card never opens on an allow"
    );
    assert!(
        opening_option(&[option("allow-once", Some(OptionRole::Primary))], true).is_none(),
        "with no way to refuse, the card opens on nothing"
    );
}

#[test]
fn a_question_opens_on_its_filled_option_else_on_its_first() {
    let asked = vec![
        option("left", None),
        option("right", Some(OptionRole::Destructive)),
    ];
    assert_eq!(
        opening_option(&asked, false).map(|option| option.id.as_str()),
        Some("left"),
        "a question keeps the order it was asked in"
    );
    let shaped = vec![
        option("reject-once", Some(OptionRole::Destructive)),
        option("allow-once", Some(OptionRole::Primary)),
    ];
    assert_eq!(
        opening_option(&shaped, false).map(|option| option.id.as_str()),
        Some("allow-once"),
        "a question opens on the option its asker filled"
    );
}
