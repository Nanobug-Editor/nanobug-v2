use super::*;
use nanobug::commands::{Host, Origin, Status, TargetKind};
use serde_json::json;
mod lines;

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_view_and_configuration_exports_authorize_before_creating_files() -> Result<()> {
    workspace("one\ntwo\nthree", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        ensure!(submit(ws, w, cx, "set viewdir=nb-views", &[])? == Status::Success);
        for (line, path) in [
            ("mkview 1", "nb-views"),
            ("mkview named.vim", "named.vim"),
            ("mkvimrc init.vim", "init.vim"),
            ("mkexrc init.ex", "init.ex"),
        ] {
            let status = submit(ws, w, cx, line, &[])?;
            ensure!(
                status == Status::Denied && !root.join(path).exists(),
                "denied {line}: {status:?}, exists={}",
                root.join(path).exists()
            );
        }
        for (line, path) in [
            ("mkvimrc init.vim", "init.vim"),
            ("mkexrc init.ex", "init.ex"),
        ] {
            let status = submit(ws, w, cx, line, &["vim.config.export"])?;
            ensure!(
                status == Status::Success && root.join(path).is_file(),
                "{line}: {status:?}"
            );
            ensure!(submit(ws, w, cx, line, &["vim.config.export"])? == Status::Failed);
        }
        let old = fs::read(root.join("init.vim"))?;
        ensure!(submit(ws, w, cx, "mkvimrc! init.vim", &["vim.config.export"])? == Status::Running);
        ensure!(ws.command_prompt.is_some());
        keys(ws, w, cx, "escape")?;
        ensure!(fs::read(root.join("init.vim"))? == old);
        keys(ws, w, cx, "shift-g")?;
        let last = ws.projects.active().editor.vim().doc.cursor;
        ensure!(last > 0);
        ensure!(submit(ws, w, cx, "mkview 1", &["vim.view.save"])? == Status::Success);
        ensure!(root.join("nb-views").is_dir());
        keys(ws, w, cx, "g g")?;
        for permissions in [&["vim.source"][..], &["vim.view.load"][..]] {
            ensure!(submit(ws, w, cx, "loadview 1", permissions)? == Status::Denied);
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
        }
        let status = ws
            .execute_command(
                "vim.view.load",
                json!({"slot":1}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .status();
        ensure!(
            status == Status::Success && ws.projects.active().editor.vim().doc.cursor == last,
            "view restore: {status:?}"
        );
        for (id, args, path) in [
            ("vim.view.save", json!({"path":"1"}), "1"),
            (
                "vim.config.export",
                json!({"path":"$VIM settings", "format":"exrc"}),
                "$VIM settings",
            ),
            (
                "session.save",
                json!({"path":"$VIM session"}),
                "$VIM session",
            ),
        ] {
            let status = ws
                .execute_command(id, args, Call::user(Source::Palette), w, cx)
                .status();
            ensure!(
                status == Status::Success && root.join(path).is_file(),
                "literal {id} {path}: {status:?}"
            );
        }
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_history_queries_and_options_revalidate_the_original_pane() -> Result<()> {
    workspace("source", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        let source = ws.projects.active().active_editor_id();
        ensure!(submit(ws, w, cx, "echomsg 'nb-history-check'", &[])? == Status::Success);
        for line in [
            "messages clear",
            "oldfiles",
            "options",
            "exusage",
            "viusage",
        ] {
            let status = submit(ws, w, cx, line, &[])?;
            ensure!(
                status == Status::Denied && ws.projects.active().active_editor_id() == source,
                "{line}: {status:?}"
            );
        }
        for (path, has_message) in [("before.txt", true), ("after.txt", false)] {
            ensure!(
                submit(
                    ws,
                    w,
                    cx,
                    &format!("redir > {path}"),
                    &["vim.redirect.file"]
                )? == Status::Success
            );
            ensure!(
                submit(ws, w, cx, "silent messages", &["vim.messages.list"])? == Status::Success
            );
            ensure!(submit(ws, w, cx, "redir END", &[])? == Status::Success);
            let output = fs::read_to_string(root.join(path))?;
            ensure!(
                output.contains("nb-history-check") == has_message,
                "{path}: {output:?}"
            );
            ensure!(
                submit(ws, w, cx, "messages clear", &["vim.messages.clear"])? == Status::Success
            );
        }
        ensure!(submit(ws, w, cx, "options", &["vim.options.open"])? == Status::Success);
        let sheet = ws.projects.active().active_editor_id();
        ensure!(sheet != source);
        let source_tabstop = ws
            .projects
            .active()
            .editor_by_id(source)
            .unwrap()
            .vim()
            .doc
            .tabstop();
        let updated = if source_tabstop == 8 { 4 } else { 8 };
        ws.projects.active_mut().editor.edit(|vim, _| {
            let index = vim.doc.text.find("  set tabstop=").unwrap();
            let range = vim.doc.line_range(vim.doc.location(index).0);
            vim.doc
                .replace(range, &format!("  set tabstop={updated}"), true);
            vim.set_cursor(index);
            nanobug::vim::Action::None
        });
        bind(ws, cx, &[("Enter", ""), ("F8", "vim.options.apply")])?;
        keys(ws, w, cx, "enter")?;
        let source_value = |ws: &Workspace| {
            ws.projects
                .active()
                .editor_by_id(source)
                .unwrap()
                .vim()
                .doc
                .tabstop()
        };
        ensure!(source_value(ws) == source_tabstop);
        keys(ws, w, cx, "f8")?;
        ensure!(source_value(ws) == updated && ws.projects.active().active_editor_id() == sheet);
        let now = ws.scroll_epoch.elapsed().as_secs_f64();
        let project = ws.projects.active_mut();
        project.focus_editor_by_id(source, now);
        ensure!(project.close_split() && project.active_editor_id() == sheet);
        let status = ws
            .execute_command(
                "vim.options.apply",
                json!({}),
                Call::user(Source::Palette),
                w,
                cx,
            )
            .status();
        ensure!(
            status == Status::Unavailable && ws.projects.active().active_editor_id() == sheet,
            "{status:?}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_abbreviation_and_script_catalog_preserve_the_actual_caller() -> Result<()> {
    workspace("text", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        ws.vim_settings_path = Some(root.join("saved.toml"));
        ensure!(submit(ws, w, cx, "cabbrev nbcfg vimconfig save", &[])? == Status::Success);
        ensure!(
            submit(ws, w, cx, "nbcfg", &[])? == Status::Denied && !root.join("saved.toml").exists()
        );
        ensure!(
            submit(ws, w, cx, "nbcfg", &["vim.config.save"])? == Status::Success
                && root.join("saved.toml").is_file()
        );
        fs::write(root.join("go.vim"), "let g:script_sample = 1\n")?;
        ensure!(submit(ws, w, cx, "source go.vim", &["vim.source"])? == Status::Success);
        let allowed = ["vim.scripts.open", "file.open"];
        ensure!(submit(ws, w, cx, "1scriptnames", &["vim.scripts.open"])? == Status::Denied);
        ensure!(ws.projects.active().editor.vim().doc.text == "text");
        ensure!(submit(ws, w, cx, "9scriptnames", &allowed)? == Status::Failed);
        ensure!(submit(ws, w, cx, "1scriptnames", &allowed)? == Status::Success);
        ensure!(
            ws.projects
                .active()
                .editor
                .vim()
                .doc
                .path
                .as_deref()
                .is_some_and(|path| path.ends_with("go.vim"))
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens isolated native Windows test installations"]
fn native_vim_personal_spelling_uses_an_authorized_installation_and_survives_restart() -> Result<()>
{
    use std::{env, process::Command};
    const CHILD: &str = "NANOBUG_SPELLING_CHILD";
    let exe = env::current_exe()?;
    let name = "nanobug-spelling-test.exe";
    if exe.file_name().is_some_and(|file| file == name) {
        let root = exe.parent().unwrap();
        let path = nanobug::app_data::directory_for(&exe)?.join("spell-words.json");
        ensure!(path == root.join("data/spell-words.json") && root.starts_with(env::temp_dir()));
        let step = env::var(CHILD)?;
        return workspace("nbexampleword", move |ws, w, cx| {
            let initial = ws.projects.active().editor.vim().doc.revision;
            match step.as_str() {
                "write" => {
                    let call = Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]);
                    let status = ws
                        .execute_command("vim.spell.good", json!({}), call, w, cx)
                        .status();
                    ensure!(
                        status == Status::Denied && !path.exists(),
                        "{status:?}, dictionary exists={}",
                        path.exists()
                    );
                    for line in ["spellgood otherword", "normal! zg"] {
                        let status = submit(ws, w, cx, line, &[])?;
                        ensure!(
                            status == Status::Denied && !path.exists(),
                            "{line} {status:?}"
                        );
                    }
                    keys(ws, w, cx, "z shift-g")?;
                    ensure!(!path.exists(), "session-only mark wrote the dictionary");
                    keys(ws, w, cx, "z g")?;
                    ensure!(fs::read_to_string(&path)?.contains("nbexampleword"));
                    ensure!(
                        submit(ws, w, cx, "2spellwrong secondword", &["vim.spell.write"])?
                            == Status::Success
                    );
                }
                "restart" => {
                    let dictionary = fs::read_to_string(&path)?;
                    ensure!(
                        dictionary.contains("nbexampleword") && dictionary.contains("secondword")
                    );
                    keys(ws, w, cx, "z u g")?;
                    let dictionary = fs::read_to_string(&path)?;
                    ensure!(
                        !dictionary.contains("nbexampleword") && dictionary.contains("secondword")
                    );
                }
                "unwritable" => {
                    let status = submit(ws, w, cx, "spellgood blockedword", &["vim.spell.write"])?;
                    ensure!(status == Status::Failed && path.is_dir(), "{status:?}");
                }
                _ => anyhow::bail!("unknown test stage"),
            }
            ensure!(ws.projects.active().editor.vim().doc.revision == initial);
            Ok(())
        });
    }
    let temp = tempfile::tempdir()?;
    let isolated = temp.path().join(name);
    fs::copy(&exe, &isolated)?;
    for phase in ["write", "restart", "unwritable"] {
        if phase == "unwritable" {
            let file = temp.path().join("data/spell-words.json");
            fs::rename(&file, file.with_extension("saved"))?;
            fs::create_dir(file)?;
        }
        let result = Command::new(&isolated)
            .args([
                "--ignored",
                "--test-threads=1",
                "native_vim_personal_spelling_uses",
            ])
            .env(CHILD, phase)
            .output()?;
        let output = String::from_utf8_lossy(&result.stdout);
        ensure!(
            result.status.success() && output.contains("1 passed"),
            "{phase} {output}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    Ok(())
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_catalog_actions_share_user_permissions_and_report_missing_targets() -> Result<()> {
    workspace("text", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        let help = root.join("help");
        fs::create_dir(&help)?;
        fs::write(help.join("sample.txt"), "*sample-test* sample text")?;
        ws.numbered_marks_path = Some(root.join("test-marks.json"));
        for line in [
            "helptags help",
            "help",
            "checkhealth",
            "scriptnames",
            "delmarks 2",
        ] {
            let status = submit(ws, w, cx, line, &[])?;
            ensure!(status == Status::Denied, "{line} {status:?}");
        }
        ensure!(!help.join("tags").exists() && !root.join("test-marks.json").exists());
        ensure!(submit(ws, w, cx, "helptags help", &["vim.help.index"])? == Status::Success);
        ensure!(fs::read_to_string(help.join("tags"))?.contains("sample-test"));
        ensure!(submit(ws, w, cx, "helptags missing", &["vim.help.index"])? == Status::Failed);
        ensure!(
            submit(ws, w, cx, "help missing-test", &["vim.help", "file.open"])? == Status::Failed
        );
        ensure!(
            submit(ws, w, cx, "help sample-test", &["vim.help", "file.open"])? == Status::Success
        );
        ensure!(
            ws.projects
                .active()
                .editor
                .vim()
                .doc
                .text
                .contains("sample text")
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_signs_check_permissions_and_share_the_placement_table() -> Result<()> {
    workspace("first\nsecond", |ws, w, cx| {
        let line = "sign define Task text=+";
        let status = submit(ws, w, cx, line, &[])?;
        ensure!(
            status == Status::Denied && ws.input_mappings.sign_definition("Task").is_none(),
            "{status:?}"
        );
        ensure!(submit(ws, w, cx, line, &["vim.sign.define"])? == Status::Success);
        let status = ws
            .execute_command(
                "vim.sign.place",
                json!({"id":5,"line":2,"name":"Task","group":"review"}),
                Call::user(Source::Palette),
                w,
                cx,
            )
            .status();
        ensure!(
            status == Status::Success && ws.projects.active().editor.vim().doc.signs().len() == 1,
            "{status:?}"
        );
        let line = "sign jump 5 group=review";
        ensure!(submit(ws, w, cx, line, &["vim.sign.jump"])? == Status::Denied);
        ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
        ensure!(submit(ws, w, cx, line, &["vim.sign.jump", "file.open"])? == Status::Success);
        ensure!(ws.projects.active().editor.vim().doc.cursor == 6);
        ensure!(
            submit(
                ws,
                w,
                cx,
                "sign unplace 5 group=review",
                &["vim.sign.unplace"]
            )? == Status::Success
        );
        ensure!(ws.projects.active().editor.vim().doc.signs().is_empty());
        ensure!(submit(ws, w, cx, line, &["vim.sign.jump", "file.open"])? == Status::Failed);
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_external_open_requires_permission_and_confirmation() -> Result<()> {
    workspace("missing-text-file.txt", |ws, w, cx| {
        let call = Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]);
        let denied = ws.execute_command("vim.open_external", json!({}), call, w, cx);
        ensure!(
            denied.status() == Status::Denied && ws.command_prompt.is_none(),
            "{:?}",
            denied.status()
        );
        keys(ws, w, cx, "g x")?;
        ensure!(ws.command_prompt.is_some());
        keys(ws, w, cx, "escape")?;
        ensure!(ws.command_prompt.is_none());
        ensure!(ws.projects.active().editor.vim().doc.text == "missing-text-file.txt");
        Ok(())
    })
}

fn submit(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    line: &str,
    permissions: &[&str],
) -> Result<Status> {
    keys(ws, window, cx, "shift-;")?;
    ws.deliver_typed_text(line, window, cx);
    let call = Call::restricted(
        Origin::User(Source::Keyboard),
        std::iter::once("edit.vim").chain(permissions.iter().copied()),
    );
    Ok(ws
        .execute_command("vim.prompt.submit", json!({}), call, window, cx)
        .status())
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_source_advances_only_after_implicit_host_navigation() -> Result<()> {
    workspace("initial", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        fs::write(root.join("next.txt"), "second")?;
        fs::write(root.join("test.vim"), "edit next.txt\nnormal! x\n")?;
        let target = ws
            .resolve(TargetKind::Document, &Default::default())
            .unwrap();
        let call = Call::user(Source::Keyboard).with_target(target);
        let status = ws
            .execute_command("vim.source", json!({"path":"test.vim"}), call, w, cx)
            .status();
        ensure!(
            status == Status::Unavailable && ws.projects.active().editor.vim().doc.text == "second",
            "{status:?}"
        );
        fs::write(
            root.join("test.vim"),
            "edit README.md\nedit next.txt\nnormal! x\n",
        )?;
        let status = submit(ws, w, cx, "source test.vim", &["vim.source", "file.open"])?;
        ensure!(
            status == Status::Success && ws.projects.active().editor.vim().doc.text == "econd",
            "{status:?}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_clipboard_redirection_rechecks_the_closing_caller() -> Result<()> {
    workspace("text", |ws, w, cx| {
        let read = |cx: &mut Context<Workspace>| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("kept".into()));
        ensure!(submit(ws, w, cx, "redir @+>>", &["clipboard.write"])? == Status::Denied);
        ensure!(read(cx) == "kept");
        ensure!(submit(ws, w, cx, "redir @+", &["clipboard.write"])? == Status::Success);
        let denied = submit(ws, w, cx, "silent echo 'hidden' | redir END", &[])?;
        ensure!(denied == Status::Denied && read(cx) == "kept", "{denied:?}");
        ensure!(
            submit(
                ws,
                w,
                cx,
                "redir @+>>",
                &["clipboard.read", "clipboard.write"]
            )? == Status::Success
        );
        ensure!(
            submit(
                ws,
                w,
                cx,
                "silent echo 'allowed' | redir END",
                &["clipboard.write"]
            )? == Status::Success
        );
        let text = read(cx);
        ensure!(
            text.starts_with("kept") && text.contains("allowed") && !text.contains("hidden"),
            "{text:?}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_archive_and_redirect_use_actual_grants_and_literal_paths() -> Result<()> {
    workspace("text", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        keys(ws, w, cx, "x")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "ext");
        for (line, path) in [
            ("wundo changes.undo", "changes.undo"),
            ("wviminfo marks.json", "marks.json"),
            ("redir > capture.txt", "capture.txt"),
        ] {
            let status = submit(ws, w, cx, line, &[])?;
            ensure!(
                status == Status::Denied && !root.join(path).exists(),
                "denied {line} {status:?}, exists={}",
                root.join(path).exists()
            );
        }
        for line in [
            "rundo missing.undo",
            "rviminfo missing.json",
            "@+",
            "redir @+",
            "redir @+>>",
        ] {
            ensure!(submit(ws, w, cx, line, &[])? == Status::Denied, "{line}");
        }
        for (line, permission, path) in [
            ("wundo changes.undo", "vim.undo_file.write", "changes.undo"),
            ("wviminfo marks.json", "vim.info.write", "marks.json"),
        ] {
            let status = submit(ws, w, cx, line, &[permission])?;
            ensure!(
                status == Status::Success && root.join(path).is_file(),
                "granted {line} {status:?}"
            );
        }
        for (line, permission) in [
            ("rundo changes.undo", "vim.undo_file.read"),
            ("rviminfo marks.json", "vim.info.read"),
        ] {
            let status = submit(ws, w, cx, line, &[permission])?;
            ensure!(status == Status::Success, "{line} {status:?}");
            let missing = line.split_ascii_whitespace().next().unwrap();
            ensure!(
                submit(ws, w, cx, &format!("{missing} missing"), &[permission])? == Status::Failed
            );
        }
        let literal = "$VIM output.txt";
        let status = ws
            .execute_command(
                "vim.redirect.file",
                json!({"path":literal}),
                Call::user(Source::Palette),
                w,
                cx,
            )
            .status();
        ensure!(status == Status::Success, "{status:?}");
        ensure!(submit(ws, w, cx, "silent echo 'recorded' | redir END", &[])? == Status::Success);
        ensure!(fs::read_to_string(root.join(literal))?.contains("recorded"));
        ensure!(submit(ws, w, cx, "redir > marks.json", &["vim.redirect.file"])? == Status::Failed);
        keys(ws, w, cx, "x")?;
        ensure!(
            submit(ws, w, cx, "rundo changes.undo", &["vim.undo_file.read"])? == Status::Failed
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "xt");
        keys(ws, w, cx, "u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "ext");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_source_and_config_permission_and_disk_errors_reach_the_caller() -> Result<()> {
    workspace("foo", |ws, w, cx| {
        let root = ws.projects.active().root.clone();
        let path = root.join("isolated.toml");
        ws.vim_settings_path = Some(path.clone());
        fs::write(root.join("settings.vim"), "vimconfig save\ns/foo/bar/\n")?;
        let source = "source settings.vim";
        let restricted = submit(ws, w, cx, source, &["vim.config.save"])?;
        ensure!(
            restricted == Status::Denied && !path.exists(),
            "source {restricted:?}, exists={}",
            path.exists()
        );
        for (line, grants) in [("vimconfig save", vec![]), (source, vec!["vim.source"])] {
            let status = submit(ws, w, cx, line, &grants)?;
            ensure!(
                status == Status::Denied
                    && !path.exists()
                    && ws.projects.active().editor.vim().doc.text == "foo",
                "{line} {status:?}"
            );
        }
        let both = ["vim.source", "vim.config.save"];
        ensure!(submit(ws, w, cx, source, &both)? == Status::Success);
        ensure!(path.is_file() && ws.projects.active().editor.vim().doc.text == "bar");
        keys(ws, w, cx, "u")?;
        ws.vim_settings_path = Some(root.clone());
        ensure!(submit(ws, w, cx, "command KeepConfig vimconfig save", &[])? == Status::Success);
        for line in [source, "vimconfig save", "KeepConfig", "source missing.vim"] {
            let status = submit(ws, w, cx, line, &both)?;
            ensure!(
                status == Status::Failed && ws.projects.active().editor.vim().doc.text == "foo",
                "{line} {status:?}"
            );
        }
        Ok(())
    })
}
