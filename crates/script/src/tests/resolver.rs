use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use crate::{HostModule, HostModules, LogLevel, Script, ScriptError, Value};

use super::support::{Probe, limits, load, write_root};

#[test]
fn prepared_evaluation_uses_the_source_read_before_prepare() {
    let (probe, records) = Probe::new();
    let root = write_root(&[(
        "main.js",
        "import { record } from \"probe\"; record(\"first\");",
    )]);
    let loaded = Script::read_source(root.path(), "main.js").expect("read source");
    std::fs::write(
        root.path().join("main.js"),
        "import { record } from \"probe\"; record(\"second\");",
    )
    .expect("replace source");
    let prepared = Script::prepare(&loaded, probe.modules(), limits()).expect("prepare");
    let _script = prepared.evaluate(loaded).expect("evaluate");
    assert_eq!(&*records.borrow(), &["first"]);
}

#[test]
fn relative_imports_load_inside_the_root() {
    let (probe, records) = Probe::new();
    let (_root, script) = load(
        &[
            ("main.js", "import { label } from \"./lib.js\"; import { record } from \"probe\"; record(label);"),
            ("lib.js", "export const label = \"inside\";"),
        ],
        probe.modules(),
        limits(),
    )
    .expect("relative modules load");
    drop(script);
    assert_eq!(&*records.borrow(), &["inside"]);
}

#[test]
fn extensionless_relative_imports_find_the_js_file() {
    let (probe, records) = Probe::new();
    let (_root, script) = load(
        &[
            ("main.js", "import { label } from \"./nested/lib\"; import { record } from \"probe\"; record(label);"),
            ("nested/lib.js", "export const label = \"nested\";"),
        ],
        probe.modules(),
        limits(),
    )
    .expect("extensionless module loads");
    drop(script);
    assert_eq!(&*records.borrow(), &["nested"]);
}

#[test]
fn parent_components_are_refused() {
    let outside = write_root(&[("outside.js", "export const label = \"outside\";")]);
    let root = write_root(&[
        ("main.js", "import { label } from \"../outside.js\";"),
        ("nested/leaf.js", "export const x = 1;"),
    ]);
    let result = super::support::load_at(root.path(), "main.js", HostModules::new(), limits());
    assert!(matches!(
        result,
        Err(ScriptError::Module { specifier }) if specifier == "../outside.js"
    ));
    fs::write(
        root.path().join("main.js"),
        "import \"./nested/../nested/leaf.js\";",
    )
    .expect("write escape fixture");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("a parent component is refused");
    assert!(matches!(
        error,
        ScriptError::Module { specifier } if specifier == "./nested/../nested/leaf.js"
    ));
    drop(outside);
}

#[test]
fn absolute_specifiers_are_refused() {
    let root = write_root(&[("main.js", "import \"/etc/passwd\";")]);
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("absolute import refused");
    assert!(matches!(
        error,
        ScriptError::Module { specifier } if specifier == "/etc/passwd"
    ));
}

#[test]
fn missing_relative_modules_are_refused() {
    let (probe, _records) = Probe::new();
    let result = load(
        &[("main.js", "import { x } from \"./missing.js\";")],
        probe.modules(),
        limits(),
    );
    assert!(matches!(
        result,
        Err(ScriptError::Module { specifier }) if specifier == "./missing.js"
    ));
}

#[cfg(unix)]
#[test]
fn symlinks_inside_the_root_are_refused() {
    let outside = write_root(&[("secret.js", "export const secret = true;")]);
    let root = write_root(&[("main.js", "export const x = 1;")]);
    symlink(
        outside.path().join("secret.js"),
        root.path().join("escape.js"),
    )
    .expect("outside symlink");
    symlink(
        root.path().join("main.js"),
        root.path().join("inside-link.js"),
    )
    .expect("inside symlink");
    fs::write(root.path().join("main.js"), "import \"./escape.js\";").expect("write escape import");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("symlink out refused");
    assert!(matches!(
        error,
        ScriptError::Module { specifier } if specifier == "./escape.js"
    ));
    fs::write(root.path().join("main.js"), "import \"./inside-link.js\";")
        .expect("write inside link import");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("inside symlink refused");
    assert!(matches!(
        error,
        ScriptError::Module { specifier } if specifier == "./inside-link.js"
    ));
    drop(outside);
}

