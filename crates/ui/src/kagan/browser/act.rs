use kg_domain::{DropSide, PageAction};

// A file input is refused before any event, because it would open the person's chooser.
pub(super) const FILE_REFUSAL: &str = "a page cannot choose a file; the person uploads it";

const KEYS: &str = "press enter, escape, tab, space, backspace, delete, up, down, left, right, home, end, pageup, pagedown, or one printable character";

const HEAD: &str = r#"(() => {
  try {
    const store = window[Symbol.for("kagan.browser")];
    const refs = store && store.refs ? store.refs : [];
    const missing = (ref) => ({ ok: false, code: "not-found", message: "ref " + ref + " is not on the page; take a fresh snapshot" });
    const refuse = (message) => ({ ok: false, code: "invalid", message: message });
    const ok = () => ({ ok: true, url: location.href, title: document.title || "" });
    const send = (element, type, options) => element.dispatchEvent(new (window.PointerEvent || MouseEvent)(type, options));
    const change = (element) => {
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const put = (element, value) => {
      const tag = element.tagName.toLowerCase();
      const proto = tag === "textarea" ? HTMLTextAreaElement.prototype : tag === "input" ? HTMLInputElement.prototype : null;
      const setter = proto && Object.getOwnPropertyDescriptor(proto, "value");
      if (setter && setter.set) setter.set.call(element, value); else element.value = value;
    };
"#;

const TAIL: &str = r#"
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#;

// A text action never relays the page's exception, which may quote the value it was given.
const TEXT_TAIL: &str = r#"
  } catch (error) {
    return { ok: false, code: "failed", message: "the page refused the text" };
  }
})()"#;

fn finish(body: &str) -> String {
    format!("{HEAD}{body}{TAIL}")
}

fn finish_text(body: &str) -> String {
    format!("{HEAD}{body}{TEXT_TAIL}")
}

// Embeds the text in the script as a JSON string, so a quote or newline cannot end it.
fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

pub(crate) fn script(action: &PageAction<'_>) -> Result<String, String> {
    Ok(match action {
        PageAction::Click { ref_id } => click(*ref_id),
        PageAction::Fill { ref_id, text } => fill(*ref_id, text),
        PageAction::Type { text } => type_text(text),
        PageAction::Press { key } => press(key)?,
        PageAction::Select { ref_id, option } => select(*ref_id, option),
        PageAction::Scroll { dy } => scroll(*dy),
    })
}

pub(super) fn click(ref_id: u32) -> String {
    let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    if (element.tagName === "INPUT" && (element.getAttribute("type") || "").toLowerCase() === "file") return refuse(__FILE__);
    element.focus({ preventScroll: true });
    const options = { bubbles: true, cancelable: true, composed: true };
    send(element, "pointerdown", options);
    element.dispatchEvent(new MouseEvent("mousedown", options));
    send(element, "pointerup", options);
    element.dispatchEvent(new MouseEvent("mouseup", options));
    element.dispatchEvent(new MouseEvent("click", options));
    return ok();
"#
    .replace("__REF__", &ref_id.to_string())
    .replace("__FILE__", &quoted(FILE_REFUSAL));
    finish(&body)
}

