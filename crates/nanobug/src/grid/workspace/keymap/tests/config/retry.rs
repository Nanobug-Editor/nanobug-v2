//! Unread project preferences are retried on configuration refresh.
use super::*;
use std::os::windows::fs::OpenOptionsExt;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_retries_unreadable_project_after_startup() -> Result<()> {
    check_profile_retirement(Withdrawal::LockedAtStartup)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_retries_unreadable_project_after_switching_away() -> Result<()> {
    check_profile_retirement(Withdrawal::LockedDuringSwitch)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_retries_unreadable_projects_across_removals() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let maps = temp.path().join("profile/data/keymaps");
    let projects = maps.join("projects");
    let profiles = maps.join("profiles");
    fs::create_dir_all(&projects)?;
    fs::create_dir(&profiles)?;
    for name in ["travel", "north", "south", "desk"] {
        fs::write(profiles.join(format!("{name}.toml")), "enabled=true\n")?;
    }
    let project = move |id: char| projects.join(format!("{}.toml", id.to_string().repeat(64)));
    for (id, name) in [
        ('a', "travel"),
        ('b', "north"),
        ('c', "travel"),
        ('d', "travel"),
        ('e', "south"),
    ] {
        fs::write(project(id), format!("profile='{name}' # {id}\nvim=false\n"))?;
    }
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let exclusive = ['a', 'b', 'c']
                .map(|id| {
                    fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0)
                        .open(project(id))
                })
                .into_iter()
                .collect::<std::io::Result<Vec<_>>>()?;
            fs::write(profiles.join("travel.toml"), "enabled=false\n")?;
            fs::remove_file(profiles.join("north.toml"))?;
            ws.refresh_keymap(w, cx);
            ensure!(fs::read_to_string(project('d'))? == "profile=\"builtin\" # d\nvim=false\n");
            ws.refresh_keymap(w, cx);
            drop(exclusive);

            let edited = "profile='desk' # chosen while unavailable\nvim=true\n";
            fs::write(project('c'), edited)?;
            // An unrelated withdrawal must not replace the unfinished checks.
            fs::remove_file(profiles.join("south.toml"))?;
            ws.refresh_keymap(w, cx);
            ensure!(fs::read_to_string(project('c'))? == edited);
            for id in ['a', 'b', 'e'] {
                ensure!(
                    fs::read_to_string(project(id))?
                        == format!("profile=\"builtin\" # {id}\nvim=false\n"),
                    "project {id} kept its withdrawn profile"
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_retries_unreadable_project_directory_then_only_failed_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let maps = temp.path().join("profile/data/keymaps");
    let projects = maps.join("projects");
    let profiles = maps.join("profiles");
    fs::create_dir_all(&profiles)?;
    fs::write(profiles.join("travel.toml"), "enabled=false\n")?;
    // A regular file cannot be enumerated as a project directory.
    fs::write(&projects, "not a directory")?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.refresh_keymap(w, cx);
            ensure!(fs::read_to_string(&projects)? == "not a directory");
            fs::remove_file(&projects)?;
            fs::create_dir(&projects)?;
            let ready = projects.join(format!("{}.toml", "a".repeat(64)));
            let damaged = projects.join(format!("{}.toml", "b".repeat(64)));
            let unrelated = projects.join(format!("{}.toml", "g".repeat(64)));
            let invalid = "profile='travel'\nvim=[\n";
            fs::write(&ready, "profile='travel'\n")?;
            fs::write(&damaged, invalid)?;
            fs::write(&unrelated, "profile='travel'\n")?;
            ws.refresh_keymap(w, cx);
            ensure!(
                fs::read_to_string(&ready)? == "profile=\"builtin\"\n",
                "recovered directory was never checked"
            );
            ensure!(fs::read_to_string(&damaged)? == invalid);
            ensure!(fs::read_to_string(&unrelated)? == "profile='travel'\n");

            let _exclusive = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(ready)?;
            while ws.notifications.latest().is_some() {
                ws.execute_command(
                    "notification.dismiss",
                    json!({}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            fs::write(&damaged, "profile='travel'\nvim=false\n")?;
            ws.refresh_keymap(w, cx);
            ensure!(fs::read_to_string(&damaged)? == "profile=\"builtin\"\nvim=false\n");
            ws.refresh_keymap(w, cx);
            ensure!(
                ws.notifications.latest().is_none(),
                "a successful project was reread"
            );
            Ok(())
        })?
    })
}
