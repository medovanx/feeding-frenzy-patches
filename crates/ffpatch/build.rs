// Windows treats a program whose name has "patch" in it as an installer and asks for
// administrator rights, unless the program says it runs as the user who started it. The
// patcher only writes into the game folder, so it says so in an embedded manifest.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='asInvoker' uiAccess='false'");
    }
}