#[test]
fn every_refused_specifier_is_a_module_error() {
    let names = [
        "node:fs",
        "node:buffer",
        "buffer",
        "zlib",
        "net",
        "url",
        "websocket",
        "gpui-kit",
        "gpui-base",
        "gpui-component",
        "fs",
    ];
    for name in names {
        let source = format!("import \"{name}\";");
        let result = load(&[("main.js", &source)], HostModules::new(), limits());
        match result {
            Err(ScriptError::Module { specifier }) => assert_eq!(specifier, name),
            Err(other) => panic!("{name}: unexpected error {other:?}"),
            Ok(_) => panic!("{name}: must be refused"),
        }
    }
}

#[test]
fn a_gpui_import_gets_the_old_plugin_ui_sentence() {
    let (probe, _records) = Probe::new();
    let result = load(
        &[("main.js", "import { div } from \"gpui-kit\";")],
        probe.modules(),
        limits(),
    );
    let Err(error) = result else {
        panic!("gpui-kit must be refused");
    };
    assert!(matches!(&error, ScriptError::Module { specifier } if specifier == "gpui-kit"));
    let message = error.to_string();
    assert!(message.contains("old plugin UI"), "{message}");
    assert!(
        message.contains("Update it to a version for kagan"),
        "{message}"
    );
}

#[test]
fn unregistered_bare_specifiers_are_refused() {
    let result = load(
        &[("main.js", "import \"somewhere\";")],
        HostModules::new(),
        limits(),
    );
    assert!(matches!(
        result,
        Err(ScriptError::Module { specifier }) if specifier == "somewhere"
    ));
}

#[test]
fn builtin_modules_are_importable_without_a_host_registration() {
    let (probe, records) = Probe::new();
    let (_root, _script) = load(
        &[(
            "main.js",
            r#"
import { record } from "probe";
import path from "path";
import os from "os";
import process from "process";
import console from "console";
import { createHash, randomBytes } from "crypto";
console.log("hello", os.platform());
record([
  typeof path.join,
  typeof os.homedir,
  typeof os.tmpdir,
  typeof process.env,
  typeof createHash,
  typeof randomBytes,
].join("|"));
"#,
        )],
        probe.modules(),
        limits(),
    )
    .expect("builtins load");
    assert_eq!(
        &*records.borrow(),
        &["function|function|function|object|function|function"]
    );
}

#[test]
fn host_modules_cannot_shadow_builtins_or_refused_names() {
    for name in ["path", "url", "gpui-kit", "node:fs"] {
        let modules = HostModules::new().module(HostModule::new(name));
        let result = load(&[("main.js", "")], modules, limits());
        assert!(
            matches!(result, Err(ScriptError::Config { .. })),
            "{name} must be refused at load: {:?}",
            result.err().map(|error| error.to_string())
        );
    }
}

#[test]
fn host_module_functions_must_be_identifiers() {
    let bad = HostModule::new("host").function("not-valid", |_| Ok(Value::Null));
    let result = load(&[("main.js", "")], HostModules::new().module(bad), limits());
    assert!(matches!(result, Err(ScriptError::Config { .. })));
}

#[test]
fn host_module_names_are_restricted_to_specifier_characters() {
    for name in ["a\"b", "with space", "back`tick"] {
        let result = load(
            &[("main.js", "")],
            HostModules::new().module(HostModule::new(name)),
            limits(),
        );
        assert!(
            matches!(result, Err(ScriptError::Config { .. })),
            "{name} must be refused"
        );
    }
}

#[test]
fn a_top_level_throw_is_a_thrown_error_with_a_stack() {
    let result = load(
        &[("main.js", "throw new Error(\"boom\");")],
        HostModules::new(),
        limits(),
    );
    match result {
        Err(ScriptError::Thrown { message, stack }) => {
            assert!(message.contains("boom"), "{message}");
            assert!(stack.is_some(), "a top-level throw keeps its stack");
        }
        Err(other) => panic!("expected Thrown, got {other:?}"),
        Ok(_) => panic!("the throw was accepted"),
    }
}

#[test]
fn an_entry_in_a_subfolder_imports_relative_to_itself() {
    let (probe, records) = Probe::new();
    let root = write_root(&[
        (
            "src/main.js",
            "import { label } from \"./lib.js\"; import { record } from \"probe\"; record(label);",
        ),
        ("src/lib.js", "export const label = \"sub\";"),
    ]);
    let _script = super::support::load_at(root.path(), "src/main.js", probe.modules(), limits())
        .expect("nested entry loads");
    assert_eq!(&*records.borrow(), &["sub"]);
}

