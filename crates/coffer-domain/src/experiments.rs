//! Strongly typed experiment flag registry (fail-closed defaults).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentSpec {
    pub key: &'static str,
    pub summary: &'static str,
    pub default_enabled: bool,
    pub requires_restart: bool,
}

pub const EXPERIMENTS: &[ExperimentSpec] = &[
    ExperimentSpec {
        key: "proxy_task_path_routing",
        summary: "Route /t/<task_id>/<provider>/... proxy paths for task attribution",
        default_enabled: false,
        requires_restart: false,
    },
    ExperimentSpec {
        key: "seatalk_voice_transcribe",
        summary: "Enable explicit voice transcription for SeaTalk voice messages",
        default_enabled: false,
        requires_restart: false,
    },
];

#[must_use]
pub fn find_experiment(key: &str) -> Option<&'static ExperimentSpec> {
    EXPERIMENTS.iter().find(|spec| spec.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_defaults_closed_and_rejects_unknown() {
        assert!(EXPERIMENTS.iter().all(|spec| !spec.default_enabled));
        assert!(find_experiment("proxy_task_path_routing").is_some());
        assert!(find_experiment("auto_backup_runs_db").is_none());
    }
}
