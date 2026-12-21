use super::*;

#[test]
fn shared_watch_reads_once_and_does_not_rescan_unrelated_writes() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = crate::normalized_path(dir.path());
    files(
        &root,
        &["src/lib.rs", "Cargo.toml", "log.json", "dist/data/tmp.rs"],
    )?;
    let mut patterns = Patterns::with_exclusions(vec![root.join("dist/data")]);
    let watches = ["**/*.rs", "src/*.rs", "**/*.toml"]
        .map(|glob| PatternInterest::new(root.clone(), glob.into()));
    patterns.set(&watches);
    let initial = drain(&mut patterns, true);
    assert_eq!(initial.len(), 3);
    assert_eq!(patterns.stats.scans, 1);
    assert_eq!(patterns.stats.reads, 2);
    assert_eq!(patterns.stats.bytes, 20);
    assert_eq!(patterns.stats.directories, 3);
    assert!(drain(&mut patterns, false).is_empty());
    assert_eq!((patterns.stats.hits, patterns.stats.reads), (2, 2));
    let hints = HashSet::from([
        root.join("log.json"),
        root.join("dist/data/tmp.rs"),
        root.join("gone.tmp"),
    ]);
    for _ in 0..30 {
        assert!(patterns.advance(&hints, false, false, &|| false).is_empty());
    }
    assert_eq!((patterns.stats.scans, patterns.stats.reads), (2, 2));
    let src = root.join("src/lib.rs");
    let time = std::fs::metadata(&src)?.modified()?;
    std::fs::write(&src, "0123456789")?;
    std::fs::File::options()
        .write(true)
        .open(&src)?
        .set_modified(time)?;
    let events = patterns.advance(&HashSet::from([src.clone()]), false, false, &|| false);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|e| e.changes[0].kind == ScopeChangeKind::Changed)
    );
    assert_eq!((patterns.stats.scans, patterns.stats.reads), (2, 3));
    std::fs::write(&src, "9876543210")?;
    std::fs::File::options()
        .write(true)
        .open(&src)?
        .set_modified(time)?;
    patterns.verify_next();
    assert_eq!(drain(&mut patterns, false).len(), 2);
    assert_eq!(patterns.stats.reads, 5);
    std::fs::remove_dir_all(root.join("src"))?;
    let changes = patterns.advance(&HashSet::from([root.join("src")]), false, false, &|| false);
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .all(|e| e.changes[0].kind == ScopeChangeKind::Removed)
    );
    Ok(())
}

/// Drain bounded repair slices without relying on native notifications or worker scheduling.
fn drain(patterns: &mut Patterns, force: bool) -> Vec<PatternObservation> {
    let mut observations = patterns.advance(&HashSet::new(), true, force, &|| false);
    for _ in 0..1000 {
        if !patterns.pending() {
            return observations;
        }
        observations.extend(patterns.advance(&HashSet::new(), false, false, &|| false));
    }
    panic!("file watch repair did not finish its bounded slices");
}

#[test]
fn file_sync_default_exclusion_prunes_build_tree_before_directory_budget() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let base = crate::normalized_path(root.path());
    std::fs::create_dir(base.join("target"))?;
    for index in 0..4100 {
        std::fs::create_dir(base.join(format!("target/build-{index}")))?;
    }
    std::fs::write(base.join("main.rs"), "source")?;
    let interest = PatternInterest::new(base.clone(), "**/*.rs".into());
    let mut patterns = Patterns::default();
    patterns.set(&[interest]);
    let observations = drain(&mut patterns, true);
    assert!(
        observations
            .iter()
            .all(|observation| observation.error.is_none()),
        "{observations:?}"
    );
    let changes: Vec<_> = observations
        .iter()
        .flat_map(|observation| &observation.changes)
        .collect();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, base.join("main.rs"));
    Ok(())
}

