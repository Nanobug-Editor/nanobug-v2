//! Run alone so GetProcessIoCounters measures just this native watch workload.
//! Compare read transfer counts, not physical disk traffic or wall-clock thresholds.
#![cfg(windows)]

use nanobug_filesystem::changes::{FileMonitor, PatternInterest};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};

fn read_bytes() -> u64 {
    let mut io = IO_COUNTERS::default();
    // SAFETY: a valid current-process pseudo-handle and writable IO_COUNTERS.
    unsafe {
        assert_ne!(GetProcessIoCounters(GetCurrentProcess(), &mut io), 0);
    }
    io.ReadTransferCount
}

#[test]
#[ignore = "standalone Windows process I/O comparison"]
fn watch_io() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let parent = nanobug_filesystem::normalized_path(dir.path());
    let root = parent.join("project");
    fs::create_dir(&root)?;
    let bytes = vec![b'x'; 13 * 1024];
    fs::create_dir(root.join("src"))?;
    for i in 0..1024 {
        fs::write(root.join(format!("src/mod{i}.rs")), &bytes)?;
    }
    let mut mon = FileMonitor::new();
    mon.set_patterns(
        ["**/*.rs", "src/*.rs", "**/Cargo.toml"]
            .map(|g| PatternInterest::new(root.clone(), g.into()))
            .to_vec(),
    );
    for phase in ["initial", "idle", "unrelated", "recovery"] {
        let mut published = 0;
        let mut matched = std::collections::HashSet::new();
        let start = Instant::now();
        let before = read_bytes();
        for i in 0..80 {
            if phase == "unrelated" && i % 10 == 0 {
                fs::write(root.join("log.json"), "{}")?;
            }
            if phase == "unrelated" && i == 10 {
                // A watched ancestor may also contain a busy sibling outside the project.
                for j in 0..512 {
                    fs::write(parent.join(format!("sibling-{j}.tmp")), b"x")?;
                }
            }
            if phase == "recovery" && i == 4 {
                fs::write(root.join("src/mod9.rs"), "changed")?;
            }
            for batch in mon.observe(&[], &[], 0, false).patterns {
                assert!(batch.error.is_none(), "{:?}", batch.error);
                if !batch.changes.is_empty() {
                    matched.insert(batch.interest.glob);
                }
                published += batch.changes.len();
            }
            thread::sleep(Duration::from_millis(80));
        }
        let read = read_bytes() - before;
        println!(
            "{phase}: {read} read bytes, {:.2} KiB/s, {published} changes",
            read as f64 / start.elapsed().as_secs_f64() / 1024.
        );
        match phase {
            "initial" => assert_eq!(published, 2048),
            "idle" | "unrelated" => {
                assert_eq!(published, 0);
                assert!(read < 13 * 1024 * 1024, "reread the entire tree");
            }
            "recovery" => {
                assert!(matched.contains("**/*.rs") && matched.contains("src/*.rs"));
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}
