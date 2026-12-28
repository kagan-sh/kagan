#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
#[test]
fn the_build_script_writes_the_windows_icon_and_manifest() {
    let script = std::fs::read_to_string(std::path::Path::new(env!("OUT_DIR")).join("kagan.rc"))
        .expect("the build script wrote kagan.rc");
    assert!(script.contains("1 ICON \""), "{script}");
    assert!(script.contains("#define RT_MANIFEST 24\n"), "{script}");
    assert!(script.contains("\n1 RT_MANIFEST \""), "{script}");
    assert!(
        script.trim_end().ends_with("kagan.manifest.xml\""),
        "{script}"
    );
    let manifest = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/windows/kagan.manifest.xml"),
    )
    .expect("the Windows manifest is committed");
    assert!(
        manifest.contains("Microsoft.Windows.Common-Controls"),
        "{manifest}"
    );
}

#[test]
fn release_ms_does_not_enable_kg_kit_test_support_on_kg_ui() {
    // A release build does not change feature resolution. The normal tree is the check.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("cargo")
        .current_dir(root)
        .args([
            "tree",
            "-e",
            "normal,features",
            "-p",
            "kg-ui",
            "--prefix",
            "none",
        ])
        .output()
        .expect("cargo tree");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        assert!(
            !(line.contains("kg-kit") && line.contains("test-support")),
            "kg-ui enables kg-kit test-support in normal deps: {line}"
        );
    }
}
