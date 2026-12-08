fn main() {
    println!("cargo:rustc-check-cfg=cfg(ov_graphite)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let gpu = (os == "windows" && arch == "x86_64") || (os == "linux" && (arch == "x86_64" || arch == "aarch64"));
    if gpu {
        println!("cargo:rustc-cfg=ov_graphite");
    }
}
