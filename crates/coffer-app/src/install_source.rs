//! Pure install-source classification used to guard in-app updates.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Standard location of the installed application bundle.
pub const STANDARD_APP_BUNDLE: &str = "/Applications/Coffer.app";

/// Firmlinked Data-volume spelling of the standard application bundle.
pub const DATA_VOLUME_APP_BUNDLE: &str = "/System/Volumes/Data/Applications/Coffer.app";

/// Homebrew Cask metadata locations for the `coffer` cask.
pub const CASKROOM_ENTRIES: [&str; 2] = [
    "/opt/homebrew/Caskroom/coffer",
    "/usr/local/Caskroom/coffer",
];

/// Command that updates a Homebrew Cask installation without breaking its metadata.
pub const BREW_UPGRADE_COMMAND: &str = "brew upgrade --cask coffer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallSource {
    Direct,
    HomebrewCask,
}

impl InstallSource {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::HomebrewCask => "homebrew_cask",
        }
    }
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

/// Candidate Caskroom entries including `$HOMEBREW_PREFIX/Caskroom/coffer`.
#[must_use]
pub fn caskroom_entries() -> Vec<PathBuf> {
    let mut entries = Vec::new();
    if let Some(prefix) = env::var_os("HOMEBREW_PREFIX").filter(|value| !value.is_empty()) {
        entries.push(PathBuf::from(prefix).join("Caskroom").join("coffer"));
    }
    for raw in CASKROOM_ENTRIES {
        let path = PathBuf::from(raw);
        if !entries.contains(&path) {
            entries.push(path);
        }
    }
    entries
}

fn standard_app_bundles_for_home(home: Option<&Path>) -> Vec<PathBuf> {
    let mut bundles = vec![
        PathBuf::from(STANDARD_APP_BUNDLE),
        PathBuf::from(DATA_VOLUME_APP_BUNDLE),
    ];
    if let Some(home) = home {
        bundles.push(home.join("Applications").join("Coffer.app"));
    }
    bundles
}

/// Locate the enclosing `.app` bundle for an executable path without touching the filesystem.
#[must_use]
pub fn app_bundle_from_executable(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("app"))
        .map(Path::to_path_buf)
}

/// True only when a Caskroom `coffer` directory actually contains install metadata
/// (a version directory or a populated `.metadata` directory) — a stale empty
/// Caskroom folder never counts.
#[must_use]
pub fn caskroom_entry_has_install(entry: &Path) -> bool {
    let Ok(children) = fs::read_dir(entry) else {
        return false;
    };
    for child in children.flatten() {
        let name = child.file_name();
        let name = name.to_string_lossy();
        if name == ".metadata" {
            if let Ok(meta) = fs::read_dir(child.path())
                && meta
                    .flatten()
                    .any(|item| !item.file_name().to_string_lossy().starts_with('.'))
            {
                return true;
            }
            continue;
        }
        if !name.starts_with('.') && child.path().is_dir() {
            return true;
        }
    }
    false
}

fn caskroom_name(entry: &Path) -> bool {
    entry.file_name().and_then(|name| name.to_str()) == Some("coffer")
}

fn bundle_inside_entry(bundle: &Path, entry: &Path) -> bool {
    if bundle.starts_with(entry) {
        return true;
    }
    let Ok(canonical_bundle) = fs::canonicalize(bundle) else {
        return false;
    };
    fs::canonicalize(entry)
        .is_ok_and(|canonical_entry| canonical_bundle.starts_with(canonical_entry))
}

fn is_standard_bundle(bundle: &Path, standard_bundles: &[PathBuf]) -> bool {
    if standard_bundles.iter().any(|standard| standard == bundle) {
        return true;
    }
    let Ok(canonical_bundle) = fs::canonicalize(bundle) else {
        return false;
    };
    standard_bundles
        .iter()
        .any(|standard| fs::canonicalize(standard).is_ok_and(|path| path == canonical_bundle))
}

