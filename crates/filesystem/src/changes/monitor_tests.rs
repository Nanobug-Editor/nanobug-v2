use super::*;
use std::fs;

#[test]
fn runtime_writes_do_not_invalidate_plugins_or_hide_explicit_reads() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let base = normalized_path(root.path());
    let data = base.join("dist/data");
    fs::create_dir_all(&data)?;
    let path = data.join("state.json");
    fs::write(&path, "old")?;
    let paths = std::slice::from_ref(&path);
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(60),
    });
    monitor.set_runtime_roots(&[data]);
    monitor.set_scopes(vec![super::super::ScopeInterest {
        path: base,
        recursive: true,
    }]);
    let now = Instant::now();
    assert!(has_text(&drain(&mut monitor, paths, &[], 128, now), b"old"));
    fs::write(&path, "new")?;
    monitor.sender.try_send(Ok(Event::new(EventKind::Modify(
        notify::event::ModifyKind::Any,
    ))
    .add_path(path.clone())))?;
    monitor.observe_at(paths, &[], 128, false, now + Duration::from_secs(1));
    let batch = drain(&mut monitor, paths, &[], 128, now + Duration::from_secs(2));
    assert!(batch.scopes.is_empty());
    assert!(has_text(&batch, b"new"));
    Ok(())
}

#[test]
fn healthy_native_watches_avoid_short_interval_polling_but_loss_repairs_immediately()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = normalized_path(dir.path());
    let mut monitor = FileMonitor::new();
    monitor.set_scopes(vec![super::super::ScopeInterest {
        path: root,
        recursive: true,
    }]);
    let now = Instant::now();
    monitor.observe_at(&[], &[], 0, false, now);
    if monitor.watches_complete {
        assert!(monitor.poll_at >= now + Duration::from_secs(30));
        assert!(
            monitor
                .observe_at(&[], &[], 0, false, now + Duration::from_secs(3))
                .scopes
                .is_empty()
        );
        monitor.overflow.store(true, Ordering::Release);
        let recovered = monitor.observe_at(&[], &[], 0, false, now + Duration::from_secs(4));
        assert!(recovered.scopes.iter().any(|s| s.rescan));
    }
    Ok(())
}

#[test]
fn idle_scope_refresh_never_masks_loss_force_or_a_simultaneous_hint() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = normalized_path(dir.path());
    let mut monitor = FileMonitor::new();
    monitor.set_scopes(vec![super::super::ScopeInterest {
        path: root.clone(),
        recursive: true,
    }]);
    let now = Instant::now();
    let initial = monitor.observe_at(&[], &[], 0, false, now);
    assert!(!initial.idle_scope_refresh && initial.scopes[0].rescan);
    let tick = |monitor: &mut FileMonitor, minute: u64, force| {
        let batch = monitor.observe_at(&[], &[], 0, force, now + Duration::from_secs(60 * minute));
        assert!(
            batch.scopes[0].rescan,
            "explicit subscribers still receive a repair"
        );
        batch.idle_scope_refresh
    };
    let idle = tick(&mut monitor, 1, false);
    assert_eq!(idle, monitor.watches_complete);
    monitor.pending.insert(root.join("changed.txt"));
    assert!(!tick(&mut monitor, 2, false));
    monitor.overflow.store(true, Ordering::Release);
    assert!(!tick(&mut monitor, 3, false));
    assert!(!tick(&mut monitor, 4, true));

    let mut polling = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(2),
    });
    polling.set_scopes(vec![super::super::ScopeInterest {
        path: root,
        recursive: true,
    }]);
    polling.observe_at(&[], &[], 0, false, now);
    assert!(!tick(&mut polling, 1, false));
    Ok(())
}

