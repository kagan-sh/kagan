#![expect(clippy::unwrap_used, reason = "a test stops at the first broken step")]
use std::path::Path;

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

#[test]
fn verification_scripts_and_bombadil_spec_keep_their_contracts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for path in ["scripts/smoke-scenes/common.sh", "scripts/browser.sh"] {
        let text = read(&root, path);
        for marker in [
            "failure-context.md",
            "## Failing step",
            "## Last kg ui snapshot",
            "## kg browser console",
            "## Screenshots",
            "## App log",
            "## HTTP log",
        ] {
            assert!(text.contains(marker), "{path} is missing {marker}");
        }
    }
    let scene = read(&root, "scripts/smoke-scenes/browser.sh");
    assert!(scene.contains("failure_context"));

    let spec = read(&root, "scripts/bombadil/kanban-panels.ts");
    for marker in [
        "export const noUncaughtConsoleErrors",
        "export const columnBadgesMatchCards",
        "export const noDuplicateOpenDialogs",
        "export const submittedTicketRendersInBacklog",
        "always(",
        "eventually(",
    ] {
        assert!(
            spec.contains(marker),
            "kanban-panels.ts is missing {marker}"
        );
    }
    let manifest = read(&root, "Cargo.toml");
    assert!(!manifest.contains("boa_engine"));
    assert!(!manifest.contains("oxc"));
}
