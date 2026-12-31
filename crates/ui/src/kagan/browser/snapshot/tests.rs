use super::{SNAPSHOT, incremental, parse_info, parse_snapshot};
use kg_domain::{BrowserControl, BrowserSnapshot, OpError};

const DOM_HARNESS: &str = r#"
function TextEncoder() {}
TextEncoder.prototype.encode = function(value) {
  var text = String(value);
  var bytes = 0;
  for (var i = 0; i < text.length; i++) {
    var code = text.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else bytes += 3;
  }
  return { length: bytes };
};
globalThis.TextEncoder = TextEncoder;
var window = globalThis;
var location = { href: "https://example.test/page" };
globalThis.location = location;
var document = {
  title: "Probe",
  activeElement: null,
  body: null,
  getElementById: function(id) {
    var found = null;
    function walk(node) {
      if (!node || node.nodeType !== 1 || found) return;
      if (node.getAttribute("id") === id) { found = node; return; }
      node.children.forEach(walk);
    }
    if (document.body) walk(document.body);
    return found;
  },
  querySelectorAll: function() {
    var found = [];
    function matches(element) {
      var tag = element.tagName.toLowerCase();
      if (tag === "a") return element.getAttribute("href") != null;
      if (["button", "input", "select", "textarea", "summary", "iframe", "h1", "h2", "h3", "h4", "h5", "h6"].indexOf(tag) >= 0) return true;
      if (element.isContentEditable) return true;
      if (element.getAttribute("tabindex") != null) return true;
      return element.getAttribute("role") != null;
    }
    function walk(node) {
      if (!node || node.nodeType !== 1) return;
      if (node !== document.body && matches(node)) found.push(node);
      node.children.forEach(walk);
    }
    if (document.body) walk(document.body);
    return found;
  },
};
globalThis.document = document;
function makeNode(tag, attrs, children, options) {
  attrs = attrs || {};
  var element = {
    nodeType: 1,
    tagName: tag.toUpperCase(),
    _attrs: attrs,
    childNodes: [],
    parentElement: null,
    labels: [],
    isContentEditable: attrs.contenteditable === "true" || attrs.contenteditable === "",
    value: options && options.value !== undefined ? options.value : undefined,
    checked: options && options.checked,
    disabled: false,
    getAttribute: function(name) {
      return Object.prototype.hasOwnProperty.call(this._attrs, name) ? this._attrs[name] : null;
    },
    getClientRects: function() {
      return this._attrs["data-hidden"] === "true" ? [] : [{}];
    },
  };
  Object.defineProperty(element, "children", {
    get: function() {
      return this.childNodes.filter(function(child) { return child.nodeType === 1; });
    },
  });
  Object.defineProperty(element, "previousElementSibling", {
    get: function() {
      if (!this.parentElement) return null;
      var siblings = this.parentElement.children;
      var index = siblings.indexOf(this);
      return index > 0 ? siblings[index - 1] : null;
    },
  });
  Object.defineProperty(element, "innerText", {
    get: function() {
      var out = "";
      this.childNodes.forEach(function(child) {
        out += child.nodeType === 3 ? child.nodeValue : child.innerText;
      });
      return out;
    },
  });
  Object.defineProperty(element, "textContent", {
    get: function() {
      var out = "";
      this.childNodes.forEach(function(child) {
        out += child.nodeType === 3 ? child.nodeValue : child.textContent;
      });
      return out;
    },
  });
  Object.defineProperty(element, "type", {
    configurable: true,
    get: function() { return (this._attrs.type || "text").toLowerCase(); },
    set: function(value) { this._attrs.type = value; },
  });
  (children || []).forEach(function(child) {
    if (typeof child === "string") child = { nodeType: 3, nodeValue: child };
    child.parentElement = element;
    element.childNodes.push(child);
  });
  return element;
}
"#;

fn snapshot_dom(dom: &str) -> (serde_json::Value, Vec<String>) {
    let runtime = rquickjs::Runtime::new().expect("a JS runtime");
    let context = rquickjs::Context::full(&runtime).expect("a JS context");
    let source = format!(
        "{DOM_HARNESS}\n{dom}\nvar __snapshot = {SNAPSHOT};\nJSON.stringify({{snapshot: __snapshot, refs: window[Symbol.for(\"kagan.browser\")].refs.map(function (element) {{ return element.tagName; }})}})"
    );
    let answer = context
        .with(|ctx| ctx.eval::<String, _>(source))
        .expect("the snapshot script ran");
    let value: serde_json::Value = serde_json::from_str(&answer).expect("snapshot JSON");
    let refs = value["refs"]
        .as_array()
        .expect("refs array")
        .iter()
        .map(|tag| tag.as_str().expect("tag name").to_owned())
        .collect();
    (value["snapshot"].clone(), refs)
}

