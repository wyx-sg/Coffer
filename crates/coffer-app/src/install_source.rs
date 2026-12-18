//! Pure install-source classification used to guard in-app updates.

use std::path::{Path, PathBuf};

/// Standard location of the installed application bundle.
pub const STANDARD_APP_BUNDLE: &str = "/Applications/Coffer.app";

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

/// Locate the enclosing `.app` bundle for an executable path without touching the filesystem.
#[must_use]
pub fn app_bundle_from_executable(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("app"))
        .map(Path::to_path_buf)
}

/// Classify the install source from the app bundle path and the Caskroom entries that exist.
///
/// Only the standard `/Applications/Coffer.app` bundle (or a bundle staged inside a
/// Caskroom entry) is treated as Homebrew-managed; a stray Caskroom directory never
/// blocks updates for a DMG-installed app elsewhere.
#[must_use]
pub fn classify_install_source(
    app_bundle: Option<&Path>,
    existing_caskroom_entries: &[&Path],
) -> InstallSource {
    let Some(bundle) = app_bundle else {
        return InstallSource::Direct;
    };
    let caskroom_present = existing_caskroom_entries
        .iter()
        .any(|entry| entry.file_name().and_then(|name| name.to_str()) == Some("coffer"));
    if !caskroom_present {
        return InstallSource::Direct;
    }
    let standard_bundle = Path::new(STANDARD_APP_BUNDLE);
    let staged_inside_caskroom = existing_caskroom_entries
        .iter()
        .any(|entry| bundle.starts_with(entry));
    if bundle == standard_bundle || staged_inside_caskroom {
        InstallSource::HomebrewCask
    } else {
        InstallSource::Direct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let bundle = PathBuf::from("/Applications/Coffer.app");
        let arm = PathBuf::from("/opt/homebrew/Caskroom/coffer");
        let intel = PathBuf::from("/usr/local/Caskroom/coffer");

        assert_eq!(
            classify_install_source(Some(&bundle), &[arm.as_path()]),
            InstallSource::HomebrewCask
        );
        assert_eq!(
            classify_install_source(Some(&bundle), &[intel.as_path()]),
            InstallSource::HomebrewCask
        );
        assert_eq!(
            classify_install_source(Some(&bundle), &[]),
            InstallSource::Direct
        );
    }

    #[test]
    fn ignores_stray_caskroom_for_other_bundles() {
        let other = PathBuf::from("/Users/me/Downloads/Coffer.app");
        let caskroom = PathBuf::from("/opt/homebrew/Caskroom/coffer");
        assert_eq!(
            classify_install_source(Some(&other), &[caskroom.as_path()]),
            InstallSource::Direct
        );
        assert_eq!(
            classify_install_source(None, &[caskroom.as_path()]),
            InstallSource::Direct
        );
    }
}