#[test]
fn file_sync_bulk_exclusions_preserve_open_files_and_explicit_git_scopes() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let base = normalized_path(root.path());
    for dir in ["target", "logs", ".git", ".nb"] {
        fs::create_dir(base.join(dir))?;
    }
    fs::write(
        base.join(".nb/file-watch.toml"),
        "[fileWatch]\nexclude = ['logs/**', '.git/**']\n",
    )?;
    let paths = vec![base.join("target/open.rs"), base.join("logs/open.txt")];
    let git = super::super::ScopeInterest {
        path: base.join(".git"),
        recursive: true,
    };
    for path in paths
        .iter()
        .cloned()
        .chain([base.join(".git/HEAD"), base.join(".git/index")])
    {
        fs::write(path, b"old")?;
    }
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(60),
    });
    monitor.set_patterns(vec![super::super::PatternInterest::new(
        base.clone(),
        "**/*".into(),
    )]);
    monitor.set_scopes(vec![git.clone()]);
    let now = Instant::now();
    assert!(has_text(
        &drain(&mut monitor, &paths, &[], 1024, now),
        b"old"
    ));

    // Inject native hints through the real coordinator while the batch watcher excludes these paths.
    for path in paths
        .iter()
        .cloned()
        .chain([base.join(".git/HEAD"), base.join(".git/index")])
    {
        fs::write(&path, b"new")?;
        monitor
            .sender
            .try_send(Ok(notify::Event::new(EventKind::Modify(
                notify::event::ModifyKind::Any,
            ))
            .add_path(path)))?;
    }
    let _ = monitor.observe_at(&paths, &[], 1024, false, now + Duration::from_secs(1));
    let batch = drain(
        &mut monitor,
        &paths,
        &[],
        1024,
        now + Duration::from_secs(2),
    );
    for path in &paths {
        assert!(batch.files.iter().any(|file| &file.path == path
            && file.result.as_ref().is_ok_and(|snapshot| {
                snapshot
                    .bytes
                    .as_deref()
                    .is_some_and(|bytes| bytes == b"new")
            })));
    }
    let observation = batch
        .scopes
        .iter()
        .find(|scope| scope.interest == git)
        .expect("explicit Git subscription receives hints");
    for name in ["HEAD", "index"] {
        assert!(
            observation
                .changes
                .iter()
                .any(|change| change.path == base.join(".git").join(name))
        );
    }

    // Polling still repairs a missed event for open files and requests a Git requery.
    for path in &paths {
        fs::write(path, b"poll")?;
    }
    let batch = drain(
        &mut monitor,
        &paths,
        &[],
        1024,
        now + Duration::from_secs(61),
    );
    assert!(has_text(&batch, b"poll"));
    assert!(
        batch
            .scopes
            .iter()
            .any(|scope| scope.interest == git && scope.rescan)
    );
    Ok(())
}

#[test]
fn file_sync_native_continuous_move_retains_identity_until_consumer_adopts() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let a = root.path().join("a");
    let b = root.path().join("b");
    let c = root.path().join("c");
    fs::create_dir(&a)?;
    fs::write(a.join("tracked.txt"), "base")?;
    let paths = vec![a.join("tracked.txt")];
    let mut monitor = FileMonitor::new();
    drain(&mut monitor, &paths, &[], 1024, Instant::now());
    for (from, to) in [(&a, &b), (&b, &c)] {
        fs::rename(from, to)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // Keep the original demand while the consumer waits for history archival.
            let batch = monitor.observe(&paths, &[], 1024, false);
            if batch.moves.iter().any(|change| {
                change.from == crate::normalized_path(from)
                    && crate::normalized_path(&change.to) == crate::normalized_path(to)
            }) {
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "native continuous relocation was not retained: {}",
                from.display()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    monitor.observe(&[], &[], 0, false);
    assert!(
        monitor.relocations.is_empty(),
        "closed consumers must release relocation evidence"
    );
    Ok(())
}

#[test]
fn file_sync_internal_creation_invalidates_created_only_subscribers_without_native_events()
-> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let unrelated = tempfile::tempdir()?;
    let scope = super::super::ScopeInterest {
        path: root.path().into(),
        recursive: true,
    };
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(60),
    });
    monitor.set_scopes(vec![
        scope,
        super::super::ScopeInterest {
            path: unrelated.path().into(),
            recursive: true,
        },
    ]);
    monitor.observe(&[], &[], 0, false);
    let path = root.path().join("created.txt");
    fs::write(&path, b"new")?;
    super::super::record_changed(&path);
    let batch = monitor.observe(&[], &[], 0, false);
    assert!(
        batch.scopes.iter().any(|scope| scope.rescan),
        "an untyped successful creation must invalidate all matching kind filters"
    );
    assert!(
        batch
            .scopes
            .iter()
            .all(|scope| scope.interest.path == crate::normalized_path(root.path())),
        "a successful write must not refresh unrelated projects"
    );
    Ok(())
}