pub(crate) fn drag(from_ref: u32, to_ref: u32, side: DropSide) -> String {
    let share = match side {
        DropSide::Top => "0.125",
        DropSide::Middle => "0.5",
        DropSide::Bottom => "0.875",
    };
    let body = r#"
    const from = __FROM__;
    const to = __TO__;
    const source = refs[from - 1];
    const target = refs[to - 1];
    if (!source || !source.isConnected) return missing(from);
    if (!target || !target.isConnected) return missing(to);
    if (source.tagName === "INPUT" && (source.getAttribute("type") || "").toLowerCase() === "file") return refuse(__FILE__);
    const a = source.getBoundingClientRect();
    const b = target.getBoundingClientRect();
    const start = { x: a.left + a.width / 2, y: a.top + a.height / 2 };
    const end = { x: b.left + b.width / 2, y: b.top + b.height * __SHARE__ };
    const init = (x, y, buttons) => ({ bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y, button: 0, buttons: buttons, pointerId: 1, pointerType: "mouse", isPrimary: true });
    const pointer = (element, type, x, y, buttons) => send(element, type, init(x, y, buttons));
    const mouse = (element, type, x, y, buttons) => element.dispatchEvent(new MouseEvent(type, init(x, y, buttons)));
    pointer(source, "pointerdown", start.x, start.y, 1);
    mouse(source, "mousedown", start.x, start.y, 1);
    for (const fraction of [0.25, 0.5, 0.75, 1]) {
      const x = start.x + (end.x - start.x) * fraction;
      const y = start.y + (end.y - start.y) * fraction;
      const element = fraction === 1 ? target : document.elementFromPoint(x, y) || target;
      pointer(element, "pointermove", x, y, 1);
      mouse(element, "mousemove", x, y, 1);
    }
    if (source.draggable) {
      const transfer = typeof DataTransfer === "function" ? new DataTransfer() : null;
      const dragged = (type, x, y) => new DragEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y, dataTransfer: transfer });
      source.dispatchEvent(dragged("dragstart", start.x, start.y));
      target.dispatchEvent(dragged("dragenter", end.x, end.y));
      target.dispatchEvent(dragged("dragover", end.x, end.y));
      target.dispatchEvent(dragged("drop", end.x, end.y));
      source.dispatchEvent(dragged("dragend", end.x, end.y));
    }
    pointer(target, "pointerup", end.x, end.y, 0);
    mouse(target, "mouseup", end.x, end.y, 0);
    return ok();
"#
    .replace("__FROM__", &from_ref.to_string())
    .replace("__TO__", &to_ref.to_string())
    .replace("__SHARE__", share)
    .replace("__FILE__", &quoted(FILE_REFUSAL));
    finish(&body)
}

pub(super) fn fill(ref_id: u32, text: &str) -> String {
    let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    if (element.tagName === "INPUT" && (element.getAttribute("type") || "").toLowerCase() === "file") return refuse(__FILE__);
    element.focus({ preventScroll: true });
    if (element.isContentEditable) {
      document.execCommand("insertText", false, __TEXT__);
    } else {
      put(element, __TEXT__);
      change(element);
    }
    return ok();
"#
    .replace("__REF__", &ref_id.to_string())
    .replace("__FILE__", &quoted(FILE_REFUSAL))
    .replace("__TEXT__", &quoted(text));
    finish_text(&body)
}

pub(super) fn type_text(text: &str) -> String {
    let body = r#"
    const element = document.activeElement;
    if (!element) return ok();
    const text = __TEXT__;
    if (element.isContentEditable || element.tagName === "INPUT" || element.tagName === "TEXTAREA") {
      element.focus({ preventScroll: true });
      if (!document.execCommand("insertText", false, text) && (element.tagName === "INPUT" || element.tagName === "TEXTAREA")) {
        put(element, String(element.value == null ? "" : element.value) + text);
        change(element);
      }
    }
    return ok();
"#
    .replace("__TEXT__", &quoted(text));
    finish_text(&body)
}

