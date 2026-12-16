use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::rc::Rc;

use cap_std::fs::OpenOptions;
use kg_domain::PluginId;
use kg_script::{HostGlobal, HostModules};

use crate::files::{self, Root};
use crate::module::{HostError, HostValue};

const FILE: &str = ".local-storage.json";
const TEMP: &str = ".local-storage.json.tmp";
const CAP: usize = 1024 * 1024;

struct Storage {
    root: Result<Root, String>,
    values: Option<BTreeMap<String, String>>,
}

impl Storage {
    fn load(&mut self) -> Result<&BTreeMap<String, String>, String> {
        if self.values.is_none() {
            let root = self.root.as_ref().map_err(Clone::clone)?;
            let values = match root.dir.open(FILE) {
                Ok(mut file) => {
                    let size = file
                        .metadata()
                        .map_err(|error| format!("cannot read {FILE}: {error}"))?
                        .len();
                    if size > CAP as u64 {
                        return Err(format!("{FILE} is over the {CAP}-byte limit"));
                    }
                    let mut bytes = Vec::new();
                    std::io::Read::by_ref(&mut file)
                        .take(CAP as u64 + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|error| format!("cannot read {FILE}: {error}"))?;
                    if bytes.len() > CAP {
                        return Err(format!("{FILE} is over the {CAP}-byte limit"));
                    }
                    let parsed: BTreeMap<String, serde_json::Value> =
                        serde_json::from_slice(&bytes)
                            .map_err(|error| format!("{FILE} is not valid JSON: {error}"))?;
                    parsed
                        .into_iter()
                        .map(|(key, value)| {
                            let text = match value {
                                serde_json::Value::String(text) => text,
                                other => other.to_string(),
                            };
                            (key, text)
                        })
                        .collect()
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
                Err(error) => return Err(format!("cannot read {FILE}: {error}")),
            };
            self.values = Some(values);
        }
        self.values
            .as_ref()
            .ok_or_else(|| "localStorage is not loaded".to_owned())
    }

    fn persist(&self, values: &BTreeMap<String, String>) -> Result<(), String> {
        let root = self.root.as_ref().map_err(Clone::clone)?;
        let bytes =
            serde_json::to_vec(values).map_err(|error| format!("cannot encode {FILE}: {error}"))?;
        if bytes.len() > CAP {
            return Err(format!(
                "localStorage is {} bytes, over the {CAP}-byte limit",
                bytes.len()
            ));
        }
        persist_bytes(root, &bytes, |file, bytes| {
            file.write_all(bytes)?;
            file.flush()
        })
    }

    fn get(&mut self, key: &str) -> Result<Option<String>, String> {
        Ok(self.load()?.get(key).cloned())
    }

    fn set(&mut self, key: String, value: String) -> Result<(), String> {
        if value.len() > CAP {
            return Err(format!(
                "localStorage value is {} bytes, over the {CAP}-byte limit",
                value.len()
            ));
        }
        let mut next = self.load()?.clone();
        next.insert(key, value);
        let bytes =
            serde_json::to_vec(&next).map_err(|error| format!("cannot encode {FILE}: {error}"))?;
        if bytes.len() > CAP {
            return Err(format!(
                "localStorage is {} bytes, over the {CAP}-byte limit",
                bytes.len()
            ));
        }
        self.persist(&next)?;
        self.values = Some(next);
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Result<(), String> {
        let mut next = self.load()?.clone();
        if next.remove(key).is_some() {
            self.persist(&next)?;
            self.values = Some(next);
        }
        Ok(())
    }

    fn clear(&mut self) -> Result<(), String> {
        let next = BTreeMap::new();
        self.persist(&next)?;
        self.values = Some(next);
        Ok(())
    }
}

fn persist_bytes(
    root: &Root,
    bytes: &[u8],
    write: impl FnOnce(&mut cap_std::fs::File, &[u8]) -> std::io::Result<()>,
) -> Result<(), String> {
    let _ = root.dir.remove_file(TEMP);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = root
        .dir
        .open_with(TEMP, &options)
        .map_err(|error| format!("cannot write {FILE}: {error}"))?;
    let written = write(&mut file, bytes);
    drop(file);
    if let Err(error) = written {
        let _ = root.dir.remove_file(TEMP);
        return Err(format!("cannot write {FILE}: {error}"));
    }
    if let Err(error) = root.dir.rename(TEMP, &root.dir, FILE) {
        let _ = root.dir.remove_file(TEMP);
        return Err(format!("cannot write {FILE}: {error}"));
    }
    Ok(())
}

pub(crate) fn install(
    modules: HostModules,
    data: &Path,
    id: &PluginId,
    secrets: &crate::secret::Store,
) -> HostModules {
    let root = files::hold(data).map_err(|error| {
        secrets.note(id, crate::log::Level::Error, &error.to_string());
        error.to_string()
    });
    let storage = Rc::new(RefCell::new(Storage { root, values: None }));
    let get_storage = storage.clone();
    let set_storage = storage.clone();
    let remove_storage = storage.clone();
    let clear_storage = storage;
    modules.global_object(
        HostGlobal::new("localStorage")
            .function("getItem", move |args| {
                let key = args.string(0)?.to_owned();
                let value = get_storage.borrow_mut().get(&key).map_err(HostError::new)?;
                Ok(value.map_or(HostValue::Null, HostValue::Str))
            })
            .function("setItem", move |args| {
                let key = args.string(0)?.to_owned();
                let value = args.string(1)?.to_owned();
                set_storage
                    .borrow_mut()
                    .set(key, value)
                    .map_err(HostError::new)?;
                Ok(HostValue::Null)
            })
            .function("removeItem", move |args| {
                let key = args.string(0)?.to_owned();
                remove_storage
                    .borrow_mut()
                    .remove(&key)
                    .map_err(HostError::new)?;
                Ok(HostValue::Null)
            })
            .function("clear", move |_| {
                clear_storage.borrow_mut().clear().map_err(HostError::new)?;
                Ok(HostValue::Null)
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_error_removes_the_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = files::hold(&data).unwrap();
        let error = persist_bytes(&root, b"{}", |_, _| Err(std::io::Error::other("disk full")))
            .unwrap_err();
        assert!(error.contains("disk full"), "{error}");
        let left: Vec<_> = std::fs::read_dir(&data)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(left.is_empty(), "temp file left behind: {left:?}");
    }
}
