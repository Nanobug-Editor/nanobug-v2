//! Exercise the native prompt and close confirmation with a temporary credential only.
mod controls;

use super::{Input, Prompt, Workspace};
use crate::grid::workspace::{editor_close::CloseTarget, native_test};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, EntityInputHandler, KeyDownEvent, Keystroke, Window, WindowHandle};
use nanobug::commands::{Call, Failure, GuardedValue, Origin, Source, Status};
use nanobug::plugins::{
    package::InstallStore,
    session::{Action, CredentialTarget, Options, PackageOperation, PackageRequest, Session},
};
use nanobug_plugin_sdk::Permission;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// Keep the temporary supervisor alive through errors and unwinding. Its credential worker
/// executes this removal behind any pending write, before the profile directory disappears.
struct TemporarySlot {
    session: Session,
    target: Option<CredentialTarget>,
}

impl TemporarySlot {
    fn clear(&mut self) -> Result<()> {
        let Some(target) = self.target.clone() else {
            return Ok(());
        };
        let (reply, receipt) = async_channel::bounded(1);
        self.session
            .send(Action::ManagePackage(Box::new(PackageRequest {
                operation: PackageOperation::DeleteCredential(target),
                cancellation: Default::default(),
                reply,
            })))?;
        let expires = Instant::now() + Duration::from_secs(8);
        loop {
            match receipt.try_recv() {
                Ok(receipt) if receipt.result.is_ok() => {
                    self.target = None;
                    return Ok(());
                }
                Err(async_channel::TryRecvError::Empty) if Instant::now() < expires => {
                    std::thread::sleep(Duration::from_millis(15));
                }
                _ => anyhow::bail!("Temporary credential removal was not acknowledged"),
            }
        }
    }
}

impl Drop for TemporarySlot {
    fn drop(&mut self) {
        if self.clear().is_err() {
            eprintln!("Temporary credential cleanup was not acknowledged");
        }
    }
}

