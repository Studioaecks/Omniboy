//! Puts Omniboy's icon into the program file on Windows, so the file shows
//! it in file lists, and with it the few lines that tell Windows the
//! program hands it file names in UTF-8. Both come from `src/icon.rs`;
//! nothing is read from the disk but that.

#[allow(dead_code)]
#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    let target = |what: &str| std::env::var(format!("CARGO_CFG_TARGET_{what}")).unwrap_or_default();
    // Microsoft's linker takes a compiled resource file as it is. Other
    // linkers want it converted by a tool that may not be installed, and
    // the Windows packages are built with Microsoft's, so those builds go
    // without: their window still shows the icon, but a core that opens
    // files the old way finds only names in the system's own alphabet.
    if target("OS") != "windows" || target("ENV") != "msvc" {
        return;
    }
    let Some(out) = std::env::var_os("OUT_DIR") else {
        return;
    };
    let file = std::path::Path::new(&out).join("omniboy.res");
    match std::fs::write(&file, icon::res()) {
        Ok(()) => println!("cargo:rustc-link-arg-bins={}", file.display()),
        Err(e) => println!("cargo:warning=the icon was not put into the program: {e}"),
    }
}
