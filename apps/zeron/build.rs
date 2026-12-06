fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let plist = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dist/macos/Info-unbundled.plist");
        println!("cargo:rerun-if-changed={}", plist.display());
        println!(
            "cargo:rustc-link-arg-bin=piton=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plist.display()
        );
    }
    println!("cargo:rerun-if-changed=../../dist/windows/piton.rc");
    println!("cargo:rerun-if-changed=../../dist/windows/piton.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-env-changed=PITON_ENGINE_VERSION");
        let version = std::env::var("PITON_ENGINE_VERSION")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
        let numeric = env!("CARGO_PKG_VERSION")
            .split('-')
            .next()
            .unwrap()
            .replace('.', ",");
        let macros = [
            format!("PITON_FILE_VERSION={numeric},0"),
            format!("PITON_VERSION_STRING=\"{version}\""),
        ];
        embed_resource::compile_for(
            "../../dist/windows/piton.rc",
            &["piton", "piton-engine"],
            &macros,
        )
        .manifest_required()
        .expect("Windows app icon resource compilation failed");
    }
}
