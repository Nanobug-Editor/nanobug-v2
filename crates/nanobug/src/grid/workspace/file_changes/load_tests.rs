//! Native convergence and foreground response during actual Git and build-directory churn.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use nanobug::plugins::session::Options;
use std::{fs, path::Path, process::Command, time::Instant};

fn git(root: &Path, arguments: &[&str]) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let output = Command::new("git")
        .creation_flags(0x08000000)
        .current_dir(root)
        .args(arguments)
        .output()?;
    ensure!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite, DirectX and Git"]
fn native_file_sync_git_bulk_changes_keep_input_responsive() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("repository");
    fs::create_dir(&root)?;
    git(&root, &["init", "-b", "main"])?;
    git(&root, &["config", "user.name", "File sync fixture"])?;
    git(&root, &["config", "user.email", "fixture@example.invalid"])?;
    for index in 0..500 {
        fs::write(
            root.join(format!("file-{index:04}.txt")),
            "first revision\n",
        )?;
    }
    git(&root, &["add", "."])?;
    git(&root, &["commit", "-qm", "first"])?;
    git(&root, &["checkout", "-qb", "second"])?;
    for index in 0..500 {
        fs::write(
            root.join(format!("file-{index:04}.txt")),
            "second revision\n",
        )?;
    }
    git(&root, &["add", "."])?;
    git(&root, &["commit", "-qm", "second"])?;
    git(&root, &["checkout", "-q", "main"])?;
    let file = root.join("file-0000.txt");
    let changed = root.clone();
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async_visible(
        file,
        options,
        |_| {},
        async move |handle, app| {
            let started = Instant::now();
            let writer = app.background_executor().spawn(async move {
                fs::create_dir(changed.join("target"))?;
                git(&changed, &["checkout", "-q", "second"])?;
                for index in 0..1500 {
                    fs::write(
                        changed.join("target").join(format!("build-{index}.tmp")),
                        vec![b'x'; 1024],
                    )?;
                }
                fs::write(changed.join("completed.txt"), "done")?;
                Ok::<_, anyhow::Error>(())
            });
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut peak_input = Duration::ZERO;
            let mut commands = 0;
            loop {
                let input = Instant::now();
                let ready =
                    app.update(|app| {
                        handle.update(app, |workspace, window, cx| -> Result<bool> {
                            let key = if commands % 2 == 0 { "l" } else { "h" };
                            workspace.key_down(
                                &gpui::KeyDownEvent {
                                    keystroke: gpui::Keystroke::parse(key)?,
                                    is_held: false,
                                    prefer_character_input: false,
                                },
                                window,
                                cx,
                            );
                            ensure!(
                                workspace.file_change_targets().len() == 1,
                                "build noise implicitly opened documents"
                            );
                            ensure!(
                                workspace
                                    .file_change_directories()
                                    .iter()
                                    .flat_map(|owner| &owner.interests)
                                    .all(|interest| !interest.path.ends_with("target")),
                                "folded build subtree became a scan target"
                            );
                            Ok(workspace.projects.active().editor.vim().doc.text
                                == "second revision\n"
                                && workspace.projects.active().manager.as_ref().is_some_and(
                                    |manager| {
                                        manager.observed_directories().len() == 1
                                            && manager
                                                .tree()
                                                .entries
                                                .iter()
                                                .any(|row| row.path.ends_with("completed.txt"))
                                    },
                                ))
                        })
                    })??;
                peak_input = peak_input.max(input.elapsed());
                commands += 1;
                if ready {
                    break;
                }
                ensure!(Instant::now() < deadline, "bulk checkout did not converge");
                app.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
            writer.await?;
            eprintln!(
                "500-file Git checkout + 1500 build writes: {:?}, {commands} foreground commands, max callback {:?}",
                started.elapsed(),
                peak_input
            );
            ensure!(
                peak_input < Duration::from_millis(500),
                "foreground stalled during background file synchronization"
            );
            Ok(())
        },
    )
}