fn has_text(batch: &ChangeBatch, expected: &[u8]) -> bool {
    batch.files.iter().any(|item| {
        item.result.as_ref().is_ok_and(|snapshot| {
            snapshot
                .bytes
                .as_deref()
                .is_some_and(|bytes| bytes == expected)
        })
    })
}

/// Drive asynchronous production reads to quiescence while retaining the controlled repair clock.
fn drain(
    monitor: &mut FileMonitor,
    paths: &[PathBuf],
    directories: &[DirectoryInterest],
    limit: usize,
    now: Instant,
) -> ChangeBatch {
    let mut combined = ChangeBatch::default();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let batch = monitor.observe_at(paths, directories, limit, false, now);
        combined.files.extend(batch.files);
        combined.directories.extend(batch.directories);
        combined.scopes.extend(batch.scopes);
        if monitor.queue.is_empty() && monitor.readers.epochs().next().is_none() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "background observation did not complete"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    combined
}

#[test]
fn file_sync_many_loaded_files_publish_with_a_bounded_snapshot_batch() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let bytes = vec![b'x'; 1024 * 1024];
    let paths: Vec<_> = (0..40)
        .map(|index| root.path().join(format!("file-{index}.txt")))
        .collect();
    for path in &paths {
        fs::write(path, &bytes)?;
    }
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(30),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = HashSet::new();
    let mut peak = 0;
    while seen.len() < paths.len() {
        let batch = monitor.observe(&paths, &[], 16 * 1024 * 1024, false);
        let retained: usize = batch
            .files
            .iter()
            .filter_map(|file| {
                file.result
                    .as_ref()
                    .ok()?
                    .bytes
                    .as_ref()
                    .map(|bytes| bytes.len())
            })
            .sum();
        peak = peak.max(retained);
        assert!(
            retained <= 32 * 1024 * 1024,
            "one publication retained {retained} bytes for demanded files"
        );
        seen.extend(batch.files.into_iter().map(|file| file.path));
        anyhow::ensure!(Instant::now() < deadline, "large demand did not converge");
        if seen.len() < paths.len() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    eprintln!("40 x 1 MiB demand: peak publication {peak} bytes");
    Ok(())
}

#[test]
fn file_sync_repair_finds_same_size_same_timestamp_and_overflow() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("same.txt");
    let paths = std::slice::from_ref(&path);
    fs::write(&path, b"AAAA")?;
    let modified = fs::metadata(&path)?.modified()?;
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(2),
    });
    let now = Instant::now();
    assert!(has_text(&drain(&mut monitor, paths, &[], 32, now), b"AAAA"));
    fs::write(&path, b"BBBB")?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_times(fs::FileTimes::new().set_modified(modified))?;
    assert!(has_text(
        &drain(&mut monitor, paths, &[], 32, now + Duration::from_secs(3)),
        b"BBBB"
    ));
    fs::write(&path, b"CCCC")?;
    monitor.overflow.store(true, Ordering::Release);
    assert!(has_text(
        &drain(
            &mut monitor,
            paths,
            &[],
            32,
            now + Duration::from_millis(3100)
        ),
        b"CCCC"
    ));
    monitor.observe_at(&[], &[], 32, false, now + Duration::from_millis(3200));
    assert!(
        monitor.versions.is_empty() && monitor.watched.is_empty() && monitor.identities.is_empty()
    );
    fs::write(&path, b"DDDD")?;
    assert!(has_text(
        &drain(
            &mut monitor,
            paths,
            &[],
            32,
            now + Duration::from_millis(3300)
        ),
        b"DDDD"
    ));
    Ok(())
}

