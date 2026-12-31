//! Non-interactive archive creation, kept separate from installation and permissions.
use nanobug::commands::{Call, Command, CommandResult, Failure, NoArgs, Origin, Source};
use nanobug::filesystem::display_path;
use nanobug::{i18n, plugins::package::pack_plugin};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

const PACK: Command<NoArgs, ()> = Command::new("plugins.pack");

pub(super) fn run(args: &[OsString], cwd: &Path) -> i32 {
    let (source, output, wasm) = match args {
        [source, output] => (source, output, None),
        [source, output, flag, dir] if flag == "--wasm-dir" => {
            (source, output, Some(cwd.join(dir)))
        }
        _ => {
            eprintln!("{}", i18n::text("plugin_feedback.pack_usage"));
            return 2;
        }
    };
    let call = Call::restricted(Origin::User(Source::Direct), [PACK.id]);
    i32::from(pack(cwd.join(source), wasm, cwd.join(output), call).is_err())
}

fn pack(source: PathBuf, wasm: Option<PathBuf>, output: PathBuf, call: Call) -> CommandResult<()> {
    super::headless::package(
        PACK,
        "plugin_feedback.pack",
        call,
        move || match pack_plugin(&source, wasm.as_deref(), &output) {
            Ok(()) => {
                println!("{}", display_path(&output));
                Ok(())
            }
            Err(err) => {
                eprintln!(
                    "{}",
                    i18n::format(
                        "plugin_feedback.pack_error",
                        &[("error", &format!("{err:#}"))]
                    )
                );
                Err(Failure::failed("plugin_pack_failed"))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::commands::Status;

    #[test]
    fn packing_is_independent_from_installing_and_rejects_delegated_calls() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::write(
            root.join("nanobug-plugin.toml"),
            "name='Fixture'\nid='demo'\nversion='1.0.0'\n[engines]\nnanobug='^0.1.1'\n",
        )?;
        let output = root.join("archive.zip");
        let direct = Origin::User(Source::Direct);
        let packer = Call::restricted(direct.clone(), [PACK.id]);
        for denied in [
            Call::restricted(direct, ["plugins.install_zips"]),
            packer.child(Origin::User(Source::Menu), [PACK.id]),
        ] {
            let result = pack(root.into(), None, output.clone(), denied);
            assert!(!output.exists());
            assert_eq!(result.unwrap_err().status, Status::Denied);
        }
        pack(root.into(), None, output.clone(), packer)?;
        assert!(output.is_file());
        Ok(())
    }
}
