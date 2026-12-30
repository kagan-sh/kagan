use super::{
    EVAL_ASYNC, EVAL_MAX, EVAL_TOO_LARGE, FILE_REFUSAL, click, console, drag, eval, fill, hover,
    press, script, scroll, select, type_text, wait_check,
};
use crate::kagan::browser::snapshot::{parse_console, parse_eval, parse_info};
use kg_domain::{
    BrowserConsoleEntry, BrowserOp, DropSide, OpError, PageAction, SurfaceOp, ThreadId,
};

#[test]
fn a_text_argument_stays_inside_a_json_string() {
    let text = "say \"hi\"\n</script>`date`";
    let encoded = serde_json::to_string(text).expect("a JSON string");
    for script in [fill(2, text), type_text(text), select(2, text)] {
        assert!(script.contains(&encoded), "{script}");
        assert!(!script.contains("say \"hi\""), "a quote stays encoded");
        assert!(
            !script.contains("hi\"\n</script>"),
            "a newline stays encoded"
        );
    }
}

#[test]
fn a_dead_ref_asks_for_a_fresh_snapshot() {
    for script in [
        click(7),
        fill(7, "x"),
        select(7, "x"),
        drag(7, 2, DropSide::Middle),
        drag(1, 7, DropSide::Middle),
    ] {
        assert!(
            script.contains("take a fresh snapshot"),
            "a dead ref says how to recover: {script}"
        );
    }
    assert_eq!(
        parse_info(
            r#"{"ok":false,"code":"not-found","message":"ref 7 is not on the page; take a fresh snapshot"}"#
        ),
        Err(OpError::NotFound(
            "ref 7 is not on the page; take a fresh snapshot".into()
        ))
    );
}

#[test]
fn a_file_input_is_refused_before_any_event() {
    for script in [click(1), fill(1, "x"), drag(1, 2, DropSide::Middle)] {
        let refusal = script.find(FILE_REFUSAL).expect("the refusal");
        let event = script.find("pointerdown").or_else(|| script.find("put("));
        assert!(refusal < event.expect("an event or a write"), "{script}");
    }
}

#[test]
fn a_wrong_option_lists_up_to_ten_labels() {
    let script = select(2, "nope");
    assert!(script.contains("slice(0, 10)"), "{script}");
    assert!(script.contains("choose one of: "), "{script}");
    assert_eq!(
        parse_info(
            r#"{"ok":false,"code":"invalid","message":"no option \"nope\"; choose one of: Red, Blue"}"#
        ),
        Err(OpError::Invalid(
            "no option \"nope\"; choose one of: Red, Blue".into()
        ))
    );
}

