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
