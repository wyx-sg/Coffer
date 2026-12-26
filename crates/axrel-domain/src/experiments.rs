//! Strongly typed experiment flag registry (fail-closed defaults).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentSpec {
    pub key: &'static str,
    pub summary: &'static str,
    pub default_enabled: bool,
    pub requires_restart: bool,
}

pub const EXPERIMENTS: &[ExperimentSpec] = &[];

#[must_use]
pub fn find_experiment(key: &str) -> Option<&'static ExperimentSpec> {
    EXPERIMENTS.iter().find(|spec| spec.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_contains_no_dead_flags() {
        assert!(EXPERIMENTS.is_empty());
        assert!(find_experiment("proxy_task_path_routing").is_none());
        assert!(find_experiment("seatalk_voice_transcribe").is_none());
        assert!(find_experiment("auto_backup_runs_db").is_none());
    }
}