fn control(ref_id: u32, role: &str, name: &str) -> BrowserControl {
    BrowserControl {
        ref_id,
        role: role.into(),
        name: name.into(),
        context: None,
        value: None,
        focused: false,
        disabled: false,
        checked: None,
    }
}

fn page(url: &str, controls: Vec<BrowserControl>, text: &str) -> BrowserSnapshot {
    BrowserSnapshot {
        url: url.into(),
        title: "Page".into(),
        controls,
        text: text.into(),
        truncated: false,
    }
}

#[test]
fn a_snapshot_keeps_its_refs_roles_and_flags() {
    let snapshot = parse_snapshot(
        r#"{"ok":true,"url":"https://example.com/login","title":"Sign in",
            "controls":[
              {"ref":1,"role":"heading","name":"Sign in","value":null,"focused":false,"disabled":false,"checked":null},
              {"ref":2,"role":"textbox","name":"Email","value":"ada@example.com","focused":true,"disabled":false,"checked":null},
              {"ref":3,"role":"checkbox","name":"Remember me","value":null,"focused":false,"disabled":false,"checked":true}
            ],
            "text":"Sign in to continue.","truncated":false}"#,
    )
    .expect("a snapshot");
    assert_eq!(snapshot.url, "https://example.com/login");
    assert_eq!(snapshot.title, "Sign in");
    assert_eq!(snapshot.controls.len(), 3);
    assert_eq!(snapshot.controls[0].role, "heading");
    assert_eq!(snapshot.controls[1].ref_id, 2);
    assert_eq!(
        snapshot.controls[1].value.as_deref(),
        Some("ada@example.com")
    );
    assert!(snapshot.controls[1].focused);
    assert_eq!(snapshot.controls[2].checked, Some(true));
    assert!(!snapshot.truncated);
}

#[test]
fn a_cut_snapshot_says_so() {
    let snapshot = parse_snapshot(
        r#"{"ok":true,"url":"https://example.com/","title":"",
            "controls":[],
            "text":"\u2026 12 more controls not shown","truncated":true}"#,
    )
    .expect("a snapshot");
    assert!(snapshot.truncated);
    assert!(snapshot.text.contains("12 more controls not shown"));
    assert!(snapshot.title.is_empty());
}

#[test]
fn a_password_value_never_survives_the_parser() {
    let snapshot = parse_snapshot(
        r#"{"ok":true,"url":"https://example.com/","title":"",
            "controls":[
              {"ref":1,"role":"password","name":"Password","value":"hunter2","focused":false,"disabled":false,"checked":null},
              {"ref":2,"role":"textbox","name":"Email","value":"ada@example.com","focused":false,"disabled":false,"checked":null}
            ],
            "text":"","truncated":false}"#,
    )
    .expect("a snapshot");
    assert_eq!(snapshot.controls[0].value, None);
    assert_eq!(
        snapshot.controls[1].value.as_deref(),
        Some("ada@example.com")
    );
}

#[test]
fn a_role_cannot_make_a_password_readable() {
    // `<input type="password" role="textbox" value="hunter2">`: the type, not the role,
    // makes it secret, and the host drops the value even if the page sends one.
    let snapshot = parse_snapshot(
        r#"{"ok":true,"url":"https://example.com/","title":"",
            "controls":[
              {"ref":1,"role":"textbox","name":"Password","value":"hunter2","secret":true,"focused":false,"disabled":false,"checked":null}
            ],
            "text":"","truncated":false}"#,
    )
    .expect("a snapshot");
    assert_eq!(snapshot.controls[0].role, "textbox");
    assert_eq!(snapshot.controls[0].value, None);
}

#[test]
fn malformed_json_is_refused() {
    assert_eq!(
        parse_snapshot("{not json"),
        Err(OpError::Failed(
            "the page could not be read; take the page over or try again".into()
        ))
    );
}

#[test]
fn an_empty_reply_is_refused() {
    assert_eq!(
        parse_snapshot(""),
        Err(OpError::Failed(
            "the page could not be read; take the page over or try again".into()
        ))
    );
    assert!(parse_info("   ").is_err());
}

