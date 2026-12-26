fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=native/axrel_macos.m");
    let feature_enabled = std::env::var_os("CARGO_FEATURE_MACOS_PRIVILEGED").is_some();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if !feature_enabled || target_os != "macos" {
        return;
    }
    let out_dir = std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_owned());
    let obj = format!("{out_dir}/axrel_macos.o");
    let lib = format!("{out_dir}/libaxrel_macos.a");
    let is_release = std::env::var("PROFILE").as_deref() == Ok("release")
        || std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none();

    let mut cc_args = vec![
        "-fobjc-arc",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-c",
        "native/axrel_macos.m",
        "-o",
        &obj,
    ];
    if is_release {
        cc_args.push("-DAXREL_RELEASE_BUILD=1");
    }

    let cc_out = match std::process::Command::new("cc").args(&cc_args).output() {
        Ok(out) => out,
        Err(err) => {
            eprintln!("error: failed to spawn cc for native/axrel_macos.m: {err}");
            std::process::exit(1);
        }
    };
    if !cc_out.status.success() {
        eprintln!(
            "error: cc failed compiling native/axrel_macos.m (status {:?}):\n{}",
            cc_out.status.code(),
            String::from_utf8_lossy(&cc_out.stderr)
        );
        std::process::exit(1);
    }

    let ar_out = match std::process::Command::new("ar")
        .args(["rcs", &lib, &obj])
        .output()
    {
        Ok(out) => out,
        Err(err) => {
            eprintln!("error: failed to spawn ar for libaxrel_macos.a: {err}");
            std::process::exit(1);
        }
    };
    if !ar_out.status.success() {
        eprintln!(
            "error: ar failed archiving libaxrel_macos.a (status {:?}):\n{}",
            ar_out.status.code(),
            String::from_utf8_lossy(&ar_out.stderr)
        );
        std::process::exit(1);
    }

    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=axrel_macos");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=Security");
    println!("cargo:rustc-link-lib=framework=LocalAuthentication");
}
