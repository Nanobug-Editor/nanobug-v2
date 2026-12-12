//! The routing contract must also work for arbitrary installed packages.
use super::*;
use nanobug::vim::{Action as VimAction, Register, Vim};

#[test]
fn package_declares_command_selection_and_status_without_host_registration() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let archive = temp.path().join("example.zip");
    let mut manifest = String::from(
        r#"
name = "Example"
id = "example"
version = "1.0.0"
permissions = ["read_document"]
[engines]
nanobug = "^0.1.0"

[profiles]
command = "variant"
reset = "clear"
extension = "sample"
directory_key = "variants"
default = "plain"
shared = []
[profiles.choices]
compact = { name = "Compact", extensions = ["tiny"] }
[profiles.messages.en]
usage = "Select a variant"
file = "Open a sample"
buffer_set = "{name}"
project_set = "{name}"
save_error = "{error}"
status_default = "Sample"
status_choice = "{name} by {source}"
source_extension = "suffix"
source_buffer = "buffer"
source_project = "project"
source_directory = "directory"
"#,
    );
    for id in ["plain", "compact"] {
        manifest.push_str(&format!(
            r#"
[[modules]]
id = "{id}"
wasm = "main.wasm"
provides = ["complete"]
document_extensions = ["sample", "tiny"]
"#
        ));
    }
    bundle_guest(&archive, &manifest, "return true;", "{}", false);
    let namespace = install(&editor, archive, "1.0.0");
    let mut project = project(temp.path(), 1);
    for (opening, (path, expected, label)) in [
        ("file.sample", "plain", "Sample"),
        ("file.TINY", "compact", "Compact by suffix"),
        ("file.sample", "compact", "Compact by project"),
    ]
    .into_iter()
    .enumerate()
    {
        project.document = Some(Arc::new(DocumentSnapshot {
            opening: opening as u64 + 1,
            revision: 0,
            path: Some(project.root.join(path)),
            text: "x".into(),
        }));
        editor.projects(Some(1), vec![project.clone()]);
        let key = Key {
            namespace: namespace.clone(),
            instance: Instance {
                project: 1,
                module: expected.into(),
            },
        };
        let view = wait(&editor, |view| {
            view.modules.get(&key) == Some(&State::Ready)
                && view
                    .active_profiles
                    .get(&1)
                    .is_some_and(|p| p.opening == opening as u64 + 1)
        });
        let selected = &view.active_profiles[&1];
        assert_eq!(
            selected
                .definition
                .label("zh-CN", &selected.id, selected.source),
            label
        );
        if opening == 1 {
            let mut register = Register::default();
            register
                .input_mappings()
                .set_profile_commands(view.profile_definitions.values().map(|p| p.command.clone()));
            let mut vim = Vim::new(nanobug::document::Document::new(""));
            let VimAction::LanguageProfile {
                command,
                buffer_only,
                name,
            } = vim.execute_ex_line("variant compact", &mut register)
            else {
                panic!("missing profile command")
            };
            assert_eq!(command, "variant");
            assert!(!buffer_only);
            let (reply, result) = async_channel::bounded(1);
            editor
                .send(Action::SetProjectProfile {
                    owner: selected.owner.clone(),
                    project: 1,
                    profile: Some(name),
                    reply,
                })
                .unwrap();
            result.recv_blocking().unwrap().unwrap();
        }
    }
}
