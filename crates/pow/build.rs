fn main() {
    let root = "vendor/hashwx";
    println!("cargo:rerun-if-changed={root}");
    let mut build = cc::Build::new();
    build
        .include(format!("{root}/include"))
        .define("HASHWX_STATIC", None)
        .std("c11");
    for source in [
        "compiler",
        "compiler_a64",
        "compiler_wasm",
        "compiler_x86",
        "context",
        "hashwx",
        "program",
        "program_exec",
        "siphash_rng",
        "virtual_memory",
    ] {
        build.file(format!("{root}/src/{source}.c"));
    }
    // Preserve upstream assertions in development. C and Rust release modes must agree.
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        build.define("NDEBUG", None);
    }
    build.compile("hashwx");
}
