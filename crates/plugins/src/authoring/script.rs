//! Static checks for scripts: imports from `kagan/*` must name host exports the app declares.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kg_domain::OpError;
use tree_sitter::Node;

use crate::Result;
use crate::manifest::Powers;

pub(crate) fn check(root: &Path, powers: &Powers) -> Result<()> {
    let exports = host_exports(root)?;
    let mut problems = Vec::new();
    for script in plugin_scripts(root)? {
        let source = std::fs::read_to_string(&script)?;
        let shown = shown(root, &script);
        problems.extend(scan(&source, &shown, &exports, powers)?);
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(OpError::Invalid(problems.join("\n")))
    }
}

pub(crate) fn plugin_scripts(root: &Path) -> Result<Vec<PathBuf>> {
    let mut scripts = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if file_type.is_dir() {
                if !name.starts_with('.') && name != "node_modules" {
                    folders.push(path);
                }
            } else if file_type.is_file()
                && path.extension().is_some_and(|extension| extension == "js")
            {
                scripts.push(path);
            }
        }
    }
    scripts.sort();
    Ok(scripts)
}

pub(crate) fn javascript_parser()
-> std::result::Result<tree_sitter::Parser, tree_sitter::LanguageError> {
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&tree_sitter_javascript::LANGUAGE.into())?;
    Ok(parser)
}

struct HostModuleExports {
    gate: crate::runtime::modules::Gate,
    names: BTreeSet<String>,
}

fn host_exports(root: &Path) -> Result<BTreeMap<String, HostModuleExports>> {
    let mut exports = BTreeMap::new();
    for (gate, module) in super::gated_modules(root) {
        let body = module
            .declared()
            .ok_or_else(|| OpError::Failed(format!("{} has no declarations", module.name())))?;
        let mut names = BTreeSet::new();
        for line in body.lines() {
            let line = line.trim();
            let Some(rest) = line
                .strip_prefix("export function ")
                .or_else(|| line.strip_prefix("export async function "))
            else {
                continue;
            };
            let name = rest
                .split(['(', ' ', '<'])
                .next()
                .unwrap_or_default()
                .trim();
            if !name.is_empty()
                && name
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
            {
                names.insert(name.to_owned());
            }
        }
        exports.insert(module.name().to_owned(), HostModuleExports { gate, names });
    }
    Ok(exports)
}

#[derive(Clone)]
enum Bound {
    Value,
    Namespace { module: String },
}

struct Scan<'a> {
    source: &'a str,
    shown: &'a str,
    exports: &'a BTreeMap<String, HostModuleExports>,
    powers: &'a Powers,
    bindings: BTreeMap<String, Bound>,
    problems: Vec<String>,
}

fn scan(
    source: &str,
    shown: &str,
    exports: &BTreeMap<String, HostModuleExports>,
    powers: &Powers,
) -> Result<Vec<String>> {
    let mut parser = javascript_parser().map_err(|error| OpError::Failed(error.to_string()))?;
    let Some(tree) = parser.parse(source, None) else {
        return Ok(Vec::new());
    };
    let mut scan = Scan {
        source,
        shown,
        exports,
        powers,
        bindings: BTreeMap::new(),
        problems: Vec::new(),
    };
    scan.collect_imports(tree.root_node());
    scan.visit(tree.root_node());
    Ok(scan.problems)
}