/// Build a small real tree; every fixture is a regular file containing its relative name.
fn files(base: &Path, names: &[&str]) -> anyhow::Result<()> {
    for name in names {
        let path = base.join(name);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, name)?;
    }
    Ok(())
}

fn configure(base: &Path, text: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(base.join(".nb"))?;
    std::fs::write(base.join(rules::CONFIG_PATH), text)?;
    Ok(())
}

fn changed_paths(observations: &[PatternObservation]) -> HashSet<PathBuf> {
    assert!(
        observations
            .iter()
            .all(|observation| observation.error.is_none()),
        "{observations:?}"
    );
    observations
        .iter()
        .flat_map(|observation| observation.changes.iter().map(|change| change.path.clone()))
        .collect()
}

#[test]
fn file_sync_exclusions_apply_to_nested_directories_files_and_hints() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let base = crate::normalized_path(root.path());
    let ignored = [
        "target/build.rs",
        ".git/HEAD.rs",
        ".hg/a.rs",
        ".svn/a.rs",
        "node_modules/a.rs",
        ".venv/a.rs",
        "__pycache__/a.rs",
        "pkg/target/build.rs",
        "logs/deep/no.rs",
        "source/draft.tmp.rs",
    ];
    let kept = [
        "main.rs",
        "target-extra/keep.rs",
        "pkg/my-target/keep.rs",
        "target/generated/schema.rs",
        "logs/deep/keep.rs",
    ];
    files(&base, &ignored)?;
    files(&base, &kept)?;
    configure(
        &base,
        "[fileWatch]\nexclude = ['logs/**', '**/*.tmp.rs']\ninclude = ['target/generated/schema.rs', 'logs/deep/keep.rs']\n",
    )?;
    let interest = PatternInterest::new(base.clone(), "**/*.rs".into());
    let mut patterns = Patterns::default();
    patterns.set(std::slice::from_ref(&interest));
    let observations = drain(&mut patterns, true);
    assert_eq!(
        changed_paths(&observations),
        kept.iter().map(|path| base.join(path)).collect()
    );
    assert_eq!(patterns.entries[&interest].versions.len(), kept.len());

    let hints = ignored.iter().map(|name| base.join(name)).collect();
    assert!(patterns.advance(&hints, false, false, &|| false).is_empty());
    assert!(
        !patterns.pending(),
        "ignored native hints must not restart bulk repair"
    );

    let path = base.join("target/generated/schema.rs");
    std::fs::write(&path, "updated")?;
    let observations = patterns.advance(&HashSet::from([path.clone()]), false, false, &|| false);
    assert!(changed_paths(&observations).contains(&path));
    Ok(())
}

#[test]
fn file_sync_include_route_prunes_large_siblings_inside_excluded_directory() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let base = crate::normalized_path(root.path());
    files(&base, &["target/generated/schema.rs"])?;
    // Including one generated file must not reopen every build directory next to it.
    for index in 0..4100 {
        std::fs::create_dir(base.join(format!("target/build-{index}")))?;
    }
    configure(
        &base,
        "[fileWatch]\ninclude = ['target/generated/schema.rs']\n",
    )?;
    let mut patterns = Patterns::default();
    patterns.set(&[PatternInterest::new(base.clone(), "**/*.rs".into())]);
    assert_eq!(
        changed_paths(&drain(&mut patterns, true)),
        HashSet::from([base.join("target/generated/schema.rs")])
    );
    Ok(())
}

