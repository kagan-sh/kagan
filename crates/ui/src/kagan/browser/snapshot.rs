use kg_domain::{BrowserConsoleEntry, BrowserControl, BrowserSnapshot, OpError};
use serde::Deserialize;

use super::act;

mod diff;
pub(crate) use diff::incremental;

pub(crate) const UNREADABLE: &str = "the page could not be read; take the page over or try again";

const CONSOLE_ENTRIES_MAX: usize = 200;
const CONSOLE_MESSAGE_MAX: usize = 2000;

#[derive(Deserialize)]
struct Wire {
    ok: bool,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    ready: bool,
    #[serde(default)]
    controls: Vec<WireControl>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    entries: Vec<BrowserConsoleEntry>,
    #[serde(default)]
    json: Option<String>,
}

#[derive(Deserialize)]
struct WireControl {
    #[serde(rename = "ref")]
    ref_id: u32,
    role: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    secret: bool,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    checked: Option<bool>,
}

fn wire(raw: &str) -> Result<Wire, OpError> {
    if raw.trim().is_empty() {
        return Err(OpError::Failed(UNREADABLE.into()));
    }
    serde_json::from_str(raw).map_err(|_| OpError::Failed(UNREADABLE.into()))
}

fn answered(raw: &str) -> Result<Wire, OpError> {
    let wire = wire(raw)?;
    if wire.ok {
        return Ok(wire);
    }
    let message = wire.message.unwrap_or_else(|| UNREADABLE.into());
    Err(match wire.code.as_deref() {
        Some("not-found") => OpError::NotFound(message),
        Some("invalid") => OpError::Invalid(message),
        _ => OpError::Failed(message),
    })
}

pub(crate) fn parse_info(raw: &str) -> Result<(String, String, bool), OpError> {
    let wire = answered(raw)?;
    Ok((wire.url, wire.title, wire.ready))
}

pub(crate) fn parse_snapshot(raw: &str) -> Result<BrowserSnapshot, OpError> {
    let wire = answered(raw)?;
    let controls = wire
        .controls
        .into_iter()
        .map(|control| {
            // A page sets its own role, so the script marks a password input by its type;
            // the host drops the value when the type or the role says password.
            let password = control.secret || control.role == "password";
            BrowserControl {
                ref_id: control.ref_id,
                role: control.role,
                name: control.name,
                context: control
                    .context
                    .map(|context| context.trim().to_owned())
                    .filter(|context| !context.is_empty()),
                value: control.value.filter(|_| !password),
                focused: control.focused,
                disabled: control.disabled,
                checked: control.checked,
            }
        })
        .collect();
    Ok(BrowserSnapshot {
        url: wire.url,
        title: wire.title,
        controls,
        text: wire.text,
        truncated: wire.truncated,
    })
}

pub(crate) fn parse_console(raw: &str) -> Result<Vec<BrowserConsoleEntry>, OpError> {
    let wire = answered(raw)?;
    let skip = wire.entries.len().saturating_sub(CONSOLE_ENTRIES_MAX);
    Ok(wire
        .entries
        .into_iter()
        .skip(skip)
        .map(|entry| BrowserConsoleEntry {
            level: entry.level,
            message: clip_message(&entry.message),
        })
        .collect())
}

fn clip_message(message: &str) -> String {
    if message.chars().count() <= CONSOLE_MESSAGE_MAX {
        return message.to_owned();
    }
    let mut text: String = message.chars().take(CONSOLE_MESSAGE_MAX).collect();
    text.push('\u{2026}');
    text
}

pub(crate) fn parse_eval(raw: &str) -> Result<serde_json::Value, OpError> {
    let wire = answered(raw)?;
    let json = wire
        .json
        .ok_or_else(|| OpError::Failed(UNREADABLE.into()))?;
    if json.len() > act::EVAL_MAX {
        return Err(OpError::Failed(act::EVAL_TOO_LARGE.into()));
    }
    serde_json::from_str(&json).map_err(|_| OpError::Failed(UNREADABLE.into()))
}

