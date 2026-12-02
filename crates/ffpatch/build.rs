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
        // The exe's icon (icon.ico, made by bin/icon/make_icon.py): written into a .res the
        // linker takes as it is, so no resource compiler is needed.
        println!("cargo:rerun-if-changed=icon.ico");
        let res = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon.res");
        std::fs::write(&res, icon_res(&std::fs::read("icon.ico").expect("icon.ico"))).unwrap();
        println!("cargo:rustc-link-arg-bins={}", res.display());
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

/// A .res file holding an .ico's images (RT_ICON 1..n) and their group (RT_GROUP_ICON 1).
fn icon_res(ico: &[u8]) -> Vec<u8> {
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap());
    let mut out = Vec::new();
    let mut entry = |kind: u16, id: u16, flags: u16, data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes()); // header size
        for v in [0xffff, kind, 0xffff, id] {
            out.extend_from_slice(&u16::to_le_bytes(v));
        }
        out.extend_from_slice(&0u32.to_le_bytes()); // data version
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0x0409u16.to_le_bytes()); // English (US)
        out.extend_from_slice(&[0; 8]); // version, characteristics
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    // The empty entry every .res starts with.
    entry(0, 0, 0, &[]);
    let count = u16_at(4);
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&count.to_le_bytes());
    for i in 0..count as usize {
        let e = 6 + 16 * i;
        let (size, offset) = (u32_at(e + 8) as usize, u32_at(e + 12) as usize);
        entry(3, i as u16 + 1, 0x1010, &ico[offset..offset + size]);
        group.extend_from_slice(&ico[e..e + 12]); // width .. bytes in image
        group.extend_from_slice(&(i as u16 + 1).to_le_bytes());
    }
    entry(14, 1, 0x1030, &group);
    out
}