#[test]
fn a_refused_script_keeps_its_own_error() {
    assert_eq!(
        parse_snapshot(r#"{"ok":false,"code":"not-found","message":"ref 7 is not on the page"}"#),
        Err(OpError::NotFound("ref 7 is not on the page".into()))
    );
}

#[test]
fn a_snapshot_keeps_control_context() {
    let snapshot = parse_snapshot(
        r#"{"ok":true,"url":"https://example.com/","title":"",
            "controls":[
              {"ref":1,"role":"button","name":"Delete","context":"Active tasks","value":null,"focused":false,"disabled":false,"checked":null},
              {"ref":2,"role":"button","name":"Save","context":"  ","value":null,"focused":false,"disabled":false,"checked":null}
            ],
            "text":"","truncated":false}"#,
    )
    .expect("a snapshot");
    assert_eq!(
        snapshot.controls[0].context.as_deref(),
        Some("Active tasks")
    );
    assert_eq!(snapshot.controls[1].context, None);
}

#[test]
fn snapshot_elides_redundant_leaf_text_and_keeps_refs() {
    let (snapshot, refs) = snapshot_dom(
        r#"
        document.body = makeNode("body", {}, [
          makeNode("p", {}, ["Hello world"]),
          makeNode("button", {}, ["Save"]),
          makeNode("h2", {}, ["Details"]),
          makeNode("span", {}, ["More text"]),
        ]);
        "#,
    );
    let snapshot = parse_snapshot(&snapshot.to_string()).expect("a snapshot");
    assert_eq!(snapshot.text, "Hello world More text");
    assert_eq!(snapshot.controls.len(), 2);
    assert_eq!(snapshot.controls[0].ref_id, 1);
    assert_eq!(snapshot.controls[0].role, "button");
    assert_eq!(snapshot.controls[0].name, "Save");
    assert_eq!(snapshot.controls[1].ref_id, 2);
    assert_eq!(snapshot.controls[1].role, "heading");
    assert_eq!(snapshot.controls[1].name, "Details");
    assert_eq!(refs, vec!["BUTTON".to_owned(), "H2".to_owned()]);
}

#[test]
fn snapshot_keeps_container_copy_and_control_text_past_the_name_limit() {
    let long = "x".repeat(130);
    let (snapshot, _) = snapshot_dom(&format!(
        r#"
        document.body = makeNode("body", {{}}, [
          makeNode("div", {{ "role": "main" }}, [
            makeNode("p", {{}}, ["Important copy"]),
            makeNode("button", {{}}, ["Save"]),
          ]),
          makeNode("button", {{}}, ["{long}"]),
        ]);
        "#
    ));
    let snapshot = parse_snapshot(&snapshot.to_string()).expect("a snapshot");
    assert_eq!(snapshot.text, format!("Important copy {long}"));
}

#[test]
fn snapshot_clips_repeated_control_context_to_the_context_limit() {
    let heading = "H".repeat(70);
    let label = "L".repeat(70);
    let (snapshot, _) = snapshot_dom(&format!(
        r#"
        document.body = makeNode("body", {{}}, [
          makeNode("section", {{ "aria-label": "{label}" }}, [
            makeNode("h2", {{}}, ["{heading}"]),
            makeNode("button", {{}}, ["Delete"]),
          ]),
          makeNode("section", {{ "aria-label": "{label}" }}, [
            makeNode("h2", {{}}, ["{heading}"]),
            makeNode("button", {{}}, ["Delete"]),
          ]),
        ]);
        "#
    ));
    let snapshot = parse_snapshot(&snapshot.to_string()).expect("a snapshot");
    let context = snapshot
        .controls
        .iter()
        .find(|control| control.name == "Delete")
        .and_then(|control| control.context.as_deref())
        .expect("a repeated control has context");
    assert_eq!(context.chars().count(), 81, "{context}");
    assert!(context.ends_with('\u{2026}'), "{context}");
}