#[test]
fn absolute_and_dot_dot_entries_are_refused() {
    let root = write_root(&[("main.js", "")]);
    for entry in ["/etc/passwd", "../main.js", "missing.js"] {
        let error = super::support::load_at(root.path(), entry, HostModules::new(), limits())
            .expect_err("bad entry refused");
        assert!(matches!(
            error,
            ScriptError::Module { specifier } if specifier == entry
        ));
    }
}

#[test]
fn console_errors_route_to_the_embedder_sink() {
    let logs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = logs.clone();
    let modules = HostModules::new().log(move |level, message| {
        sink.borrow_mut().push((level, message.to_owned()));
    });
    let (_root, _script) = load(
        &[(
            "main.js",
            "console.debug(\"d\"); console.log(\"l\", 2); console.warn(\"w\"); console.error(\"e\");",
        )],
        modules,
        limits(),
    )
    .expect("load");
    let captured = logs.borrow();
    assert_eq!(captured[0], (LogLevel::Debug, "d".into()));
    assert_eq!(captured[1], (LogLevel::Info, "l 2".into()));
    assert_eq!(captured[2], (LogLevel::Warn, "w".into()));
    assert_eq!(captured[3], (LogLevel::Error, "e".into()));
}

#[test]
fn resolved_module_paths_and_components_stay_inside_the_root() {
    use std::path::Path;
    let root = Path::new("plugin-root");
    assert!(crate::resolver::path_is_within(
        root,
        &root.join("nested").join("lib.js")
    ));
    assert!(!crate::resolver::path_is_within(root, root));
    assert!(!crate::resolver::path_is_within(
        root,
        &Path::new("outside").join("secret.js")
    ));
    assert!(!crate::resolver::path_is_within(
        root,
        &Path::new("plugin-root-other").join("lib.js")
    ));
    assert!(crate::resolver::module_components("nested/lib.js").is_ok());
    for bad in [
        "",
        "../secret.js",
        "nested/../lib.js",
        "C:/secret.js",
        "a\\b.js",
    ] {
        assert!(
            crate::resolver::module_components(bad).is_err(),
            "{bad} must be refused"
        );
    }
}

#[test]
fn an_oversized_entry_or_module_is_refused() {
    let root = write_root(&[("main.js", "export const x = 1;")]);
    let oversized =
        " ".repeat(usize::try_from(crate::resolver::MAX_MODULE_BYTES).expect("fits") + 1);
    fs::write(root.path().join("main.js"), &oversized).expect("write oversized entry");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("an oversized entry is refused");
    assert!(
        matches!(&error, ScriptError::Module { specifier } if specifier == "main.js"),
        "{error:?}"
    );
    fs::write(root.path().join("main.js"), "import \"./big.js\";").expect("write entry");
    fs::write(root.path().join("big.js"), &oversized).expect("write oversized module");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("an oversized module is refused");
    assert!(
        matches!(&error, ScriptError::Module { specifier } if specifier == "big.js"),
        "{error:?}"
    );
}

#[cfg(unix)]
#[test]
fn directory_and_intermediate_symlinks_are_refused() {
    let outside = write_root(&[("secret.js", "export const secret = true;")]);
    let root = write_root(&[
        ("main.js", "export const x = 1;"),
        ("real/mod.js", "export const mod = true;"),
    ]);
    symlink(outside.path(), root.path().join("linked")).expect("outside directory symlink");
    fs::write(
        root.path().join("main.js"),
        "import \"./linked/secret.js\";",
    )
    .expect("write escape import");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("directory symlink refused");
    assert!(
        matches!(&error, ScriptError::Module { specifier } if specifier == "./linked/secret.js"),
        "{error:?}"
    );
    symlink(root.path().join("real"), root.path().join("alias")).expect("intermediate symlink");
    fs::write(root.path().join("main.js"), "import \"./alias/mod.js\";")
        .expect("write intermediate import");
    let error = super::support::load_at(root.path(), "main.js", HostModules::new(), limits())
        .expect_err("intermediate symlink refused");
    assert!(
        matches!(&error, ScriptError::Module { specifier } if specifier == "./alias/mod.js"),
        "{error:?}"
    );
    let error =
        super::support::load_at(root.path(), "linked/main.js", HostModules::new(), limits())
            .expect_err("entry through a directory symlink refused");
    assert!(
        matches!(&error, ScriptError::Module { specifier } if specifier == "linked/main.js"),
        "{error:?}"
    );
    drop(outside);
}
