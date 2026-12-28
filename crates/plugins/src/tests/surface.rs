#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

use gpui::TestAppContext;
use kg_domain::{OpResult, PluginOp, PluginPreview, PluginPreviewOp};
use serde_json::Value;

use super::preview::within;
use super::{PluginHostGlobal, answer_standalone, open_kept, plugin_op};

const PLUGIN: &str = "dev.kagan.surface";
const PANEL: &str = "probe";
const POLL: Duration = Duration::from_millis(250);
const SETTLE: Duration = Duration::from_secs(60);

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/surface-panel")
}

// The app under test can only be a real `kg`: the preview is a hidden kagan, and a test binary
// cannot answer its socket. Build it on demand when a single-crate test run did not.
fn kg_binary() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let kg = root.join("target/debug/kg");
    if !kg.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = std::process::Command::new(cargo)
            .args(["build", "-p", "kg", "--locked"])
            .current_dir(&root)
            .output()
            .expect("cargo builds kg");
        assert!(
            output.status.success(),
            "building kg failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(kg.is_file(), "kg was not built at {}", kg.display());
    kg
}

struct Preview {
    kg: PathBuf,
    info: PluginPreview,
}

impl Preview {
    // Takes the preview's data folder and socket, with the thread ids cleared, as the printed
    // "drive it" line does. Every command never starts an app of its own.
    fn run(&self, args: &[&str]) -> Output {
        crate::runtime::preview::kg(&self.kg, &self.info.data_dir, &self.info.socket)
            .args(args)
            .output()
            .expect("a kg command")
    }

    // A page that is not ready yet answers with why, so a caller waits for the reload a
    // preview's watch runs once after start.
    fn snapshot(&self) -> Result<Value, String> {
        let output = self.run(&["surface", "snapshot", PLUGIN, PANEL, "--json"]);
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        let result: Value = serde_json::from_slice(&output.stdout).expect("snapshot JSON");
        Ok(result["surface-snapshot"].clone())
    }
}

// A failed assertion in the test leaves the preview running unless it is ended here too.
struct Ended<'a>(&'a Preview);

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        drop(self.0.run(&["window", "quit"]));
    }
}

fn control<'a>(snapshot: &'a Value, role: &str, name: &str) -> Option<&'a Value> {
    snapshot["controls"]
        .as_array()?
        .iter()
        .find(|control| control["role"] == role && control["name"] == name)
}

fn reference(control: &Value) -> &Value {
    &control["ref"]
}

fn field_text(snapshot: &Value) -> &str {
    snapshot["text"].as_str().unwrap_or_default()
}

#[gpui::test]
fn a_preview_page_takes_a_fill_a_click_and_a_plugin_answer(cx: &mut TestAppContext) {
    let kg = kg_binary();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    open_kept(cx, &path, data, &[]);
    cx.update(|cx| {
        let host = cx.global::<PluginHostGlobal>().0.clone();
        host.update(cx, |host, _| host.previews.exe = kg.clone());
    });

    let started = plugin_op(
        cx,
        PluginOp::Preview {
            op: PluginPreviewOp::Start {
                path: fixture(),
                thread_id: None,
                interactive_approvals: false,
            },
        },
    );
    answer_standalone(cx, "approve");
    let preview = match within(cx, started, Duration::from_secs(30)) {
        Some(Ok(OpResult::PluginPreview(info))) => Preview { kg, info },
        other => panic!("the preview did not start: {other:?}"),
    };
    let _ended = Ended(&preview);

    let open_started = Instant::now();
    loop {
        let opened = preview.run(&["surface", "open", PLUGIN, PANEL]);
        if opened.status.success() {
            break;
        }
        let stderr = String::from_utf8_lossy(&opened.stderr);
        assert!(
            open_started.elapsed() < SETTLE,
            "surface open failed: {stderr}"
        );
        std::thread::sleep(POLL);
    }

    // The preview's watch reloads the plugin once after start, so a page can load twice and a
    // ref taken before the reload dies. Read the refs again and act until the page answers.
    let answer = r#"plugin heard {"from":"page","text":"hello"}"#;
    let started = Instant::now();
    let mut last = String::from("no snapshot answered");
    let read = |last: &mut String| match preview.snapshot() {
        Ok(snapshot) => Some(snapshot),
        Err(error) => {
            *last = error;
            None
        }
    };
    loop {
        if let Some(snapshot) = read(&mut last)
            && let (Some(text), Some(send)) = (
                control(&snapshot, "textbox", "Text"),
                control(&snapshot, "button", "Send"),
            )
        {
            let text = reference(text).to_string();
            let send = reference(send).to_string();
            let filled = preview.run(&["surface", "fill", PLUGIN, PANEL, &text, "hello"]);
            let clicked = preview.run(&["surface", "click", PLUGIN, PANEL, &send]);
            for (name, output) in [("fill", filled), ("click", clicked)] {
                let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                assert!(
                    output.status.success() || stderr.contains("take a fresh snapshot"),
                    "surface {name} failed: {stderr}"
                );
                last = stderr;
            }
        }
        if read(&mut last).is_some_and(|heard| field_text(&heard).contains(answer)) {
            break;
        }
        assert!(
            started.elapsed() < SETTLE,
            "the page never took a fill and a click: {answer}; the last answer was {last}"
        );
        std::thread::sleep(POLL);
    }

    let dead = preview.run(&["surface", "click", PLUGIN, PANEL, "99"]);
    assert!(!dead.status.success(), "a dead ref was accepted");
    assert!(
        String::from_utf8_lossy(&dead.stderr)
            .contains("ref 99 is not on the page; take a fresh snapshot"),
        "a dead ref said: {}",
        String::from_utf8_lossy(&dead.stderr)
    );

    let stopped = plugin_op(
        cx,
        PluginOp::Preview {
            op: PluginPreviewOp::Stop {
                id: preview.info.id.clone(),
            },
        },
    );
    assert!(
        within(cx, stopped, Duration::from_secs(10))
            .expect("stop finished")
            .is_ok()
    );
}
