//! Zero-Keychain-entitlement `coffer` CLI entrypoint.

use std::process::ExitCode;

use coffer_app::collect_status;
use coffer_domain::RequestState;
use coffer_infra::HostEnvironment;
use coffer_ipc::AgentErrorEnvelope;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_mode = args.iter().any(|arg| arg == "--json");
    let command = args.first().map(String::as_str).unwrap_or("status");

    match command {
        "status" | "doctor" => {
            let env = HostEnvironment::new();
            let snapshot = collect_status(&env);
            if json_mode {
                println!("{}", snapshot.to_json());
            } else {
                println!(
                    "coffer {}  tier={}  daemon={}  home={}",
                    snapshot.version,
                    snapshot.security_tier.as_str(),
                    if snapshot.daemon_running {
                        "running"
                    } else {
                        "stopped"
                    },
                    snapshot.home_dir,
                );
            }
            ExitCode::SUCCESS
        }
        "--help" | "-h" | "help" => {
            println!("coffer — local-first AI agent control plane & secret vault");
            println!("\nCommands:\n  status [--json]   Show daemon and security tier status");
            println!("  doctor [--json]   Run environment and boundary diagnostics");
            ExitCode::SUCCESS
        }
        other => {
            let err = AgentErrorEnvelope {
                error_code: "unknown_command",
                message: format!("unknown command '{other}'"),
                request_state: RequestState::NotSent,
                next_action: "Run `coffer --help` to see available commands",
            };
            if json_mode {
                eprintln!("{}", err.to_json());
            } else {
                eprintln!("error: {} ({})", err.message, err.next_action);
            }
            ExitCode::from(2)
        }
    }
}
