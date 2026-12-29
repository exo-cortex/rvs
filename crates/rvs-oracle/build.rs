//! Builds vis_avs' WDL-EEL2 (plus `src/eel_glue.c`) for the EEL oracle, only
//! for 32-bit x86: vis_avs runs EEL2's x86-32 code generator, and the x86-64
//! one (SSE) behaves differently.

use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(eel_oracle)");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86") {
        return;
    }
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let eel2 = manifest.join("../../../vis_avs/avs/3rdparty/WDL-EEL2/eel2");
    let sources = [
        "nseel-caltab.c",
        "nseel-cfunc.c",
        "nseel-compiler.c",
        "nseel-eval.c",
        "nseel-lextab.c",
        "nseel-ram.c",
        "nseel-yylex.c",
    ];
    let mut build = cc::Build::new();
    // Flags from vis_avs' CMakeLists.txt (avs_eel target).
    build
        .include(&eel2)
        .flag("-masm=att")
        .flag("-w")
        .opt_level(2);
    for s in sources {
        build.file(eel2.join(s));
        println!("cargo::rerun-if-changed={}", eel2.join(s).display());
    }
    build.file(manifest.join("src/eel_glue.c"));
    println!("cargo::rerun-if-changed=src/eel_glue.c");
    build.compile("nseel");
    println!("cargo::rustc-cfg=eel_oracle");
}
