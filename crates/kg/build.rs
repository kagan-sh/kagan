fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // clap's debug-build command tree sits close to Windows' 1 MB stack;
        // one more subcommand overflows it. 8 MB matches the other platforms.
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
    let root = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR")?).join("../..");
    let icon = root.join("assets/brand/kagan.ico");
    // The kit builds GPUI Fast with `windows-manifest-provided-by-host`, and the window's
    // dialogs import Common Controls v6, so the app embeds the manifest itself (decision 377).
    let manifest = root.join("assets/windows/kagan.manifest.xml");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed={}", manifest.display());
    let out = std::path::Path::new(&std::env::var("OUT_DIR")?).join("kagan.rc");
    let icon = icon.display().to_string().replace('\\', "\\\\");
    let manifest = manifest.display().to_string().replace('\\', "\\\\");
    std::fs::write(
        &out,
        format!("#define RT_MANIFEST 24\n1 ICON \"{icon}\"\n1 RT_MANIFEST \"{manifest}\"\n"),
    )
    .map_err(|error| format!("cannot write the kagan resources: {error}"))?;
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_required()
        .map_err(|error| format!("cannot embed the kagan resources: {error}"))?;
    Ok(())
}