#[test]
fn file_sync_rules_reload_without_false_deletions_and_keep_last_valid_configuration()
-> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let base = crate::normalized_path(root.path());
    files(&base, &["main.rs", "target/generated.rs"])?;
    let interest = PatternInterest::new(base.clone(), "**/*.rs".into());
    let mut patterns = Patterns::default();
    patterns.set(std::slice::from_ref(&interest));
    assert_eq!(
        changed_paths(&drain(&mut patterns, true)),
        HashSet::from([base.join("main.rs")])
    );

    configure(
        &base,
        "[fileWatch]\nuseDefaultExcludes = false\nexclude = ['main.rs']\n",
    )?;
    // A settings hint refreshes immediately, even when no scheduled repair is due.
    let first = patterns.advance(
        &HashSet::from([base.join(rules::CONFIG_PATH)]),
        false,
        false,
        &|| false,
    );
    let mut observations = first;
    observations.extend(drain(&mut patterns, false));
    assert_eq!(
        changed_paths(&observations),
        HashSet::from([base.join("target/generated.rs")])
    );
    assert!(
        observations
            .iter()
            .flat_map(|item| &item.changes)
            .all(|change| change.kind != ScopeChangeKind::Removed)
    );

    configure(&base, "[fileWatch]\nexclude = ['[invalid']\n")?;
    let invalid = drain(&mut patterns, false);
    assert_eq!(
        invalid.iter().filter(|item| item.error.is_some()).count(),
        1
    );
    assert!(
        drain(&mut patterns, false)
            .iter()
            .all(|item| item.error.is_none()),
        "identical errors are reported once"
    );
    assert!(
        !patterns.entries[&interest]
            .versions
            .contains_key(&base.join("main.rs"))
    );
    assert!(
        patterns.entries[&interest]
            .versions
            .contains_key(&base.join("target/generated.rs"))
    );

    std::fs::remove_file(base.join(rules::CONFIG_PATH))?;
    let reset = drain(&mut patterns, false);
    assert_eq!(changed_paths(&reset), HashSet::from([base.join("main.rs")]));
    assert!(
        !patterns.entries[&interest]
            .versions
            .contains_key(&base.join("target/generated.rs"))
    );
    Ok(())
}

#[test]
fn file_sync_nested_pattern_base_uses_project_rules_and_consumer_exceptions() -> anyhow::Result<()>
{
    let root = tempfile::tempdir()?;
    let base = crate::normalized_path(root.path());
    files(
        &base,
        &[
            "pkg/main.rs",
            "pkg/generated/hidden.rs",
            "pkg/cache/hidden.rs",
            "pkg/cache/keep.rs",
        ],
    )?;
    configure(
        &base,
        "[fileWatch]\nexclude = ['pkg/generated/']\ninclude = ['pkg/cache/keep.rs']\n",
    )?;
    let interest = PatternInterest::new(base.join("pkg"), "**/*.rs".into())
        .with_project(&base, &["pkg/cache".into()]);
    let mut patterns = Patterns::default();
    patterns.set(&[interest]);
    assert_eq!(
        changed_paths(&drain(&mut patterns, true)),
        HashSet::from([base.join("pkg/main.rs"), base.join("pkg/cache/keep.rs")])
    );
    Ok(())
}

#[test]
fn file_sync_rules_reject_invalid_paths_unknown_fields_and_oversized_config() -> anyhow::Result<()>
{
    let root = tempfile::tempdir()?;
    let base = crate::normalized_path(root.path());
    files(&base, &["main.rs"])?;
    for invalid in [
        "[fileWatch]\nexclude = ['../outside/**']".to_owned(),
        "[fileWatch]\ninclude = ['C:/outside/**']".to_owned(),
        "[fileWatch]\ninclude = ['/outside/**']".to_owned(),
        "[fileWatch]\nexcludes = ['main.rs']".to_owned(),
        format!("#{}", "x".repeat(65_536)),
    ] {
        configure(&base, &invalid)?;
        let mut patterns = Patterns::default();
        patterns.set(&[PatternInterest::new(base.clone(), "**/*.rs".into())]);
        let observations = drain(&mut patterns, true);
        assert_eq!(
            observations
                .iter()
                .filter(|item| item.error.is_some())
                .count(),
            1,
            "{invalid:.60}"
        );
        assert!(
            observations
                .iter()
                .flat_map(|item| &item.changes)
                .any(|change| change.path == base.join("main.rs"))
        );
    }
    Ok(())
}