#[test]
fn snapshot_attaches_ancestor_context_only_for_repeated_names() {
    let (snapshot, refs) = snapshot_dom(
        r#"
        document.body = makeNode("body", {}, [
          makeNode("section", { "aria-label": "Active tasks" }, [
            makeNode("button", {}, ["Delete"]),
          ]),
          makeNode("section", { "aria-label": "Archived tasks" }, [
            makeNode("button", {}, ["Delete"]),
          ]),
          makeNode("section", { "aria-label": "Details" }, [
            makeNode("h2", {}, ["Details heading"]),
            makeNode("button", {}, ["Delete"]),
          ]),
          makeNode("button", {}, ["Save"]),
        ]);
        "#,
    );
    let snapshot = parse_snapshot(&snapshot.to_string()).expect("a snapshot");
    assert_eq!(snapshot.controls.len(), 5);
    assert_eq!(snapshot.controls[0].name, "Delete");
    assert_eq!(
        snapshot.controls[0].context.as_deref(),
        Some("Active tasks")
    );
    assert_eq!(
        snapshot.controls[1].context.as_deref(),
        Some("Archived tasks")
    );
    assert_eq!(snapshot.controls[2].name, "Details heading");
    assert_eq!(snapshot.controls[2].context, None);
    assert_eq!(snapshot.controls[3].name, "Delete");
    assert_eq!(
        snapshot.controls[3].context.as_deref(),
        Some("Details heading / Details")
    );
    assert_eq!(snapshot.controls[4].name, "Save");
    assert_eq!(snapshot.controls[4].context, None);
    assert_eq!(
        refs,
        vec![
            "BUTTON".to_owned(),
            "BUTTON".to_owned(),
            "H2".to_owned(),
            "BUTTON".to_owned(),
            "BUTTON".to_owned()
        ]
    );
}

#[test]
fn diff_reports_changed_added_removed_and_elides_unchanged_controls() {
    let url = "https://example.test/page";
    let previous_controls: Vec<BrowserControl> = (1..=10)
        .map(|index| control(index, "button", &format!("Item {index}")))
        .collect();
    let mut current_controls: Vec<BrowserControl> = (1..=8)
        .map(|index| control(index, "button", &format!("Item {index}")))
        .collect();
    current_controls.push(control(9, "button", "Renamed 9"));
    current_controls.push(control(11, "button", "Add 11"));
    let previous = page(url, previous_controls, "same text");
    let current = page(url, current_controls, "same text");
    let diff = incremental(Some(&previous), &current);
    assert_eq!(
        diff.controls
            .iter()
            .map(|control| control.ref_id)
            .collect::<Vec<_>>(),
        vec![9, 11]
    );
    assert!(
        diff.text.contains("... 8 unchanged controls"),
        "{}",
        diff.text
    );
    assert!(
        diff.text.contains(r#"~ [9] button "Renamed 9""#),
        "{}",
        diff.text
    );
    assert!(
        diff.text.contains(r#"- [10] button "Item 10""#),
        "{}",
        diff.text
    );
    assert!(
        diff.text.contains(r#"+ [11] button "Add 11""#),
        "{}",
        diff.text
    );
    assert!(diff.text.contains("... text unchanged"), "{}", diff.text);
    assert_ne!(diff, current);
}

#[test]
fn diff_returns_full_snapshot_when_the_url_changes_or_baseline_is_missing() {
    let previous = page(
        "https://example.test/one",
        vec![control(1, "button", "Open")],
        "one",
    );
    let current = page(
        "https://example.test/two",
        vec![control(1, "button", "Open")],
        "two",
    );
    assert_eq!(incremental(Some(&previous), &current), current);
    assert_eq!(incremental(None, &current), current);
}

#[test]
fn diff_falls_back_to_full_snapshot_when_over_four_kibibytes() {
    let url = "https://example.test/page";
    let all: Vec<BrowserControl> = (1..=120)
        .map(|index| {
            control(
                index,
                "button",
                &format!("Long control name number {index:03} padding padding"),
            )
        })
        .collect();
    let mut previous_controls = all.clone();
    previous_controls[0].value = Some("old".into());
    let mut current_controls = all;
    current_controls[0].value = Some("x".repeat(5000));
    let previous = page(url, previous_controls, "text");
    let current = page(url, current_controls, "text");
    let diff = incremental(Some(&previous), &current);
    assert_eq!(diff, current);
    assert_eq!(diff.controls.len(), 120);
    assert_eq!(diff.text, "text");
}

#[test]
fn diff_falls_back_to_full_snapshot_when_the_diff_is_not_smaller() {
    let url = "https://example.test/page";
    let previous = page(url, Vec::new(), "");
    let current = page(url, vec![control(1, "button", "Go")], "x");
    assert_eq!(incremental(Some(&previous), &current), current);
}

#[test]
fn diff_of_an_unchanged_page_elides_every_control() {
    let url = "https://example.test/page";
    let controls: Vec<BrowserControl> = (1..=20)
        .map(|index| control(index, "button", &format!("Item {index}")))
        .collect();
    let previous = page(url, controls, "hello");
    let current = previous.clone();
    let diff = incremental(Some(&previous), &current);
    assert!(diff.controls.is_empty());
    assert_eq!(diff.text, "... 20 unchanged controls\n... text unchanged");
}
