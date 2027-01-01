use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;
use std::process::Command;

const BUILD_WIDE_FILES: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "clippy.toml",
    "rust-toolchain.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    ".config/nextest.toml",
    "scripts/test-seal.sh",
    "scripts/test-shell.sh",
];

const CHECK_PY_FILES: &[&str] = &[
    "scripts/check.py",
    "scripts/wincheck.py",
    "scripts/typos-version",
    "scripts/ast-grep-version",
    "scripts/jscpd-version",
    ".config/sgconfig.yml",
    ".config/comment-baseline.txt",
    ".config/deny.toml",
    ".config/design-baseline.txt",
    ".config/jscpd-baseline.txt",
    ".config/jscpd.json",
    ".config/module-cycles-baseline.txt",
    ".config/size-budget.txt",
    ".config/typos.toml",
    "assets/THIRD-PARTY-NOTICES.txt",
];

const PRE_PUSH_HOOK_FILES: &[&str] = &[
    ".githooks/pre-push",
    ".githooks/pre-push-test",
    ".githooks/pre-commit",
    "scripts/ci-changes.sh",
];

const COMMIT_MSG_HOOK_FILES: &[&str] = &[
    ".githooks/commit-msg",
    ".githooks/commit-msg-test",
    ".githooks/check-attribution",
];

const MAX_REF_LITERAL_LEN: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookPlatform {
    Unix,
    Other,
}