fn classify_with_home(
    app_bundle: Option<&Path>,
    existing_caskroom_entries: &[&Path],
    home: Option<&Path>,
) -> InstallSource {
    let Some(bundle) = app_bundle else {
        return InstallSource::Direct;
    };
    let caskroom_installed = existing_caskroom_entries
        .iter()
        .any(|entry| caskroom_name(entry) && caskroom_entry_has_install(entry));
    let staged_inside_caskroom = existing_caskroom_entries
        .iter()
        .any(|entry| caskroom_name(entry) && bundle_inside_entry(bundle, entry));
    if staged_inside_caskroom {
        return InstallSource::HomebrewCask;
    }
    let standard_bundles = standard_app_bundles_for_home(home);
    if caskroom_installed && is_standard_bundle(bundle, &standard_bundles) {
        InstallSource::HomebrewCask
    } else {
        InstallSource::Direct
    }
}

/// Classify the install source from the app bundle path and candidate Caskroom entries.
///
/// An empty stale Caskroom directory never classifies as Homebrew. A real installed
/// Caskroom entry only marks the standard `/Applications`, Data-volume, or
/// `~/Applications` bundle (or a bundle staged inside the Caskroom) as Homebrew-managed.
#[must_use]
pub fn classify_install_source(
    app_bundle: Option<&Path>,
    existing_caskroom_entries: &[&Path],
) -> InstallSource {
    let home = home_dir();
    classify_with_home(app_bundle, existing_caskroom_entries, home.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let id = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "coffer-install-source-{label}-{}-{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn derives_bundle_from_executable() {
        assert_eq!(
            app_bundle_from_executable(Path::new("/Applications/Coffer.app/Contents/MacOS/Coffer")),
            Some(PathBuf::from("/Applications/Coffer.app"))
        );
        assert_eq!(
            app_bundle_from_executable(Path::new("/tmp/target/debug/coffer-desktop")),
            None
        );
    }

    #[test]
    fn detects_homebrew_cask_install_from_standard_paths() {
        let tmp = TempDir::new("standard");
        let arm = tmp.0.join("Caskroom").join("coffer");
        fs::create_dir_all(arm.join("1.0.0")).unwrap();
        let arm_entry = arm.clone();
        let bundle = PathBuf::from("/Applications/Coffer.app");
        assert_eq!(
            classify_with_home(Some(&bundle), &[arm_entry.as_path()], None),
            InstallSource::HomebrewCask
        );
        assert_eq!(
            classify_with_home(
                Some(Path::new("/System/Volumes/Data/Applications/Coffer.app")),
                &[arm_entry.as_path()],
                None
            ),
            InstallSource::HomebrewCask
        );
        let user_bundle = PathBuf::from("/Users/me/Applications/Coffer.app");
        assert_eq!(
            classify_with_home(
                Some(&user_bundle),
                &[arm_entry.as_path()],
                Some(Path::new("/Users/me"))
            ),
            InstallSource::HomebrewCask
        );
        assert_eq!(
            classify_install_source(Some(&bundle), &[]),
            InstallSource::Direct
        );
    }

    #[test]
    fn empty_stale_caskroom_directory_does_not_false_positive() {
        let tmp = TempDir::new("stale");
        let arm = tmp.0.join("Caskroom").join("coffer");
        fs::create_dir_all(&arm).unwrap();
        let bundle = PathBuf::from("/Applications/Coffer.app");
        assert!(!caskroom_entry_has_install(&arm));
        assert_eq!(
            classify_with_home(Some(&bundle), &[arm.as_path()], None),
            InstallSource::Direct
        );
    }

    #[test]
    fn metadata_directory_counts_and_other_bundles_stay_direct() {
        let tmp = TempDir::new("metadata");
        let arm = tmp.0.join("Caskroom").join("coffer");
        fs::create_dir_all(arm.join(".metadata").join("1.0.0")).unwrap();
        let other = PathBuf::from("/Users/me/Downloads/Coffer.app");
        assert!(caskroom_entry_has_install(&arm));
        assert_eq!(
            classify_with_home(Some(&other), &[arm.as_path()], Some(Path::new("/Users/me"))),
            InstallSource::Direct
        );
        assert_eq!(
            classify_install_source(None, &[arm.as_path()]),
            InstallSource::Direct
        );
    }
}