impl Scan<'_> {
    fn collect_imports(&mut self, node: Node<'_>) {
        if node.kind() == "import_statement" {
            self.import(node);
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_imports(child);
        }
    }

    fn import(&mut self, node: Node<'_>) {
        let Some(source) = node.child_by_field_name("source") else {
            return;
        };
        let Some(module) = unquote(text(source, self.source)) else {
            return;
        };
        if type_only(text(node, self.source)) {
            return;
        }
        if module.starts_with("gpui-") {
            self.problems.push(format!(
                "{shown}: cannot import module `{module}`. {sentence}",
                shown = self.shown,
                sentence = crate::manifest::OLD_UI_SENTENCE
            ));
            return;
        }
        if let Some(host) = self.exports.get(module)
            && !host.gate.allowed(self.powers)
        {
            self.problems.push(format!(
                "{shown}: cannot import `{module}`: it {}",
                host.gate.requirement().unwrap_or_default(),
                shown = self.shown
            ));
            return;
        }
        let Some(clause) = child_kind(node, "import_clause") else {
            return;
        };
        if let Some(namespace) = child_kind(clause, "namespace_import")
            && let Some(name) = child_kind(namespace, "identifier")
        {
            self.bindings.insert(
                text(name, self.source).to_owned(),
                Bound::Namespace {
                    module: module.to_owned(),
                },
            );
        }
        let Some(named) = child_kind(clause, "named_imports") else {
            return;
        };
        let mut cursor = named.walk();
        for specifier in named.children(&mut cursor) {
            if specifier.kind() != "import_specifier" || type_only(text(specifier, self.source)) {
                continue;
            }
            let Some(exported) = specifier.child_by_field_name("name") else {
                continue;
            };
            let export = match exported.kind() {
                "string" => match unquote(text(exported, self.source)) {
                    Some(name) => name.to_owned(),
                    None => continue,
                },
                _ => text(exported, self.source).to_owned(),
            };
            let local = specifier.child_by_field_name("alias").map_or_else(
                || export.clone(),
                |alias| text(alias, self.source).to_owned(),
            );
            if let Some(problem) = self.missing_export(module, &export) {
                self.problems.push(problem);
            }
            self.bindings.insert(local, Bound::Value);
        }
    }

    fn missing_export(&self, module: &str, name: &str) -> Option<String> {
        if !module.starts_with("kagan/") {
            return None;
        }
        match self.exports.get(module) {
            None => Some(format!(
                "{shown} imports {name} from \"{module}\", which is not a host module",
                shown = self.shown
            )),
            Some(host) if !host.names.contains(name) => Some(format!(
                "{shown} imports {name} from \"{module}\", which does not export it. kg plugin types writes the exports in kagan.d.ts",
                shown = self.shown
            )),
            Some(_) => None,
        }
    }

    fn visit(&mut self, node: Node<'_>) {
        self.note_namespace(node);
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit(child);
        }
    }

    fn note_namespace(&mut self, node: Node<'_>) {
        if node.kind() != "member_expression" {
            return;
        }
        let Some(object) = node.child_by_field_name("object") else {
            return;
        };
        if object.kind() != "identifier" {
            return;
        }
        let Some(Bound::Namespace { module }) =
            self.bindings.get(text(object, self.source)).cloned()
        else {
            return;
        };
        let Some(property) = node.child_by_field_name("property") else {
            return;
        };
        if property.kind() == "private_property_identifier" {
            return;
        }
        let name = text(property, self.source);
        if let Some(problem) = self.missing_export(&module, name) {
            self.problems.push(problem.replace(
                &format!("imports {name} from"),
                &format!("reads {name} from"),
            ));
        }
    }
}

fn type_only(text: &str) -> bool {
    let rest = text.trim_start();
    let rest = rest.strip_prefix("import").map_or(rest, str::trim_start);
    rest.starts_with("type ") || rest.starts_with("type{") || rest.starts_with("type\n")
}

fn child_kind<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .find(|child| child.kind() == kind)
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

fn unquote(literal: &str) -> Option<&str> {
    let bytes = literal.as_bytes();
    if bytes.len() >= 2
        && (bytes[0] == b'"' || bytes[0] == b'\'')
        && bytes[0] == bytes[bytes.len() - 1]
    {
        Some(&literal[1..literal.len() - 1])
    } else {
        None
    }
}

/// Plugin paths use `/` on every platform, as in the manifest.
pub(crate) fn shown(root: &Path, script: &Path) -> String {
    script
        .strip_prefix(root)
        .unwrap_or(script)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