impl HookPlatform {
    pub(crate) fn current() -> Self {
        if cfg!(unix) { Self::Unix } else { Self::Other }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkspaceGraph {
    pub crates: BTreeMap<String, String>,
    pub reverse_deps: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ScriptTest {
    CheckSelftest,
    WincheckSelftest,
    ReleaseNotesTest,
    PrePushTest,
    CommitMsgTest,
    SmokeScripts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Scope {
    pub build_wide: bool,
    pub touched_crates: BTreeSet<String>,
    pub dependents: BTreeSet<String>,
    pub uncovered_non_doc: BTreeSet<String>,
    pub script_tests: BTreeSet<ScriptTest>,
}

#[derive(Deserialize)]
struct Metadata {
    workspace_root: String,
    workspace_members: Vec<String>,
    packages: Vec<MetadataPackage>,
}

#[derive(Deserialize)]
struct MetadataPackage {
    id: String,
    name: String,
    manifest_path: String,
    dependencies: Vec<MetadataDep>,
}

#[derive(Deserialize)]
struct MetadataDep {
    name: String,
}

pub(crate) fn load_workspace_graph(repo_root: &Path) -> Result<WorkspaceGraph, String> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(repo_root)
        .output()
        .map_err(|err| format!("failed to run cargo metadata: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cargo metadata failed: {}", stderr.trim()));
    }
    let json = String::from_utf8(output.stdout)
        .map_err(|err| format!("cargo metadata returned non-UTF-8 output: {err}"))?;
    parse_metadata(&json)
}

pub(crate) fn parse_metadata(json: &str) -> Result<WorkspaceGraph, String> {
    let meta: Metadata =
        serde_json::from_str(json).map_err(|err| format!("invalid cargo metadata JSON: {err}"))?;
    let ws_root = meta.workspace_root.replace('\\', "/");
    let ws_prefix = ws_root.trim_end_matches('/');
    let members: BTreeSet<&str> = meta.workspace_members.iter().map(String::as_str).collect();
    let mut crates = BTreeMap::new();
    let mut reverse_deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for pkg in &meta.packages {
        if !members.contains(pkg.id.as_str()) {
            continue;
        }
        let manifest = pkg.manifest_path.replace('\\', "/");
        let dir = manifest
            .strip_prefix(ws_prefix)
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(&manifest)
            .trim_end_matches('/')
            .strip_suffix("/Cargo.toml")
            .or_else(|| {
                manifest
                    .eq(&format!("{ws_prefix}/Cargo.toml"))
                    .then_some("")
            })
            .unwrap_or("")
            .to_string();
        crates.insert(pkg.name.clone(), dir);
        reverse_deps.entry(pkg.name.clone()).or_default();
    }

    for pkg in &meta.packages {
        if !members.contains(pkg.id.as_str()) {
            continue;
        }
        for dep in &pkg.dependencies {
            if dep.name != pkg.name && crates.contains_key(&dep.name) {
                reverse_deps
                    .entry(dep.name.clone())
                    .or_default()
                    .insert(pkg.name.clone());
            }
        }
    }

    Ok(WorkspaceGraph {
        crates,
        reverse_deps,
    })
}

impl WorkspaceGraph {
    pub(crate) fn all_crates(&self) -> BTreeSet<String> {
        self.crates.keys().cloned().collect()
    }

    pub(crate) fn reverse_dependents(&self, touched: &BTreeSet<String>) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut queue: VecDeque<&str> = touched.iter().map(String::as_str).collect();
        while let Some(name) = queue.pop_front() {
            if let Some(parents) = self.reverse_deps.get(name) {
                for parent in parents {
                    if !touched.contains(parent) && seen.insert(parent.clone()) {
                        queue.push_back(parent.as_str());
                    }
                }
            }
        }
        seen
    }

    fn crate_for_path(&self, path: &str) -> Option<&str> {
        self.crates
            .iter()
            .filter(|(_, dir)| {
                !dir.is_empty()
                    && (path == dir.as_str()
                        || path
                            .strip_prefix(dir.as_str())
                            .is_some_and(|rest| rest.starts_with('/')))
            })
            .max_by_key(|(_, dir)| dir.len())
            .map(|(name, _)| name.as_str())
    }
}

pub(crate) fn resolve_scope(
    repo_root: &Path,
    graph: &WorkspaceGraph,
    changed: &BTreeSet<String>,
    hooks: HookPlatform,
) -> Scope {
    let mut scope = Scope::default();
    let mut unowned = BTreeSet::new();

    for path in changed {
        record_selftest_triggers(path, hooks, &mut scope);
        if is_build_wide(path) {
            scope.build_wide = true;
        } else if let Some(name) = graph.crate_for_path(path) {
            scope.touched_crates.insert(name.to_string());
        } else {
            unowned.insert(path.clone());
        }
    }

    if !unowned.is_empty() {
        let referenced = match_string_references(repo_root, graph, &unowned, &mut scope);
        for path in unowned {
            if referenced.contains(&path)
                || is_covered_by_checks(&path, hooks)
                || is_doc_file(&path)
            {
                continue;
            }
            scope.uncovered_non_doc.insert(path);
        }
    }

    if scope.build_wide {
        scope.touched_crates = graph.all_crates();
        scope.dependents.clear();
    } else {
        scope.dependents = graph.reverse_dependents(&scope.touched_crates);
    }
    scope
}

fn record_selftest_triggers(path: &str, hooks: HookPlatform, scope: &mut Scope) {
    if path == "scripts/check.py"
        || path == ".config/sgconfig.yml"
        || path.starts_with(".config/ast-grep/")
    {
        scope.script_tests.insert(ScriptTest::CheckSelftest);
    }
    if path == "scripts/wincheck.py" || path.starts_with("scripts/wincheck-cases/") {
        scope.script_tests.insert(ScriptTest::WincheckSelftest);
    }
    if path == "scripts/release-notes.py" {
        scope.script_tests.insert(ScriptTest::ReleaseNotesTest);
    }
    if hooks == HookPlatform::Unix {
        if PRE_PUSH_HOOK_FILES.contains(&path) {
            scope.script_tests.insert(ScriptTest::PrePushTest);
        }
        if COMMIT_MSG_HOOK_FILES.contains(&path) {
            scope.script_tests.insert(ScriptTest::CommitMsgTest);
        }
        if is_smoke_script(path) {
            scope.script_tests.insert(ScriptTest::SmokeScripts);
        }
    }
}

pub(crate) fn is_smoke_script(path: &str) -> bool {
    if path == "scripts/smoke.sh" {
        return true;
    }
    let Some(name) = path.strip_prefix("scripts/smoke-scenes/") else {
        return false;
    };
    !name.contains('/')
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sh") || ext.eq_ignore_ascii_case("py"))
}

fn is_build_wide(path: &str) -> bool {
    BUILD_WIDE_FILES.contains(&path) || path.starts_with(".cargo/")
}

fn is_covered_by_checks(path: &str, hooks: HookPlatform) -> bool {
    CHECK_PY_FILES.contains(&path)
        || path == "scripts/release-notes.py"
        || path == "scripts/actionlint-version"
        || (path.starts_with(".github/workflows/")
            && Path::new(path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("yml")))
        || path.starts_with(".config/ast-grep/")
        || path.starts_with("scripts/wincheck-cases/")
        || (hooks == HookPlatform::Unix
            && (PRE_PUSH_HOOK_FILES.contains(&path)
                || COMMIT_MSG_HOOK_FILES.contains(&path)
                || is_smoke_script(path)))
}

fn is_doc_file(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        || matches!(path, "LICENSE" | ".gitignore" | ".gitattributes")
        || path.starts_with("docs/")
        || path.starts_with("book/")
}

fn match_string_references(
    repo_root: &Path,
    graph: &WorkspaceGraph,
    unowned: &BTreeSet<String>,
    scope: &mut Scope,
) -> BTreeSet<String> {
    let mut matched_paths = BTreeSet::new();
    for (crate_name, crate_dir) in &graph.crates {
        if crate_dir.is_empty() || crate_name == "xtask" {
            continue;
        }
        let abs_dir = repo_root.join(crate_dir);
        let files = collect_crate_inputs(&abs_dir);
        for file in files {
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let rel_parent = file
                .parent()
                .and_then(|parent| parent.strip_prefix(repo_root).ok())
                .map_or_default(|p| p.to_string_lossy().replace('\\', "/"));
            for literal in quoted_path_literals(&text) {
                for candidate in candidate_repo_paths(literal, &rel_parent, crate_dir) {
                    for changed in unowned {
                        if candidate_matches(&candidate, changed) {
                            scope.touched_crates.insert(crate_name.clone());
                            matched_paths.insert(changed.clone());
                        }
                    }
                }
            }
        }
    }
    matched_paths
}

fn collect_crate_inputs(crate_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for single in ["Cargo.toml", "build.rs"] {
        let path = crate_dir.join(single);
        if path.is_file() {
            files.push(path);
        }
    }
    for sub in ["src", "tests"] {
        walk_rust_files(&crate_dir.join(sub), &mut files);
    }
    files
}

fn walk_rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn quoted_path_literals(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut literals = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut j = start;
        let mut valid = true;
        while j < bytes.len() && bytes[j] != b'"' {
            if bytes[j] == b'\n' || bytes[j] == b'\r' {
                valid = false;
                break;
            }
            if bytes[j] == b'\\' && j + 1 < bytes.len() {
                j += 2;
                continue;
            }
            j += 1;
        }
        if valid && j < bytes.len() {
            let slice = &text[start..j];
            if slice.len() <= MAX_REF_LITERAL_LEN
                && slice.contains('/')
                && !slice.starts_with("http://")
                && !slice.starts_with("https://")
            {
                literals.push(slice);
            }
            i = j + 1;
        } else {
            i = j;
        }
    }
    literals
}

