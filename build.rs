use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    embed_resource::compile("assets/voltray.rc", embed_resource::NONE).manifest_optional().unwrap();

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        embed_resource::compile("assets/manifest.rc", embed_resource::NONE).manifest_optional().unwrap();
        return;
    }
    // MinGW links its own `default-manifest.o`. A file with that name in a folder that is
    // searched first replaces it, instead of leaving two manifests in the program.
    let out = env::var("OUT_DIR").unwrap();
    let status = Command::new("windres")
        .args(["--include-dir", "assets", "assets/manifest.rc", "-O", "coff", "-o"])
        .arg(format!("{out}/default-manifest.o"))
        .status();
    assert!(status.is_ok_and(|s| s.success()), "windres could not compile the manifest");
    println!("cargo:rustc-link-arg-bins=-B{out}");
}