#[test]
#[ignore = "requires offscreen Windows GPUI and temporary Windows Credential Manager entries"]
fn masked_credential_close_handles_continue_failure_discard_and_apply() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let project = fixture.path().join("project");
    fs::create_dir(&project)?;
    let profile = fixture.path().join("profile");
    let archive = fixture.path().join("fixture.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive)?);
    zip.start_file(
        "nanobug-plugin.toml",
        zip::write::SimpleFileOptions::default(),
    )?;
    zip.write_all(
        br#"
name='Credential Modal Fixture'
id='credential-modal-fixture'
version='1.0.0'
permissions=['credentials']
[engines]
nanobug='^0.1.0'
[settings.login]
title='Login'
secret=true
"#,
    )?;
    zip.finish()?;
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(&archive)?;
    let identity = prepared.release.manifest.identity();
    let namespace = identity.namespace();
    store.install(prepared, &BTreeSet::from([Permission::Credentials]))?;
    let options = || {
        Options::take(
            &mut vec!["--plugin-profile".into(), profile.as_os_str().into()],
            fixture.path(),
        )
    };
    let host = Session::start(options()?).0;
    let expires = Instant::now() + Duration::from_secs(5);
    while host.view().installed.is_empty() {
        ensure!(
            Instant::now() < expires,
            "Temporary plugin could not be loaded"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    let index = profile.join("credentials.json");
    fs::write(&index, "malformed fixture")?;
    let mut slot = TemporarySlot {
        session: host.clone(),
        target: Some(CredentialTarget {
            namespace: namespace.clone(),
            slot: "login".into(),
            digest: host.view().installed[0].release.digest.clone(),
        }),
    };
    native_test::run_async(
        project,
        options()?,
        move |workspace| {
            workspace.plugins.options = None;
            workspace.plugins.session = Some(host);
        },
        async move |handle, cx| {
            let marker = "只用临时凭据";
            cx.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
                    let redirect =
                        Binding::new(Layer::User, "Enter", "buffer.pin")?.modal("plugins");
                    let mut typing =
                        Binding::new(Layer::User, "j j", "buffer.pin")?.modal("plugins");
                    typing.text = Some(true);
                    workspace.replace_keymap(Keymap::new(vec![redirect, typing]), cx);
                    workspace.plugins.open = true;
                    workspace.plugins.manager.prompt =
                        Some(Input::new(Prompt::Search, String::new()));
                    key(workspace, "j", window, cx)?;
                    ensure!(workspace.registered_hint().is_some());
                    open_prompt(workspace, &namespace);
                    workspace.sync(window, cx);
                    ensure!(
                        workspace.registered_hint().is_none(),
                        "search prefix entered credential input"
                    );
                    ensure!(workspace.accepts_native_text());
                    workspace.replace_and_mark_text_in_range(None, "暂", Some(1..1), window, cx);
                    ensure!(workspace.marked_text_range(window, cx) == Some(0..1));
                    ensure!(
                        workspace
                            .text_for_range(0..1, &mut None, window, cx)
                            .is_none()
                    );
                    workspace.replace_text_in_range(None, marker, window, cx);
                    ensure!(workspace.marked_text_range(window, cx).is_none());
                    let (_, masked) = workspace.plugin_manager_view().plugin_prompt_text(80);
                    ensure!(!masked.contains(marker) && masked.chars().all(|ch| ch == '•'));
                    ensure!(workspace.prepare_plugin_close(CloseTarget::Tab, window, cx));
                    ensure!(!workspace.accepts_native_text());
                    ensure!(workspace.plugins.credential_close == Some(CloseTarget::Tab));
                    ensure!(workspace.plugins.rows().len() == 3);
                    // A caller cannot replace the reviewed draft or impersonate the Apply action.
                    let id = "plugins.update_credential";
                    for call in [
                        Call::background(["plugins.update_credential"]),
                        Call::plugin(namespace.clone(), ["plugins.update_credential"]),
                        Call::restricted(Origin::Macro, ["plugins.update_credential"]),
                    ] {
                        let outcome =
                            workspace.execute_command(id, serde_json::json!({}), call, window, cx);
                        ensure!(
                            outcome.status() == Status::Denied
                                && workspace.plugins.credential_draft.is_some()
                        );
                    }
                    let forged = workspace.execute_command(
                        id,
                        serde_json::json!({"password": marker}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    );
                    let error = forged.into_ready().unwrap().unwrap_err();
                    ensure!(
                        error == Failure::failed("unknown_parameter")
                            && !format!("{error:?}").contains(marker)
                    );
                    let permission = format!("credentials/{namespace}/login");
                    let guarded =
                        GuardedValue::credential(Zeroizing::new(marker.into()), &permission)?;
                    let allowed = Call::plugin(namespace.clone(), [&permission]);
                    ensure!(guarded.expose(&allowed, workspace)? == marker);
                    ensure!(
                        guarded
                            .expose(&Call::plugin("other", [&permission]), workspace)
                            .is_err()
                    );
                    ensure!(
                        guarded
                            .expose(&Call::plugin(namespace.clone(), ["credentials"]), workspace)
                            .is_err()
                    );
                    workspace.plugins.manager.selection = 1;
                    key(workspace, "enter", window, cx)?;
                    ensure!(workspace.accepts_native_text());
                    ensure!(workspace.plugins.credential_close.is_none());
                    key(workspace, "enter", window, cx)?;
                    ensure!(!workspace.accepts_native_text());
                    ensure!(workspace.plugins.credential_draft.is_some());
                    workspace.plugins.manager.selection = 0;
                    key(workspace, "enter", window, cx)?;
                    Ok(())
                })
            })??;
            wait(cx, handle, |workspace| {
                !workspace.plugins.credential_waiting
            })
            .await?;
            cx.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let draft = workspace
                        .plugins
                        .credential_draft
                        .as_ref()
                        .context("Pending input was lost")?;
                    ensure!(*draft.value == marker);
                    ensure!(workspace.notifications.latest().is_some_and(|toast| {
                        toast.level == crate::grid::render::MessageLevel::Warning
                            && !toast.message().contains(marker)
                    }));
                    ensure!(fs::read_to_string(&index)? == "malformed fixture");
                    workspace.plugins.manager.selection = 2;
                    key(workspace, "enter", window, cx)?;
                    ensure!(workspace.plugins.credential_draft.is_none());
                    fs::write(&index, "{}")?;
                    open_prompt(workspace, &namespace);
                    workspace.replace_text_in_range(None, marker, window, cx);
                    key(workspace, "enter", window, cx)?;
                    workspace.plugins.manager.selection = 0;
                    let saving = workspace.execute_command(
                        "plugins.update_credential",
                        serde_json::json!({}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    );
                    ensure!(saving.status() == Status::Running);
                    let duplicate = workspace.execute_command(
                        "plugins.update_credential",
                        serde_json::json!({}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    );
                    ensure!(duplicate.status() == Status::Unavailable);
                    Ok(())
                })
            })??;
            wait(cx, handle, |workspace| {
                !workspace.plugins.credential_waiting
            })
            .await?;
            cx.update(|app| {
                handle.update(app, |workspace, _, _| -> Result<()> {
                    ensure!(workspace.plugins.credential_draft.is_none());
                    ensure!(workspace.notifications.latest().is_some_and(|toast| {
                        toast.matches_message(
                            crate::grid::render::MessageLevel::Info,
                            nanobug::i18n::text("command_prompt.credential_saved"),
                        )
                    }));
                    ensure!(!fs::read_to_string(&index)?.contains(marker));
                    Ok(())
                })
            })?
        },
    )?;
    slot.clear()?;
    ensure!(
        slot.session.view().message == nanobug::i18n::text("plugin_feedback.credential_removed")
    );
    Ok(())
}

fn open_prompt(workspace: &mut Workspace, namespace: &str) {
    workspace.plugins.open = true;
    workspace.plugins.manager.prompt = Some(Input::new(
        Prompt::Credential {
            target: nanobug::plugins::session::CredentialTarget {
                namespace: namespace.into(),
                slot: "login".into(),
                digest: workspace.plugins.session.as_ref().unwrap().view().installed[0]
                    .release
                    .digest
                    .clone(),
            },
            value: Zeroizing::new(String::with_capacity(2048)),
        },
        String::new(),
    ));
}

fn key(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

async fn wait(
    cx: &mut gpui::AsyncApp,
    handle: WindowHandle<Workspace>,
    ready: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let expires = Instant::now() + Duration::from_secs(8);
    loop {
        if cx.update(|app| handle.update(app, |workspace, _, _| ready(workspace)))? {
            return Ok(());
        }
        ensure!(
            Instant::now() < expires,
            "Credential modal action did not settle"
        );
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
}
