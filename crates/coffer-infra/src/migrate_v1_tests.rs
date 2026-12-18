use std::path::PathBuf;

use super::{MigrateOptions, validate_targets};
use crate::migrate_v1_types::MigrateError;

fn options(source: PathBuf, target: PathBuf) -> MigrateOptions {
    MigrateOptions {
        source,
        target,
        source_key_file: None,
        target_key_mode: "file".to_owned(),
        import_active_threads: true,
        dry_run: true,
        force_empty_target: false,
        target_key_file: None,
        allow_keychain: false,
    }
}

#[test]
fn rejects_reverse_overlap_home_and_root_targets() {
    let base = std::env::temp_dir().join(format!("coffer-mig-validate-{}", std::process::id()));
    let source = base.join("nested").join("source");
    let parent = base.join("nested");
    let opts = options(source.clone(), parent.clone());
    let err = validate_targets(&opts, &source, &parent).unwrap_err();
    assert!(matches!(err, MigrateError::TargetOverlapsSource(_, _)));
    assert_eq!(err.code(), "target_overlaps_source");

    let home = crate::reconciler::user_home_dir();
    let opts = options(source.clone(), home.clone());
    let err = validate_targets(&opts, &source, &home).unwrap_err();
    assert!(matches!(err, MigrateError::UnsafeTarget(_)));
    assert_eq!(err.code(), "unsafe_target");

    let root = PathBuf::from("/");
    let opts = options(source.clone(), root.clone());
    let err = validate_targets(&opts, &source, &root).unwrap_err();
    assert!(matches!(err, MigrateError::UnsafeTarget(_)));
}
