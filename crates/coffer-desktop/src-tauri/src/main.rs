//! Privileged `Coffer.app` entrypoint (`CFBundleExecutable`).
//!
//! Early `--daemon` dispatch runs BEFORE any AppKit / Tauri initialization so the
//! macOS `LaunchAgent` (`LimitLoadToSessionType = Aqua`) never pops a Dock icon
//! while sharing the app bundle's `embedded.provisionprofile` and Keychain access group.

use std::process::ExitCode;

use coffer_infra::CofferPaths;

fn main() -> ExitCode {
    let is_daemon = std::env::args().skip(1).any(|arg| arg == "--daemon");
    if is_daemon {
        return run_daemon_mode();
    }

    // GUI shell bootstrap (Tauri 2 runtime hooks in when building `Coffer.app` bundle).
    println!("Coffer.app desktop shell (run with `--daemon` for UDS control plane)");
    ExitCode::SUCCESS
}

fn run_daemon_mode() -> ExitCode {
    // Strip proxy/CA environment variables before the process becomes multi-threaded.
    coffer_infra::env_hardening::strip_untrusted_proxy_env();
    let paths = CofferPaths::default_for_build();
    let (master_ikm, _origin) = match coffer_infra::master_key::load_or_init_master_key(&paths) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("coffer daemon master key error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("failed to initialize tokio runtime");
        return ExitCode::FAILURE;
    };

    let result = rt.block_on(async move {
        coffer_daemon::serve_uds(paths, master_ikm.as_slice(), async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
    });

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("coffer daemon exited with error: {err}");
            ExitCode::FAILURE
        }
    }
}