#[test]
fn press_carries_the_key_code_and_key_code() {
    let enter = press("enter").expect("enter");
    assert!(enter.contains(r#"key: "Enter""#));
    assert!(enter.contains(r#"code: "Enter""#));
    assert!(enter.contains("keyCode: 13"));
    let up = press("arrowup").expect("an arrow");
    assert!(up.contains(r#"key: "ArrowUp""#));
    assert!(up.contains("keyCode: 38"));
    let letter = press("a").expect("a letter");
    assert!(letter.contains(r#"key: "a""#));
    assert!(letter.contains(r#"code: "KeyA""#));
    assert!(letter.contains("keyCode: 65"));
    let space = press("space").expect("space");
    assert!(space.contains(r#"key: " ""#));
    assert!(space.contains(r#"code: "Space""#));
    assert!(space.contains("keyCode: 32"));
    assert!(press("f13").is_err());
    assert!(press("").is_err());
    assert!(press(" ").is_ok());
    assert!(press("\t").is_err());
}

#[test]
fn scroll_embeds_a_finite_pixel_count() {
    for (dy, want) in [
        (-240.0, "top: -240,"),
        (0.0, "top: 0,"),
        (10_000.0, "top: 10000,"),
    ] {
        let script = scroll(dy);
        assert!(script.contains(want), "{script}");
        assert!(!script.contains("__DY__"), "{script}");
    }
    assert!(scroll(f32::INFINITY).contains("top: 0,"));
}

#[test]
fn script_runs_every_page_action() {
    let built = |action: PageAction| script(&action).expect("a script");
    assert!(built(PageAction::Click { ref_id: 1 }).contains("pointerdown"));
    assert!(
        built(PageAction::Fill {
            ref_id: 1,
            text: "x",
        })
        .contains("put(element,")
    );
    assert!(built(PageAction::Type { text: "x" }).contains("insertText"));
    assert!(built(PageAction::Press { key: "enter" }).contains(r#"key: "Enter""#));
    assert!(
        built(PageAction::Select {
            ref_id: 1,
            option: "x",
        })
        .contains("options.find")
    );
    assert!(built(PageAction::Scroll { dy: 5.0 }).contains("scrollBy"));
    let drag = drag(1, 2, DropSide::Bottom);
    assert!(drag.contains("dragstart") && drag.contains(r#"dragged("drop""#));
    assert!(drag.contains("0.875"));
    assert!(script(&PageAction::Press { key: "f13" }).is_err());
}

// The Browser tab and a web panel share one verb list: a surface command turns into the same
// action, and so the same script, as the Browser verb it names.
#[test]
fn one_page_action_serves_the_browser_and_a_surface() {
    let thread = ThreadId("thr_1".into());
    let plugin = kg_domain::PluginId("dev.test.page".into());
    let id = "board".to_owned();
    let browser = [
        BrowserOp::Click {
            ref_id: 2,
            thread_id: thread.clone(),
            tab: None,
        },
        BrowserOp::Fill {
            ref_id: 3,
            text: Some("hello".into()),
            file: None,
            thread_id: thread.clone(),
            tab: None,
        },
        BrowserOp::Type {
            text: "there".into(),
            thread_id: thread.clone(),
            tab: None,
        },
        BrowserOp::Press {
            key: "enter".into(),
            thread_id: thread.clone(),
            tab: None,
        },
        BrowserOp::Select {
            ref_id: 4,
            option: "Red".into(),
            thread_id: thread.clone(),
            tab: None,
        },
        BrowserOp::Scroll {
            dy: -240.0,
            thread_id: thread,
            tab: None,
        },
    ];
    let surface = [
        SurfaceOp::Click {
            plugin: plugin.clone(),
            id: id.clone(),
            ref_id: 2,
        },
        SurfaceOp::Fill {
            plugin: plugin.clone(),
            id: id.clone(),
            ref_id: 3,
            text: "hello".into(),
        },
        SurfaceOp::Type {
            plugin: plugin.clone(),
            id: id.clone(),
            text: "there".into(),
        },
        SurfaceOp::Press {
            plugin: plugin.clone(),
            id: id.clone(),
            key: "enter".into(),
        },
        SurfaceOp::Select {
            plugin: plugin.clone(),
            id: id.clone(),
            ref_id: 4,
            option: "Red".into(),
        },
        SurfaceOp::Scroll {
            plugin: plugin.clone(),
            id: id.clone(),
            dy: -240.0,
        },
    ];
    for (browser, surface) in browser.iter().zip(surface.iter()) {
        let act = surface.act().expect("a surface that drives a page");
        assert_eq!((act.plugin, act.id), (&plugin, id.as_str()));
        assert_eq!(act.action.as_ref(), browser.action().as_ref());
        assert_eq!(
            script(act.action.as_ref().expect("an action")),
            script(&browser.action().expect("an action"))
        );
    }
    assert!(
        SurfaceOp::Snapshot {
            plugin: plugin.clone(),
            id: id.clone(),
            diff: false,
        }
        .act()
        .is_some_and(|act| act.action.is_none())
    );
    assert!(SurfaceOp::Open { plugin, id }.act().is_none());
}

#[test]
fn hover_dispatches_pointer_and_mouse_events_at_the_element_center() {
    let built = hover(4);
    assert!(built.contains(r#"send(element, "pointerover""#), "{built}");
    assert!(
        built.contains(r#"send(element, "pointerenter", direct)"#),
        "{built}"
    );
    assert!(built.contains(r#"send(element, "pointermove""#), "{built}");
    assert!(built.contains(r#"new MouseEvent("mouseover""#), "{built}");
    assert!(
        built.contains(r#"new MouseEvent("mouseenter", direct)"#),
        "{built}"
    );
    assert!(built.contains(r#"new MouseEvent("mousemove""#), "{built}");
    assert!(
        built.contains(r"const direct = { bubbles: false"),
        "{built}"
    );
    assert!(built.contains("clientX: x"), "{built}");
    assert!(built.contains("rect.left + rect.width / 2"), "{built}");
    assert!(built.contains("take a fresh snapshot"), "{built}");
    let action = PageAction::Hover { ref_id: 4 };
    assert_eq!(script(&action).expect("a script"), built);
}

#[test]
fn wait_script_embeds_conditions_and_settles_two_frames() {
    let text = "Ready \"now\"\n";
    let selector = "#done[data-x=\"1\"]";
    let built = wait_check(Some(text), Some(selector));
    assert!(
        built.contains(&serde_json::to_string(text).expect("quoted text")),
        "{built}"
    );
    assert!(
        built.contains(&serde_json::to_string(selector).expect("quoted selector")),
        "{built}"
    );
    assert!(
        built.contains("document.querySelector(selector)"),
        "{built}"
    );
    assert!(built.contains("invalid CSS selector"), "{built}");
    assert!(built.contains("document.body.innerText"), "{built}");
    assert!(built.contains("requestAnimationFrame"), "{built}");
    assert!(built.contains("document.readyState"), "{built}");
    assert!(!built.contains("__ARGS__"), "{built}");
    let bare = wait_check(None, None);
    assert!(bare.contains("[null,null]"), "{bare}");
    assert!(wait_check(Some("__SELECTOR__"), None).contains("__SELECTOR__"));
    assert_eq!(
        parse_info(r#"{"ok":false,"code":"invalid","message":"invalid CSS selector \"[\": bad"}"#),
        Err(OpError::Invalid("invalid CSS selector \"[\": bad".into()))
    );
}

#[test]
fn console_and_eval_scripts_embed_their_arguments_and_parse_replies() {
    for (clear, want) in [(false, "if (false &&"), (true, "if (true &&")] {
        let built = console(clear);
        assert!(built.contains(want), "{built}");
        assert!(built.contains("kagan.browser.console"), "{built}");
        assert!(built.contains("store.clear()"), "{built}");
        assert!(!built.contains("__CLEAR__"), "{built}");
    }
    assert_eq!(
        parse_console(
            r#"{"ok":true,"entries":[{"level":"log","message":"hi"},{"level":"error","message":"boom"}]}"#
        ),
        Ok(vec![
            BrowserConsoleEntry {
                level: "log".into(),
                message: "hi".into()
            },
            BrowserConsoleEntry {
                level: "error".into(),
                message: "boom".into()
            }
        ])
    );
    let many = serde_json::json!({
        "ok": true,
        "entries": (0..250).map(|index| serde_json::json!({"level": "log", "message": format!("{index}")})).collect::<Vec<_>>()
    });
    let newest = parse_console(&many.to_string()).expect("console entries");
    assert_eq!(newest.len(), 200);
    assert_eq!(newest[0].message, "50");
    assert_eq!(newest[199].message, "249");
    let long = serde_json::json!({
        "ok": true,
        "entries": [{"level": "log", "message": "x".repeat(2500)}]
    });
    let clipped = parse_console(&long.to_string()).expect("console entries");
    assert_eq!(clipped[0].message.chars().count(), 2001);
    assert!(clipped[0].message.ends_with('\u{2026}'));

    let js = "({ \"title\": document.title, n: 1 + 1 })";
    let built = eval(js);
    assert!(
        built.contains(&serde_json::to_string(js).expect("quoted js")),
        "{built}"
    );
    assert!(built.contains("(0, eval)"), "{built}");
    assert!(built.contains("JSON.stringify"), "{built}");
    assert!(built.contains(&EVAL_MAX.to_string()), "{built}");
    assert!(
        built.contains(&serde_json::to_string(EVAL_TOO_LARGE).expect("quoted")),
        "{built}"
    );
    assert!(
        built.contains(r#"typeof value.then === "function""#),
        "{built}"
    );
    assert!(
        built.contains(&serde_json::to_string(EVAL_ASYNC).expect("quoted")),
        "{built}"
    );
    assert!(!built.contains("__JS__"), "{built}");
    assert_eq!(
        parse_eval(r#"{"ok":true,"json":"{\"a\":[1,true,null]}"}"#),
        Ok(serde_json::json!({"a":[1,true,null]}))
    );
    assert_eq!(
        parse_eval(r#"{"ok":false,"code":"failed","message":"ReferenceError: nope"}"#),
        Err(OpError::Failed("ReferenceError: nope".into()))
    );
    assert_eq!(
        parse_eval(r#"{"ok":true,"json":""}"#),
        Err(OpError::Failed(
            "the page could not be read; take the page over or try again".into()
        ))
    );
    let huge = format!(r#"{{"ok":true,"json":"{}"}}"#, "x".repeat(EVAL_MAX + 1));
    assert_eq!(
        parse_eval(&huge),
        Err(OpError::Failed(EVAL_TOO_LARGE.into()))
    );
    let exact = format!(r#"{{"ok":true,"json":"\"{}\""}}"#, "x".repeat(EVAL_MAX - 2));
    assert_eq!(
        parse_eval(&exact),
        Ok(serde_json::Value::String("x".repeat(EVAL_MAX - 2)))
    );
}

#[test]
fn a_text_action_never_relays_the_page_exception() {
    for script in [fill(1, "hunter2"), type_text("hunter2")] {
        assert!(script.contains("the page refused the text"), "{script}");
        assert!(!script.contains("error && error.message"), "{script}");
    }
}
