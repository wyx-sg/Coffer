//! Clean uninstall command invoked by the Settings page.

use coffer_infra::CofferPaths;
use coffer_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};
use coffer_infra::reconciler::user_home_dir;
use coffer_infra::uninstall::{UninstallOptions, UninstallReport};

#[tauri::command]
pub async fn uninstall_coffer(purge_vault: bool, dry_run: bool) -> Result<UninstallReport, String> {
    if purge_vault && !dry_run {
        let task = tauri::async_runtime::spawn_blocking(|| {
            evaluate_hardware_presence("Permanently delete the Coffer vault and master key")
        });
        let outcome = match tokio::time::timeout(std::time::Duration::from_secs(60), task).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => {
                return Err("Touch ID verification task failed".to_owned());
            }
            Err(_) => return Err("Touch ID confirmation timed out".to_owned()),
        };
        match outcome {
            PresenceOutcome::Approved => {}
            PresenceOutcome::Denied => return Err("Touch ID confirmation denied".to_owned()),
            PresenceOutcome::Unavailable(reason) => {
                return Err(format!("Touch ID unavailable: {reason}"));
            }
        }
    }
    let paths = CofferPaths::default_for_build();
    let home = user_home_dir();
    coffer_infra::uninstall::execute(
        &paths,
        &home,
        &UninstallOptions {
            dry_run,
            purge_vault,
        },
    )
}
