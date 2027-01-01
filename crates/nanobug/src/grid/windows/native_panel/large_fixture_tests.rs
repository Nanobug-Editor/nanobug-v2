//! Read-only acceptance of built-in comparison adapters against the existing Git stress corpus.
use super::*;
use crate::grid::windows::{
    file_conflict::ConflictWindow,
    file_history::{Comparison, HistoryWindow, Scope},
};
use nanobug::file_history::{ChangeKind, HistoryEntry, HistorySource};
use std::path::PathBuf;

/// Read exact immutable objects without checking out or modifying the fixture worktree.
fn git_bytes(root: &Path, args: &[&str]) -> Vec<u8> {
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(root).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// Both built-in entry points must retain complete sources and publish folded background results.
#[test]
#[ignore = "requires NANOBUG_GIT_STRESS_ROOT with the existing large-file corpus"]
fn builtin_comparisons_read_complete_existing_large_files() {
    let root = PathBuf::from(std::env::var_os("NANOBUG_GIT_STRESS_ROOT").unwrap());
    let head = git_bytes(&root, &["rev-parse", "HEAD"]);
    let status = git_bytes(&root, &["status", "--porcelain=v1"]);
    let commit = String::from_utf8(git_bytes(
        &root,
        &["rev-parse", "refs/heads/codex/stress/20261207"],
    ))
    .unwrap();
    let commit = commit.trim();
    for relative in [
        "stress/large/lines_200k.rs",
        "stress/large/lines_60k.md",
        "stress/large/long_lines.txt",
    ] {
        let started = std::time::Instant::now();
        let old = git_bytes(&root, &["show", &format!("{commit}^:{relative}")]);
        let new = git_bytes(&root, &["show", &format!("{commit}:{relative}")]);
        let source = |bytes: &[u8]| {
            String::from_utf8(bytes.to_vec())
                .unwrap()
                .replace("\r\n", "\n")
        };
        let old_text = source(&old);
        let new_text = source(&new);
        let path = root.join(relative);
        let entry = HistoryEntry {
            id: relative.into(),
            change_set: commit.into(),
            external_start_ms: None,
            superseded: false,
            file_id: relative.into(),
            scope: root.clone(),
            path: path.clone(),
            previous_path: None,
            kind: ChangeKind::Snapshot,
            source: HistorySource::Baseline,
            label: None,
            timestamp_ms: 0,
            size: old.len() as u64,
            object: String::new(),
            before: Default::default(),
        };
        let mut history = HistoryWindow::new(
            root.clone(),
            path.clone(),
            vec![entry.clone()],
            Scope::File,
            1,
        );
        history.show_comparison(Comparison::new(entry, old, new, None, path, false, None));
        let mut ordinary = ConflictWindow::new(
            new_text.clone(),
            Some(old_text.clone()),
            None,
            relative.into(),
        );
        for (panel, group, current, previous) in [
            (
                &mut history.panel,
                "file-history-comparison",
                "current",
                "snapshot",
            ),
            (
                &mut ordinary.panel,
                "file-conflict",
                "conflict-ours",
                "conflict-disk",
            ),
        ] {
            panel.layout(Rect {
                w: 120,
                h: 40,
                ..Default::default()
            });
            assert!(
                panel.comparisons.busy(),
                "{group} must publish layout before consuming its background result"
            );
            assert!(!panel.hunks.contains_key(group));
            panel.finish_comparisons();
            assert!(
                !panel.hunks[group].changes.is_empty(),
                "{group} lost changes for {relative}"
            );
            if relative.ends_with("long_lines.txt") {
                let spacing = TextSpacing::new(
                    std::sync::Arc::new(gpui::NoopTextSystem::new()),
                    gpui::FontId(0),
                    16.,
                    9.,
                );
                let metrics = Metrics {
                    origin: gpui::point(gpui::px(0.), gpui::px(0.)),
                    cw: 9.,
                    lh: 20.,
                    font_size: 16.,
                };
                let area = panel.editor_area(previous).unwrap();
                let point = metrics.at(area.x as f32 + 5., area.y as f32 + 3.);
                panel.scroll_at(
                    point,
                    metrics,
                    &spacing,
                    ScrollInput::Advance,
                    ScrollInput::Wheel(16),
                    0.,
                );
                for tick in 1..90 {
                    panel.advance(
                        &spacing,
                        ScrollInput::Advance,
                        ScrollInput::Advance,
                        tick as f64 / 120.,
                    );
                    let x = |id: &str| panel.panes[id].editor.as_ref().unwrap().buffer().scroll.x();
                    assert_eq!(
                        x(current).position(),
                        x(previous).position(),
                        "{group}: frame {tick}"
                    );
                    assert_eq!(x(current).target(), 16, "{group}: long line did not scroll");
                }
            }
            for (id, expected) in [(current, &new_text), (previous, &old_text)] {
                let doc = &panel.panes[id].editor.as_ref().unwrap().vim().doc;
                assert_eq!(&doc.text, expected, "{group}/{id} truncated {relative}");
                assert!(
                    !doc.hidden_rows().is_empty(),
                    "{group}/{id} lost unchanged folding"
                );
            }
        }
        eprintln!(
            "built-in history + ordinary comparison: {relative}, {} bytes, {:?}",
            new_text.len(),
            started.elapsed()
        );
    }
    assert_eq!(git_bytes(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git_bytes(&root, &["status", "--porcelain=v1"]), status);
}
