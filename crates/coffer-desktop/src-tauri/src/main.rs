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
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("failed to initialize tokio runtime");
        return ExitCode::FAILURE;
    };

    let paths = CofferPaths::default_for_build();
    let dev_key = b"coffer-v2-dev-ephemeral-key-32b!";
    let result = rt.block_on(async move {
        coffer_daemon::serve_uds(paths, dev_key, async {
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