pub(super) fn press(key: &str) -> Result<String, String> {
    let typed = if key == " " { key } else { key.trim() };
    let lower = typed.to_ascii_lowercase();
    let (key, code, key_code) = match lower.as_str() {
        "enter" => ("Enter".to_owned(), "Enter".to_owned(), 13),
        "escape" => ("Escape".to_owned(), "Escape".to_owned(), 27),
        "tab" => ("Tab".to_owned(), "Tab".to_owned(), 9),
        "space" => (" ".to_owned(), "Space".to_owned(), 32),
        "backspace" => ("Backspace".to_owned(), "Backspace".to_owned(), 8),
        "delete" => ("Delete".to_owned(), "Delete".to_owned(), 46),
        "up" | "arrowup" => ("ArrowUp".to_owned(), "ArrowUp".to_owned(), 38),
        "down" | "arrowdown" => ("ArrowDown".to_owned(), "ArrowDown".to_owned(), 40),
        "left" | "arrowleft" => ("ArrowLeft".to_owned(), "ArrowLeft".to_owned(), 37),
        "right" | "arrowright" => ("ArrowRight".to_owned(), "ArrowRight".to_owned(), 39),
        "home" => ("Home".to_owned(), "Home".to_owned(), 36),
        "end" => ("End".to_owned(), "End".to_owned(), 35),
        "pageup" => ("PageUp".to_owned(), "PageUp".to_owned(), 33),
        "pagedown" => ("PageDown".to_owned(), "PageDown".to_owned(), 34),
        _ => {
            let mut chars = typed.chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else {
                return Err(format!("unknown key {typed}; {KEYS}"));
            };
            if ch.is_control() {
                return Err(format!("unknown key {typed}; {KEYS}"));
            }
            let code = if ch.is_ascii_alphabetic() {
                format!("Key{}", ch.to_ascii_uppercase())
            } else if ch.is_ascii_digit() {
                format!("Digit{ch}")
            } else {
                String::new()
            };
            let key_code = ch.to_uppercase().next().map_or(0, |upper| upper as u32);
            (ch.to_string(), code, key_code)
        }
    };
    let body = r#"
    const element = document.activeElement || document.body;
    if (!element) return ok();
    const options = { bubbles: true, cancelable: true, composed: true, key: __KEY__, code: __CODE__, keyCode: __KEYCODE__, which: __KEYCODE__ };
    const down = new KeyboardEvent("keydown", options);
    element.dispatchEvent(down);
    const pressed = new KeyboardEvent("keypress", options);
    element.dispatchEvent(pressed);
    element.dispatchEvent(new KeyboardEvent("keyup", options));
    if (!down.defaultPrevented && !pressed.defaultPrevented && __KEY__ === "Tab") {
      const focusable = Array.from(document.querySelectorAll("a[href],button,input:not([type=hidden]),select,textarea,[tabindex]:not([tabindex='-1']),[contenteditable]"))
        .filter((item) => item.getClientRects().length > 0 && !item.disabled);
      const next = focusable[(focusable.indexOf(element) + 1) % focusable.length];
      if (next) next.focus();
    }
    if (!down.defaultPrevented && !pressed.defaultPrevented && __KEY__ === "Enter") {
      const tag = element.tagName;
      const form = element.form || element.closest("form");
      if (tag === "BUTTON" || (tag === "INPUT" && /^(submit|button)$/i.test(element.type || ""))) {
        element.click();
      } else if (tag === "INPUT" && form) {
        const submit = form.querySelector("button[type=submit],input[type=submit],button:not([type])");
        // A submit button runs validation and the submit event; `requestSubmit` does the same;
        // `submit` skips both, and is the fallback for macOS 11 and 12, whose WebKit predates it.
        if (submit) submit.click();
        else if (form.requestSubmit) form.requestSubmit();
        else form.submit();
      }
    }
    return ok();
"#
    .replace("__KEY__", &quoted(&key))
    .replace("__CODE__", &quoted(&code))
    .replace("__KEYCODE__", &key_code.to_string());
    Ok(finish(&body))
}

pub(super) fn select(ref_id: u32, option: &str) -> String {
    let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    if (element.tagName !== "SELECT") return refuse("ref " + ref + " is not a select");
    const options = Array.from(element.options);
    const option = options.find((item) => item.value === __OPTION__ || (item.label || item.text) === __OPTION__);
    if (!option) {
      const labels = options.slice(0, 10).map((item) => item.label || item.text);
      return refuse("no option " + __OPTION__ + "; choose one of: " + labels.join(", "));
    }
    element.value = option.value;
    change(element);
    return ok();
"#
    .replace("__REF__", &ref_id.to_string())
    .replace("__OPTION__", &quoted(option));
    finish(&body)
}

pub(super) fn scroll(dy: f32) -> String {
    let dy = if dy.is_finite() {
        dy.to_string()
    } else {
        "0".to_owned()
    };
    let body = r#"
    window.scrollBy({ top: __DY__, left: 0, behavior: "instant" });
    return ok();
"#
    .replace("__DY__", &dy);
    finish(&body)
}

#[cfg(test)]
mod tests;
