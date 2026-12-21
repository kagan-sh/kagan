use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use kg_domain::{LogCounts, OpError, PluginId};

use crate::Result;

pub(crate) const LIMIT: u64 = 10 * 1024 * 1024;
const LOG_QUEUE: usize = 64;
const LOG_QUEUE_BYTES: usize = 1024 * 1024;
const TAIL: u64 = 64 * 1024;
static WRITER: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl std::str::FromStr for Level {
    type Err = OpError;

    fn from_str(level: &str) -> Result<Self> {
        match level {
            "debug" => Ok(Self::Debug),
            "info" => Ok(Self::Info),
            "warn" => Ok(Self::Warn),
            "error" => Ok(Self::Error),
            _ => Err(OpError::Invalid(format!("unknown log level {level:?}"))),
        }
    }
}

pub(crate) fn log(data_dir: &Path, id: &PluginId, level: Level, message: &str) -> Result<()> {
    let directory = kg_core::plugin_dir(data_dir, id);
    kg_core::private_data_folder(&directory)?;
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| OpError::Failed(error.to_string()))?
        .as_millis();
    let mut line =
        serde_json::to_vec(&serde_json::json!({ "at": at, "level": level, "message": message }))?;
    line.push(b'\n');
    let size = u64::try_from(line.len()).map_err(|error| OpError::Failed(error.to_string()))?;
    if size > LIMIT {
        return Err(OpError::Invalid("log record exceeds 10 MiB".into()));
    }
    let _writer = WRITER
        .lock()
        .map_err(|error| OpError::Failed(error.to_string()))?;
    let path = kg_core::plugin_log_file(data_dir, id);
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.len() + size > LIMIT => {
            let previous = directory.join("logs.1.jsonl");
            match std::fs::remove_file(&previous) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            std::fs::rename(&path, previous)?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&line)?;
    Ok(())
}

#[derive(serde::Deserialize)]
struct Entry {
    level: Level,
}

pub(crate) fn counts(data_dir: &Path, id: &PluginId) -> LogCounts {
    let mut file = match std::fs::File::open(kg_core::plugin_log_file(data_dir, id)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return LogCounts::Missing,
        Err(_) => return LogCounts::Unreadable,
    };
    let len = file.metadata().map_or(0, |data| data.len());
    let start = len.saturating_sub(TAIL);
    if start > 0 && std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(start)).is_err() {
        return LogCounts::Unreadable;
    }
    let mut bytes = Vec::new();
    if std::io::Read::read_to_end(&mut file, &mut bytes).is_err() {
        return LogCounts::Unreadable;
    }
    let text = String::from_utf8_lossy(&bytes);
    let (mut warn, mut error) = (0u32, 0u32);
    for line in text.lines() {
        match serde_json::from_str::<Entry>(line).map(|entry| entry.level) {
            Ok(Level::Warn) => warn = warn.saturating_add(1),
            Ok(Level::Error) => error = error.saturating_add(1),
            Ok(Level::Debug | Level::Info) | Err(_) => {}
        }
    }
    LogCounts::Counted { warn, error }
}

pub(crate) fn sink(
    cx: &mut gpui::App,
    id: PluginId,
    secrets: crate::secret::Store,
) -> impl Fn(kg_script::LogLevel, &str) + 'static {
    let (sender, queue) = async_channel::bounded::<(Level, String)>(LOG_QUEUE);
    let queued = Arc::new(AtomicUsize::new(0));
    let drained = queued.clone();
    let runtime = crate::runtime::app_runtime(cx);
    let writer = runtime.clone();
    runtime
        .spawn(async move {
            while let Ok((level, message)) = queue.recv().await {
                drained.fetch_sub(message.len(), Ordering::Relaxed);
                let (secrets, id) = (secrets.clone(), id.clone());
                writer
                    .spawn_blocking(move || secrets.note(&id, level, &message))
                    .await;
            }
        })
        .detach();
    move |level, message| {
        let level = match level {
            kg_script::LogLevel::Debug => Level::Debug,
            kg_script::LogLevel::Info => Level::Info,
            kg_script::LogLevel::Warn => Level::Warn,
            kg_script::LogLevel::Error => Level::Error,
        };
        let len = message.len();
        if len > LOG_QUEUE_BYTES
            || queued
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                    used.checked_add(len)
                        .filter(|total| *total <= LOG_QUEUE_BYTES)
                })
                .is_err()
        {
            return;
        }
        if sender.try_send((level, message.to_owned())).is_err() {
            queued.fetch_sub(len, Ordering::Relaxed);
        }
    }
}
