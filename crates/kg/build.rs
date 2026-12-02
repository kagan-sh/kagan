fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Apple's ld64 indexes only 16 MB of unwind tables (Cargo.toml), and the
        // app is the link whose unwind tables grow with gpui-shell, so it keeps lld.
        // A rustflags entry would reach every proc macro and build script as well,
        // and those then can no longer be cached.
        println!("cargo:rustc-link-arg-bins=-fuse-ld=lld");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // clap's debug-build command tree sits close to Windows' 1 MB stack;
        // one more subcommand overflows it. 8 MB matches the other platforms.
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR")?;
    let icon = std::path::Path::new(&manifest).join("../../assets/brand/kagan.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let out = std::path::Path::new(&std::env::var("OUT_DIR")?).join("kagan.rc");
    let path = icon.display().to_string().replace('\\', "\\\\");
    std::fs::write(&out, format!("1 ICON \"{path}\"\n"))
        .map_err(|error| format!("cannot write the kagan icon resource: {error}"))?;
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_required()
        .map_err(|error| format!("cannot embed the kagan icon: {error}"))?;
    Ok(())
}
