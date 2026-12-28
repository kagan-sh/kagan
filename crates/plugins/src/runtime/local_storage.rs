use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kg_domain::PluginId;
use kg_script::{HostGlobal, HostModules};

use crate::module::{HostError, HostValue};
use crate::runtime::atomic::write_atomic;
use crate::runtime::fs::roots::Root;
use crate::runtime::tasks::with_live;

const FILE: &str = ".local-storage.json";
const CAP: usize = 1024 * 1024;

struct Storage {
    root: Result<Arc<Root>, String>,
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

    fn persist_bytes(root: &Result<Arc<Root>, String>, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > CAP {
            return Err(format!(
                "localStorage is {} bytes, over the {CAP}-byte limit",
                bytes.len()
            ));
        }
        let root = root.as_ref().map_err(Clone::clone)?;
        write_atomic(
            &root.dir,
            Path::new(FILE),
            |file| {
                file.write_all(bytes)
                    .and_then(|()| file.flush())
                    .map_err(|error| format!("cannot write {FILE}: {error}"))
            },
            |_, error| format!("cannot write {FILE}: {error}"),
        )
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
        self.load()?;
        let Some(values) = self.values.as_mut() else {
            return Err("localStorage is not loaded".to_owned());
        };
        if values.get(&key) == Some(&value) {
            return Ok(());
        }
        let previous = values.insert(key.clone(), value);
        let bytes = match serde_json::to_vec(values) {
            Ok(bytes) => bytes,
            Err(error) => {
                if let Some(old) = previous {
                    values.insert(key, old);
                } else {
                    values.remove(&key);
                }
                return Err(format!("cannot encode {FILE}: {error}"));
            }
        };
        if let Err(error) = Self::persist_bytes(&self.root, &bytes) {
            if let Some(old) = previous {
                values.insert(key, old);
            } else {
                values.remove(&key);
            }
            return Err(error);
        }
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Result<(), String> {
        self.load()?;
        let Some(values) = self.values.as_mut() else {
            return Err("localStorage is not loaded".to_owned());
        };
        let Some(previous) = values.remove(key) else {
            return Ok(());
        };
        let result = serde_json::to_vec(values)
            .map_err(|error| format!("cannot encode {FILE}: {error}"))
            .and_then(|bytes| Self::persist_bytes(&self.root, &bytes));
        if let Err(error) = result {
            values.insert(key.to_owned(), previous);
            return Err(error);
        }
        Ok(())
    }

    fn clear(&mut self) -> Result<(), String> {
        let next = BTreeMap::new();
        let bytes =
            serde_json::to_vec(&next).map_err(|error| format!("cannot encode {FILE}: {error}"))?;
        Self::persist_bytes(&self.root, &bytes)?;
        self.values = Some(next);
        Ok(())
    }
}

pub(crate) fn install(
    modules: HostModules,
    root: Result<Arc<Root>, String>,
    id: &PluginId,
    generation: u64,
) -> HostModules {
    let storage = Rc::new(RefCell::new(Storage { root, values: None }));
    let get_storage = storage.clone();
    let set_storage = storage.clone();
    let remove_storage = storage.clone();
    let clear_storage = storage;
    let target = id.clone();
    modules.global_object(
        HostGlobal::new("localStorage")
            .function("getItem", {
                let target = target.clone();
                move |args| {
                    with_live(&target, generation, || {
                        let key = args.string(0)?.to_owned();
                        let value = get_storage.borrow_mut().get(&key).map_err(HostError::new)?;
                        Ok(value.map_or(HostValue::Null, HostValue::Str))
                    })?
                }
            })
            .function("setItem", {
                let target = target.clone();
                move |args| {
                    with_live(&target, generation, || {
                        let key = args.string(0)?.to_owned();
                        let value = args.string(1)?.to_owned();
                        set_storage
                            .borrow_mut()
                            .set(key, value)
                            .map_err(HostError::new)?;
                        Ok(HostValue::Null)
                    })?
                }
            })
            .function("removeItem", {
                let target = target.clone();
                move |args| {
                    with_live(&target, generation, || {
                        let key = args.string(0)?.to_owned();
                        remove_storage
                            .borrow_mut()
                            .remove(&key)
                            .map_err(HostError::new)?;
                        Ok(HostValue::Null)
                    })?
                }
            })
            .function("clear", move |_| {
                with_live(&target, generation, || {
                    clear_storage.borrow_mut().clear().map_err(HostError::new)?;
                    Ok(HostValue::Null)
                })?
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::atomic::AtomicStage;
    use crate::runtime::fs::roots as files;

    #[test]
    fn a_write_error_removes_the_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = files::hold(&data).unwrap();
        let error = write_atomic(
            &root.dir,
            Path::new(FILE),
            |_| Err::<(), _>(std::io::Error::other("disk full")),
            |stage, error| match stage {
                AtomicStage::Create | AtomicStage::Rename => error,
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("disk full"), "{error}");
        let left: Vec<_> = std::fs::read_dir(&data)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(left.is_empty(), "temp file left behind: {left:?}");
    }

    #[cfg(unix)]
    #[test]
    fn setting_the_same_value_does_not_rewrite_the_file() {
        use std::os::unix::fs::MetadataExt as _;

        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let root = Arc::new(files::hold(&data).unwrap());
        let mut storage = Storage {
            root: Ok(root),
            values: None,
        };
        storage.set("key".into(), "value".into()).unwrap();
        let path = data.join(FILE);
        let before = std::fs::metadata(&path).unwrap();
        storage.set("key".into(), "value".into()).unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(before.ino(), after.ino(), "unchanged set rewrote the file");
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
    }
}
