use std::{cell::RefCell, fs, path::Path, rc::Rc, time::Duration};

use tempfile::TempDir;

use crate::{CallId, HostModule, HostModules, Limits, Script, Value};

pub(super) struct Probe {
    module: HostModule,
}

impl Probe {
    pub(super) fn new() -> (Self, Rc<RefCell<Vec<String>>>) {
        let records = Rc::new(RefCell::new(Vec::new()));
        let sink = records.clone();
        let module = HostModule::new("probe").function("record", move |args| {
            sink.borrow_mut().push(args.string(0)?.to_owned());
            Ok(Value::Null)
        });
        (Self { module }, records)
    }

    pub(super) fn modules(&self) -> HostModules {
        HostModules::new().module(self.module.clone())
    }
}

pub(super) fn limits() -> Limits {
    Limits::default()
}

pub(super) fn short_load() -> Limits {
    Limits {
        load: Duration::from_millis(30),
        ..Limits::default()
    }
}

pub(super) fn short_slice() -> Limits {
    Limits {
        slice: Duration::from_millis(30),
        ..Limits::default()
    }
}

#[derive(Default, Clone)]
pub(super) struct CallLog(Rc<RefCell<Vec<CallId>>>);

impl CallLog {
    pub(super) fn push(&self, id: CallId) {
        self.0.borrow_mut().push(id);
    }

    pub(super) fn take(&self) -> Vec<CallId> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

pub(super) fn job_module(calls: CallLog) -> HostModule {
    HostModule::new("jobs").async_function("next", move |_args, call| {
        calls.push(call);
        Ok(())
    })
}

pub(super) fn json(text: &str) -> Value {
    let value: serde_json::Value = serde_json::from_str(text).expect("valid JSON fixture");
    value.into()
}

pub(super) fn write_root(files: &[(&str, &str)]) -> TempDir {
    let root = tempfile::tempdir().expect("temp root");
    for (name, contents) in files {
        let path = root.path().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent folder");
        }
        fs::write(path, contents).expect("write fixture");
    }
    root
}

pub(super) fn load_job(probe: &Probe, calls: &CallLog, source: &str) -> (TempDir, Script) {
    load(
        &[("main.js", source)],
        probe.modules().module(job_module(calls.clone())),
        limits(),
    )
    .expect("load")
}

pub(super) fn loading_job(source: &str) -> (TempDir, Script, CallLog, Rc<RefCell<Vec<String>>>) {
    let (probe, records) = Probe::new();
    let calls = CallLog::default();
    let (root, script) = load_job(&probe, &calls, source);
    (root, script, calls, records)
}

pub(super) fn load(
    files: &[(&str, &str)],
    modules: HostModules,
    limits: Limits,
) -> Result<(TempDir, Script), crate::ScriptError> {
    let root = write_root(files);
    let script = Script::load(root.path(), "main.js", modules, limits)?;
    Ok((root, script))
}

pub(super) fn load_at(
    root: &Path,
    entry: &str,
    modules: HostModules,
    limits: Limits,
) -> Result<Script, crate::ScriptError> {
    Script::load(root, entry, modules, limits)
}

pub(super) const EMPTY_SHA256_HEX: &str =
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
pub(super) const EMPTY_SHA256_BASE64: &str = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";

pub(super) fn crypto_probe(header: &str, prefix: &str) -> String {
    format!(
        r#"
import {{ record }} from "probe";
{header}
const bytes = crypto.randomBytes(8);
const uuid = crypto.randomUUID();
const filled = new Uint8Array(4);
const same = crypto.getRandomValues(filled) === filled;
const empty = crypto.createHash("sha256").update("").digest("hex");
const base64 = crypto.createHash("sha256").update("").digest("base64");
record([
{prefix}  bytes instanceof Uint8Array,
  bytes.length,
  /^[0-9a-f]{{8}}-[0-9a-f]{{4}}-4[0-9a-f]{{3}}-[89ab][0-9a-f]{{3}}-[0-9a-f]{{12}}$/.test(uuid),
  same,
  filled.length,
  empty,
  base64,
].join("|"));
"#
    )
}
