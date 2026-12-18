//! Safe default working-directory selection for channel turns.

use std::path::{Path, PathBuf};

use crate::CofferPaths;

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_inside_or_equal(candidate: &Path, root: &Path) -> bool {
    let candidate = canonical(candidate);
    let root = canonical(root);
    candidate == root || candidate.starts_with(&root)
}

/// Pick an allowed directory that is never inside Coffer's own home.
#[must_use]
pub(super) fn pick_cwd(
    paths: &CofferPaths,
    preferred: Option<String>,
    directories: &[String],
) -> String {
    if let Some(chosen) = preferred
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            directories
                .iter()
                .map(|value| value.trim().to_owned())
                .find(|value| !value.is_empty())
        })
    {
        return chosen;
    }
    let home = crate::reconciler::user_home_dir();
    if home.is_dir() && !is_inside_or_equal(&home, paths.home()) {
        return home.display().to_string();
    }
    let temp = std::env::temp_dir();
    if !is_inside_or_equal(&temp, paths.home()) {
        return temp.display().to_string();
    }
    ".".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_cwd_never_falls_back_to_coffer_home() {
        let base = std::env::temp_dir().join(format!(
            "coffer-cwd-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let paths = CofferPaths::new(base.join(".coffer-v2"));
        let chosen = pick_cwd(&paths, None, &[]);
        assert_ne!(chosen, paths.home().display().to_string());
        assert!(!Path::new(&chosen).starts_with(paths.home()));
        assert_eq!(
            pick_cwd(&paths, None, &["/tmp/workspace".to_owned()]),
            "/tmp/workspace"
        );
        assert_eq!(
            pick_cwd(
                &paths,
                Some("/tmp/pref".to_owned()),
                &["/tmp/workspace".to_owned()]
            ),
            "/tmp/pref"
        );
    }
}