#[test]
fn file_sync_hint_loss_repairs_explicit_unopened_scope_and_releases_it() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let scope = super::super::ScopeInterest {
        path: root.path().into(),
        recursive: true,
    };
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(30),
    });
    monitor.set_scopes(vec![scope.clone()]);
    let first = monitor.observe(&[], &[], 0, false);
    assert!(first.scopes.iter().any(|scope| scope.rescan));
    for index in 0..300 {
        monitor
            .pending
            .insert(root.path().join(format!("unopened-{index}")));
    }
    monitor.pending_since = Some(Instant::now() - Duration::from_secs(1));
    let batch = monitor.observe(&[], &[], 0, false);
    assert!(batch.scopes.iter().any(|scope| scope.rescan));
    assert!(batch.scopes.iter().all(|scope| scope.changes.is_empty()));
    monitor.set_scopes(vec![]);
    monitor.observe(&[], &[], 0, false);
    assert!(monitor.scopes.is_empty() && monitor.pending.is_empty() && monitor.watched.is_empty());
    Ok(())
}

#[test]
fn file_sync_directory_disappearance_returns_and_incomplete_reads_are_not_deletions()
-> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("watched");
    fs::create_dir(&directory)?;
    let file = directory.join("keep.txt");
    fs::write(&file, b"before")?;
    let interest = DirectoryInterest::new(&directory, false);
    let mut monitor = FileMonitor::with_options(MonitorOptions {
        native_notifications: false,
        poll_interval: Duration::from_secs(2),
    });
    let now = Instant::now();
    let files = std::slice::from_ref(&file);
    let directories = std::slice::from_ref(&interest);
    drain(&mut monitor, files, directories, 64, now);
    fs::remove_file(&file)?;
    fs::remove_dir(&directory)?;
    let missing = drain(
        &mut monitor,
        files,
        directories,
        64,
        now + Duration::from_secs(3),
    );
    assert!(missing.files[0].result.as_ref().unwrap().version == DiskVersion::Missing);
    assert!(
        missing.directories[0].result.is_err(),
        "absent directory must preserve its owner until it returns"
    );
    fs::create_dir(&directory)?;
    fs::write(&file, b"returned")?;
    assert!(has_text(
        &drain(
            &mut monitor,
            files,
            directories,
            64,
            now + Duration::from_secs(6)
        ),
        b"returned"
    ));
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = fs::File::options().read(true).share_mode(0).open(&file)?;
        let failed = drain(&mut monitor, files, &[], 64, now + Duration::from_secs(9));
        assert!(failed.files[0].result.is_err());
        drop(lock);
        assert!(has_text(
            &drain(&mut monitor, files, &[], 64, now + Duration::from_secs(12)),
            b"returned"
        ));
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn file_sync_native_transport_failure_reopens_watcher_and_repairs() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("native.txt");
    fs::write(&path, b"old")?;
    let mut monitor = FileMonitor::new();
    let now = Instant::now();
    let paths = std::slice::from_ref(&path);
    drain(&mut monitor, paths, &[], 64, now);
    monitor.sender.try_send(Err(notify::Error::generic(
        "injected transport interruption",
    )))?;
    fs::write(&path, b"new")?;
    let batch = drain(&mut monitor, paths, &[], 64, now + Duration::from_millis(1));
    assert!(has_text(&batch, b"new"));
    assert!(monitor.watcher.is_none());
    monitor.observe_at(paths, &[], 64, false, now + Duration::from_secs(3));
    assert!(monitor.watcher.is_some() && !monitor.watched.is_empty());
    Ok(())
}
