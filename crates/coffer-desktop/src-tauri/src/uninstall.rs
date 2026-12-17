//! Clean uninstall command invoked by the Settings page.

use coffer_infra::CofferPaths;
use coffer_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};
use coffer_infra::reconciler::user_home_dir;
use coffer_infra::uninstall::{UninstallOptions, UninstallReport};

#[tauri::command]
pub async fn uninstall_coffer(purge_vault: bool, dry_run: bool) -> Result<UninstallReport, String> {
    if purge_vault && !dry_run {
        match evaluate_hardware_presence("Permanently delete the Coffer vault and master key") {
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