fn candidate_repo_paths(literal: &str, file_parent: &str, crate_dir: &str) -> Vec<String> {
    let normalized = literal.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    let mut out = Vec::new();
    let mut stripped = trimmed;
    while let Some(rest) = stripped
        .strip_prefix("./")
        .or_else(|| stripped.strip_prefix("../"))
    {
        stripped = rest;
    }
    if stripped.contains('/') && !stripped.starts_with('/') {
        out.push(stripped.to_string());
    }
    if trimmed.starts_with("./") || trimmed.starts_with("../") {
        for base in [file_parent, crate_dir] {
            if let Some(joined) = join_lexical(base, trimmed) {
                out.push(joined);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn join_lexical(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn candidate_matches(candidate: &str, changed: &str) -> bool {
    candidate == changed
        || (candidate.contains('/')
            && changed
                .strip_prefix(candidate)
                .is_some_and(|rest| rest.starts_with('/')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_metadata() -> String {
        serde_json::json!({
            "workspace_root": "/repo",
            "workspace_members": ["domain", "core", "ui", "kg", "xtask"],
            "packages": [
                {"id": "domain", "name": "kg-domain", "manifest_path": "/repo/crates/domain/Cargo.toml", "dependencies": []},
                {"id": "core", "name": "kg-core", "manifest_path": "/repo/crates/core/Cargo.toml", "dependencies": [
                    {"name": "kg-domain"},
                    {"name": "kg-core"}
                ]},
                {"id": "ui", "name": "kg-ui", "manifest_path": "/repo/crates/ui/Cargo.toml", "dependencies": [
                    {"name": "kg-core"},
                    {"name": "kg-domain"}
                ]},
                {"id": "kg", "name": "kg", "manifest_path": "/repo/crates/kg/Cargo.toml", "dependencies": [
                    {"name": "kg-ui"},
                    {"name": "kg-core"}
                ]},
                {"id": "xtask", "name": "xtask", "manifest_path": "/repo/xtask/Cargo.toml", "dependencies": []},
                {"id": "serde", "name": "serde", "manifest_path": "/cargo/serde/Cargo.toml", "dependencies": []}
            ]
        })
        .to_string()
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_metadata_and_computes_reverse_dependent_closure() {
        let graph = parse_metadata(&sample_metadata()).unwrap();
        assert_eq!(
            graph.crates.get("kg-domain").map(String::as_str),
            Some("crates/domain")
        );
        assert_eq!(graph.crates.get("xtask").map(String::as_str), Some("xtask"));
        assert!(!graph.crates.contains_key("serde"));
        assert_eq!(
            graph.reverse_dependents(&set(&["kg-core"])),
            set(&["kg", "kg-ui"])
        );
        assert_eq!(
            graph.reverse_dependents(&set(&["kg-domain"])),
            set(&["kg", "kg-core", "kg-ui"])
        );
        assert!(graph.reverse_dependents(&set(&["xtask"])).is_empty());
    }

    #[test]
    fn resolves_direct_string_ref_build_wide_docs_and_uncovered_paths() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("crates/core/src/dispatch")).unwrap();
        fs::create_dir_all(dir.path().join("crates/kg/src")).unwrap();
        fs::write(
            dir.path().join("crates/core/src/dispatch/guide.rs"),
            r#"const DOC: &str = include_str!("../../../../docs/CONTEXT.md");"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("crates/kg/src/plugins.rs"),
            r#"const EXAMPLES: &str = "../../examples/plugins";"#,
        )
        .unwrap();
        let graph = parse_metadata(&sample_metadata()).unwrap();

        let refs = resolve_scope(
            dir.path(),
            &graph,
            &set(&[
                "docs/CONTEXT.md",
                "examples/plugins/cli/kagan.json",
                "README.md",
            ]),
            HookPlatform::Unix,
        );
        assert_eq!(refs.touched_crates, set(&["kg", "kg-core"]));
        assert_eq!(refs.dependents, set(&["kg-ui"]));
        assert!(refs.uncovered_non_doc.is_empty());

        let docs = resolve_scope(
            dir.path(),
            &graph,
            &set(&["README.md", "docs/notes.md"]),
            HookPlatform::Unix,
        );
        assert!(docs.touched_crates.is_empty() && docs.uncovered_non_doc.is_empty());

        for wide in [
            "Cargo.toml",
            ".cargo/config.toml",
            ".config/nextest.toml",
            "scripts/test-seal.sh",
        ] {
            let scope = resolve_scope(dir.path(), &graph, &set(&[wide]), HookPlatform::Unix);
            assert!(scope.build_wide, "{wide} must be build-wide");
            assert_eq!(scope.touched_crates, graph.all_crates());
        }

        let scripts = resolve_scope(
            dir.path(),
            &graph,
            &set(&["scripts/check.py", "scripts/custom.sh", "tools/foo.py"]),
            HookPlatform::Unix,
        );
        assert!(scripts.script_tests.contains(&ScriptTest::CheckSelftest));
        assert_eq!(
            scripts.uncovered_non_doc,
            set(&["scripts/custom.sh", "tools/foo.py"])
        );

        let hook_unix = resolve_scope(
            dir.path(),
            &graph,
            &set(&[".githooks/pre-push"]),
            HookPlatform::Unix,
        );
        assert!(
            hook_unix.script_tests.contains(&ScriptTest::PrePushTest)
                && hook_unix.uncovered_non_doc.is_empty()
        );
        let hook_other = resolve_scope(
            dir.path(),
            &graph,
            &set(&[".githooks/pre-push"]),
            HookPlatform::Other,
        );
        assert!(!hook_other.script_tests.contains(&ScriptTest::PrePushTest));
        assert_eq!(hook_other.uncovered_non_doc, set(&[".githooks/pre-push"]));
    }

    #[test]
    fn skips_xtask_when_matching_string_references() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("xtask/src")).unwrap();
        fs::write(
            dir.path().join("xtask/src/scope.rs"),
            r#"const HOOK: &str = ".githooks/pre-push"; const CUSTOM: &str = "scripts/custom.sh";"#,
        )
        .unwrap();
        let graph = parse_metadata(&sample_metadata()).unwrap();

        let other = resolve_scope(
            dir.path(),
            &graph,
            &set(&[".githooks/pre-push", "scripts/custom.sh"]),
            HookPlatform::Other,
        );
        assert!(!other.touched_crates.contains("xtask"));
        assert_eq!(
            other.uncovered_non_doc,
            set(&[".githooks/pre-push", "scripts/custom.sh"])
        );

        let ci_unix = resolve_scope(
            dir.path(),
            &graph,
            &set(&["scripts/ci-changes.sh"]),
            HookPlatform::Unix,
        );
        assert!(ci_unix.script_tests.contains(&ScriptTest::PrePushTest));
        assert!(ci_unix.uncovered_non_doc.is_empty());

        let ci_other = resolve_scope(
            dir.path(),
            &graph,
            &set(&["scripts/ci-changes.sh"]),
            HookPlatform::Other,
        );
        assert!(!ci_other.script_tests.contains(&ScriptTest::PrePushTest));
        assert_eq!(ci_other.uncovered_non_doc, set(&["scripts/ci-changes.sh"]));
    }

    #[test]
    fn covers_smoke_scripts_on_unix_only() {
        let dir = TempDir::new().unwrap();
        let graph = parse_metadata(&sample_metadata()).unwrap();

        for path in [
            "scripts/smoke.sh",
            "scripts/smoke-scenes/new-scene.sh",
            "scripts/smoke-scenes/look-pixel.py",
        ] {
            let unix = resolve_scope(dir.path(), &graph, &set(&[path]), HookPlatform::Unix);
            assert!(unix.script_tests.contains(&ScriptTest::SmokeScripts));
            assert!(unix.uncovered_non_doc.is_empty());

            let other = resolve_scope(dir.path(), &graph, &set(&[path]), HookPlatform::Other);
            assert!(!other.script_tests.contains(&ScriptTest::SmokeScripts));
            assert_eq!(other.uncovered_non_doc, set(&[path]));
        }

        for path in [
            "scripts/smoke-scenes/nested/scene.sh",
            "scripts/smoke-scenes/nested/look.py",
            "scripts/smoke-scenes/notes.txt",
            "scripts/smoke-scenes/look.png",
        ] {
            let unix = resolve_scope(dir.path(), &graph, &set(&[path]), HookPlatform::Unix);
            assert!(!unix.script_tests.contains(&ScriptTest::SmokeScripts));
            assert_eq!(unix.uncovered_non_doc, set(&[path]));
        }
    }

    #[test]
    fn covers_module_cycles_baseline_and_release_notes_script() {
        let dir = TempDir::new().unwrap();
        let graph = parse_metadata(&sample_metadata()).unwrap();

        for platform in [HookPlatform::Unix, HookPlatform::Other] {
            let workflow = resolve_scope(
                dir.path(),
                &graph,
                &set(&[".github/workflows/ci.yml", "scripts/actionlint-version"]),
                platform,
            );
            assert!(workflow.uncovered_non_doc.is_empty());
            let baseline = resolve_scope(
                dir.path(),
                &graph,
                &set(&[".config/module-cycles-baseline.txt"]),
                platform,
            );
            assert!(baseline.touched_crates.is_empty());
            assert!(baseline.script_tests.is_empty());
            assert!(baseline.uncovered_non_doc.is_empty());

            let notes = resolve_scope(
                dir.path(),
                &graph,
                &set(&["scripts/release-notes.py"]),
                platform,
            );
            assert!(notes.touched_crates.is_empty());
            assert!(notes.script_tests.contains(&ScriptTest::ReleaseNotesTest));
            assert!(notes.uncovered_non_doc.is_empty());
        }
    }

    #[test]
    fn ignores_non_member_packages_with_colliding_names() {
        let meta = serde_json::json!({
            "workspace_root": "/repo",
            "workspace_members": ["domain", "core"],
            "packages": [
                {"id": "domain", "name": "kg-domain", "manifest_path": "/repo/crates/domain/Cargo.toml", "dependencies": []},
                {"id": "core", "name": "kg-core", "manifest_path": "/repo/crates/core/Cargo.toml", "dependencies": []},
                {"id": "external-core", "name": "kg-core", "manifest_path": "/vendor/core/Cargo.toml", "dependencies": [
                    {"name": "kg-domain"}
                ]}
            ]
        })
        .to_string();
        let graph = parse_metadata(&meta).unwrap();
        assert!(graph.reverse_dependents(&set(&["kg-domain"])).is_empty());
    }
}
