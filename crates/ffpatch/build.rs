// Windows treats a program whose name has "patch" in it as an installer and asks for
// administrator rights, unless the program says it runs as the user who started it. The
// patcher only writes into the game folder, so it says so in an embedded manifest.
//
// A release build carries ffmod.dll inside it: build ffmod first, then set FFPATCH_EMBED_DLL
// to the built ffmod.dll when building ffpatch (the release workflow does this). Without
// it, ffpatch copies the ffmod.dll that sits next to it (a development build).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='asInvoker' uiAccess='false'");
    }
    println!("cargo:rustc-check-cfg=cfg(embed_ffmod)");
    println!("cargo:rerun-if-env-changed=FFPATCH_EMBED_DLL");
    if let Ok(dll) = std::env::var("FFPATCH_EMBED_DLL") {
        // As given, or from the repo's top folder (build scripts run in the crate's folder).
        let repo = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
        let path = std::fs::canonicalize(&dll)
            .or_else(|_| std::fs::canonicalize(repo.join(&dll)))
            .unwrap_or_else(|_| panic!("FFPATCH_EMBED_DLL: {dll} not found"));
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-env=FFMOD_DLL={}", path.display());
        println!("cargo:rustc-cfg=embed_ffmod");
    }
}
