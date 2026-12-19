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

pub(crate) fn event_from_ipc(body: &str) -> Option<BrowserEvent> {
    (body.trim() == "kagan:passkey-blocked").then_some(BrowserEvent::PasskeyBlocked)
}
