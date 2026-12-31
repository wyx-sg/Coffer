//! Privileged `Axrel.app` entrypoint (`CFBundleExecutable`).
//!
//! Early `--daemon` and `migrate from-v1` dispatch runs BEFORE any AppKit / Tauri
//! initialization so launchd mode never pops a Dock icon while sharing the app
//! bundle's Keychain access group.

use std::process::ExitCode;

use axrel_infra::AxrelPaths;

fn main() -> ExitCode {
    axrel_infra::env_hardening::strip_untrusted_proxy_env();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--version") {
        println!("Axrel {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--daemon") {
        return run_daemon_mode();
    }
    if args.first().map(String::as_str) == Some("migrate") {
        return run_migrate_mode(args.get(1..).unwrap_or(&[]));
    }
    if let Err(err) = axrel_desktop::run_gui() {
        eprintln!("Axrel.app failed to start: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|idx| args.get(idx + 1))
        .cloned()
}

fn run_migrate_mode(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("from-v1") {
        eprintln!("Usage: Axrel migrate from-v1 --source <dir> --target <dir> [--json]");
        return ExitCode::FAILURE;
    }
    let Some(source) = arg_value(args, "--source") else {
        eprintln!("missing --source");
        return ExitCode::FAILURE;
    };
    let Some(target) = arg_value(args, "--target") else {
        eprintln!("missing --target");
        return ExitCode::FAILURE;
    };
    let target_key_mode =
        arg_value(args, "--target-key-mode").unwrap_or_else(|| "keychain".to_owned());
    let opts = axrel_infra::migrate_v1::MigrateOptions {
        source: source.into(),
        target: target.into(),
        source_key_file: arg_value(args, "--source-key-file").map(Into::into),
        target_key_mode: target_key_mode.clone(),
        import_active_threads: !args.iter().any(|arg| arg == "--no-import-active-threads"),
        dry_run: args.iter().any(|arg| arg == "--dry-run"),
        force_empty_target: args.iter().any(|arg| arg == "--force-empty-target"),
        target_key_file: arg_value(args, "--target-key-file").map(Into::into),
        allow_keychain: target_key_mode != "file",
    };
    match axrel_infra::migrate_v1::run_migration(&opts) {
        Ok(report) => {
            if args.iter().any(|arg| arg == "--json")
                && let Ok(text) = serde_json::to_string(&report)
            {
                println!("{text}");
            } else {
                println!(
                    "migrated {} secrets -> {}",
                    report.counts.secrets, report.target
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{}: {err}", err.code());
            ExitCode::FAILURE
        }
    }
}

async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn run_daemon_mode() -> ExitCode {
    axrel_infra::env_hardening::strip_untrusted_proxy_env();
    let paths = AxrelPaths::default_for_build();
    let (master_ikm, _origin) = match axrel_infra::master_key::load_or_init_master_key(&paths) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("axrel daemon master key error: {err}");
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
        axrel_daemon::serve_uds(paths, master_ikm.as_slice(), wait_for_shutdown()).await
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("axrel daemon exited with error: {err}");
            ExitCode::FAILURE
        }
    }
}