pub(super) const INFO: &str = r#"(() => {
  try {
    return { ok: true, url: location.href, title: document.title || "", ready: document.readyState === "complete" };
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#;

pub(crate) const SNAPSHOT: &str = r#"(() => {
  const LIMIT = { controls: 300, name: 120, context: 80, value: 200, text: 8192, json: 24576 };
  const flat = (text) => String(text == null ? "" : text).replace(/\s+/g, " ").trim();
  const clip = (text, limit) => {
    const value = flat(text);
    return value.length > limit ? value.slice(0, limit) + "\u2026" : value;
  };
  const marker = (count) => "\u2026 " + count + " more controls not shown";
  const size = (value) => new TextEncoder().encode(JSON.stringify(value)).length;
  try {
    const store = window[Symbol.for("kagan.browser")] || (window[Symbol.for("kagan.browser")] = { refs: [] });
    const refs = [];
    store.refs = refs;
    const nameOf = (element) => {
      const aria = (element.getAttribute("aria-label") || "").trim();
      if (aria) return aria;
      const labelled = (element.getAttribute("aria-labelledby") || "").split(/\s+/).filter(Boolean)
        .map((id) => { const node = document.getElementById(id); return node ? (node.innerText || node.textContent || "") : ""; })
        .join(" ");
      if (labelled.trim()) return labelled;
      if (element.labels && element.labels.length) {
        const labels = Array.from(element.labels).map((label) => label.innerText || label.textContent || "").join(" ");
        if (labels.trim()) return labels;
      }
      for (const attribute of ["alt", "title", "placeholder"]) {
        const value = (element.getAttribute(attribute) || "").trim();
        if (value) return value;
      }
      return element.innerText || element.textContent || "";
    };
    const roleOf = (element) => {
      const explicit = (element.getAttribute("role") || "").trim();
      if (explicit) return explicit.split(/\s+/)[0];
      const tag = element.tagName.toLowerCase();
      if (tag === "a") return "link";
      if (tag === "button" || tag === "summary") return "button";
      if (tag === "select") return "combobox";
      if (tag === "textarea" || element.isContentEditable) return "textbox";
      if (tag === "iframe") return "iframe";
      if (/^h[1-6]$/.test(tag)) return "heading";
      if (tag === "input") {
        const type = (element.getAttribute("type") || "text").toLowerCase();
        const roles = { checkbox: "checkbox", radio: "radio", range: "slider", file: "file", password: "password", submit: "button", reset: "button", button: "button" };
        return roles[type] || "textbox";
      }
      return "generic";
    };
    // A password field is found by its input type, so an explicit role cannot make it readable.
    const secretOf = (element) =>
      element.tagName.toLowerCase() === "input" && (element.getAttribute("type") || "").toLowerCase() === "password";
    const valueOf = (element, role, secret) => {
      if (secret || role === "password" || role === "file") return null;
      const tag = element.tagName.toLowerCase();
      if (tag === "select") {
        const option = element.options[element.selectedIndex];
        return option ? clip(option.label || option.text || "", LIMIT.value) : null;
      }
      if (tag === "input") {
        const type = (element.type || "text").toLowerCase();
        if (type === "checkbox" || type === "radio") return null;
        return element.value == null ? null : clip(element.value, LIMIT.value);
      }
      if (tag === "textarea") return element.value == null ? null : clip(element.value, LIMIT.value);
      if (element.isContentEditable) return clip(element.innerText, LIMIT.value);
      return null;
    };
    const checkedOf = (element, role) => {
      const aria = element.getAttribute("aria-checked");
      if (aria === "true") return true;
      if (aria === "false") return false;
      if (role !== "checkbox" && role !== "radio" && role !== "switch") return null;
      return typeof element.checked === "boolean" ? element.checked : null;
    };
    const selector = "a[href],button,input,select,textarea,summary,iframe,[contenteditable],[tabindex],[role],h1,h2,h3,h4,h5,h6";
    const found = [];
    for (const element of document.querySelectorAll(selector)) {
      const tag = element.tagName.toLowerCase();
      if (tag === "input" && (element.getAttribute("type") || "").toLowerCase() === "hidden") continue;
      if (element.getAttribute("aria-hidden") === "true") continue;
      if (element.getClientRects().length === 0) continue;
      found.push(element);
    }
    let cut = Math.max(0, found.length - LIMIT.controls);
    const shown = found.slice(0, LIMIT.controls);
    const names = new Map();
    const nameFor = (element) => {
      if (!names.has(element)) names.set(element, clip(nameOf(element), LIMIT.name));
      return names.get(element);
    };
    const counts = new Map();
    for (const element of shown) {
      const name = nameFor(element);
      if (name) counts.set(name, (counts.get(name) || 0) + 1);
    }
    const landmarkRoles = new Set(["main", "navigation", "banner", "contentinfo", "complementary", "form", "region", "search", "dialog"]);
    const landmarkHint = (node) => {
      const labelledBy = (node.getAttribute("aria-labelledby") || "").split(/\s+/).filter(Boolean)
        .map((id) => { const target = document.getElementById(id); return target ? (target.innerText || target.textContent || "") : ""; })
        .join(" ");
      const label = clip(node.getAttribute("aria-label") || labelledBy, LIMIT.context);
      if (label) return label;
      const role = (node.getAttribute("role") || "").trim().split(/\s+/)[0].toLowerCase();
      const tag = node.tagName.toLowerCase();
      if (landmarkRoles.has(role)) return role;
      const tags = { main: "main", nav: "navigation", header: "banner", footer: "contentinfo", aside: "complementary", form: "form", dialog: "dialog" };
      if (tags[tag]) return tags[tag];
      if (tag === "section" && (node.getAttribute("aria-label") || node.getAttribute("aria-labelledby"))) return "region";
      return "";
    };
    const headingHint = (node) => {
      const tag = node.tagName.toLowerCase();
      const role = (node.getAttribute("role") || "").trim().toLowerCase();
      if (!/^h[1-6]$/.test(tag) && role !== "heading") return "";
      return clip(node.innerText || node.textContent || "", LIMIT.context);
    };
    const contextOf = (element) => {
      const parts = [];
      const add = (value) => {
        const text = clip(value, LIMIT.context);
        if (text && !parts.includes(text)) parts.push(text);
      };
      let node = element;
      for (let depth = 0; node && depth < 6; depth++) {
        let sibling = node.previousElementSibling;
        while (sibling) {
          const heading = headingHint(sibling);
          if (heading) { add(heading); break; }
          sibling = sibling.previousElementSibling;
        }
        if (parts.length) break;
        node = node.parentElement;
      }
      let ancestor = element.parentElement;
      for (let depth = 0; ancestor && depth < 6; depth++) {
        const hint = landmarkHint(ancestor);
        if (hint && hint !== nameFor(element)) { add(hint); break; }
        ancestor = ancestor.parentElement;
      }
      return clip(parts.join(" / "), LIMIT.context);
    };
    const controls = shown.map((element, index) => {
      const role = roleOf(element);
      const secret = secretOf(element);
      const name = nameFor(element);
      const context = (counts.get(name) || 0) > 1 ? contextOf(element) : "";
      refs.push(element);
      return {
        ref: index + 1,
        role,
        name: role === "iframe" ? name + " (not inspected)" : name,
        context: context || null,
        value: valueOf(element, role, secret),
        secret,
        focused: document.activeElement === element,
        disabled: Boolean(element.disabled) || element.getAttribute("aria-disabled") === "true",
        checked: checkedOf(element, role),
      };
    });
    const redundant = new Set();
    for (const element of shown) {
      const role = roleOf(element);
      if (role === "iframe" || role === "generic") continue;
      if (element.children && element.children.length > 0) continue;
      const text = flat(element.innerText || element.textContent || "");
      if (text && text === nameFor(element)) redundant.add(element);
    }
    const walkText = (node) => {
      if (!node) return "";
      if (node.nodeType === 3) return node.nodeValue || "";
      if (node.nodeType !== 1) return "";
      const tag = node.tagName.toLowerCase();
      if (tag === "script" || tag === "style" || tag === "noscript" || tag === "template") return "";
      if (node.getAttribute("aria-hidden") === "true") return "";
      if (typeof node.getClientRects === "function" && node.getClientRects().length === 0) return "";
      if (redundant.has(node)) return "";
      const children = Array.from(node.childNodes || []);
      if (!children.length) return node.innerText || node.textContent || "";
      return children.map((child) => walkText(child)).join(" ");
    };
    const body = document.body;
    const raw = body
      ? flat(body.childNodes && body.childNodes.length ? walkText(body) : (body.innerText || body.textContent || ""))
      : "";
    let text = raw.slice(0, LIMIT.text);
    const result = { ok: true, url: location.href, title: document.title || "", controls, text, truncated: cut > 0 || raw.length > LIMIT.text };
    let shortened = false;
    while (size(result) > LIMIT.json) {
      if (result.text.length > 0) {
        result.text = result.text.slice(0, Math.floor(result.text.length / 2));
        shortened = true;
      } else if (result.controls.length > 0) {
        result.controls.pop();
        cut += 1;
      } else {
        result.title = "";
        break;
      }
      result.truncated = true;
    }
    if (cut > 0 || shortened) {
      result.truncated = true;
      for (;;) {
        const suffix = cut > 0 ? marker(cut) : "\u2026 text cut at the size limit";
        const next = (result.text ? result.text + "\n" : "") + suffix;
        if (size({ ...result, text: next }) <= LIMIT.json) {
          result.text = next;
          break;
        }
        if (result.text.length > 0) {
          result.text = result.text.slice(0, Math.floor(result.text.length / 2));
        } else if (result.controls.length > 0) {
          result.controls.pop();
          cut += 1;
        } else {
          result.text = suffix;
          break;
        }
      }
    }
    return result;
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#;

#[cfg(test)]
mod tests;
