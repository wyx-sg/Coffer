fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=native/coffer_macos.m");
    let feature_enabled = std::env::var_os("CARGO_FEATURE_MACOS_PRIVILEGED").is_some();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if !feature_enabled || target_os != "macos" {
        return;
    }
    let out_dir = std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_owned());
    let obj = format!("{out_dir}/coffer_macos.o");
    let lib = format!("{out_dir}/libcoffer_macos.a");
    let status = std::process::Command::new("cc")
        .args([
            "-fobjc-arc",
            "-c",
            "native/coffer_macos.m",
            "-o",
            &obj,
            "-framework",
            "Foundation",
            "-framework",
            "Security",
            "-framework",
            "LocalAuthentication",
        ])
        .status();
    match status {
        Ok(s) if s.success() => {}
        _ => {
            println!("cargo:warning=failed to compile native/coffer_macos.m");
            return;
        }
    }
    let ar_status = std::process::Command::new("ar")
        .args(["rcs", &lib, &obj])
        .status();
    if !matches!(ar_status, Ok(s) if s.success()) {
        println!("cargo:warning=failed to archive libcoffer_macos.a");
        return;
    }
    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=coffer_macos");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=Security");
    println!("cargo:rustc-link-lib=framework=LocalAuthentication");
}
