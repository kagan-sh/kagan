#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserEvent {
    Navigated,
    PasskeyBlocked,
}

pub(crate) const PASSKEY_SCRIPT: &str = r#"(() => {
  try {
    const credentials = navigator.credentials;
    if (!credentials) return;
    const report = () => {
      try {
        if (window.ipc && typeof window.ipc.postMessage === "function") {
          window.ipc.postMessage("kagan:passkey-blocked");
        }
      } catch (_) {}
    };
    const proto = window.CredentialsContainer && window.CredentialsContainer.prototype;
    const target = proto || credentials;
    for (const method of ["get", "create"]) {
      const original = credentials[method];
      if (typeof original !== "function") continue;
      const wrapped = function (options) {
        const publicKey = options && options.publicKey;
        if (!publicKey) return original.apply(this, arguments);
        let result;
        try {
          result = original.apply(this, arguments);
        } catch (error) {
          report();
          throw error;
        }
        if (result && typeof result.then === "function") {
          return result.then(
            (value) => value,
            (error) => {
              report();
              throw error;
            }
          );
        }
        return result;
      };
      try {
        Object.defineProperty(target, method, {
          value: wrapped,
          configurable: true,
          writable: true,
        });
      } catch (_) {
        if (target !== credentials) {
          try {
            Object.defineProperty(credentials, method, {
              value: wrapped,
              configurable: true,
              writable: true,
            });
          } catch (_) {}
        }
      }
    }
  } catch (_) {}
})();"#;

pub(crate) const CONSOLE_SCRIPT: &str = r#"(() => {
  try {
    const key = Symbol.for("kagan.browser.console");
    if (window[key]) return;
    const MAX_ENTRIES = 200;
    const MAX_TEXT = 2000;
    const entries = [];
    const text = (value) => {
      try {
        if (typeof value === "string") return value;
        if (value instanceof Error) return value.stack || value.message || String(value);
        const json = JSON.stringify(value);
        return json === undefined ? String(value) : json;
      } catch (_) {
        try { return String(value); } catch (_) { return "[unprintable]"; }
      }
    };
    const clip = (value) => {
      const whole = String(value == null ? "" : value);
      return whole.length > MAX_TEXT ? whole.slice(0, MAX_TEXT) + "\u2026" : whole;
    };
    const push = (level, values) => {
      try {
        const message = clip(Array.from(values).map(text).join(" "));
        entries.push({ level, message });
        if (entries.length > MAX_ENTRIES) entries.splice(0, entries.length - MAX_ENTRIES);
      } catch (_) {}
    };
    for (const level of ["log", "info", "warn", "error"]) {
      try {
        const original = console[level];
        if (typeof original !== "function") continue;
        console[level] = function (...values) {
          push(level, values);
          return original.apply(console, values);
        };
      } catch (_) {}
    }
    let chained = window.onerror;
    const onerror = function (message, source, line, column, error) {
      try {
        const where = source ? " (" + source + ":" + (line || 0) + ":" + (column || 0) + ")" : "";
        const detail = error ? text(error) : String(message == null ? "" : message);
        push("error", [detail + where]);
      } catch (_) {}
      if (typeof chained === "function") return chained.apply(this, arguments);
      return false;
    };
    try {
      Object.defineProperty(window, "onerror", {
        configurable: true,
        get: function () { return onerror; },
        set: function (next) { chained = next; },
      });
    } catch (_) {
      window.onerror = onerror;
    }
    window.addEventListener("unhandledrejection", function (event) {
      let detail = "unhandled rejection";
      try {
        if (event && event.reason !== undefined) detail = text(event.reason);
      } catch (_) {}
      push("error", ["unhandled rejection: " + detail]);
    });
    Object.defineProperty(window, key, {
      value: { entries, clear: function () { entries.length = 0; } },
      configurable: false,
    });
  } catch (_) {}
})();"#;

pub(crate) fn event_from_ipc(body: &str) -> Option<BrowserEvent> {
    (body.trim() == "kagan:passkey-blocked").then_some(BrowserEvent::PasskeyBlocked)
}
