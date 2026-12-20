//! Non-interactive archive creation, kept separate from installation and permissions.
use nanobug::filesystem::display_path;
use nanobug::{i18n, plugins::package::pack_plugin};
use std::{ffi::OsString, path::Path};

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
    let output = cwd.join(output);
    match pack_plugin(&cwd.join(source), wasm.as_deref(), &output) {
        Ok(()) => {
            println!("{}", display_path(&output));
            0
        }
        Err(err) => {
            eprintln!(
                "{}",
                i18n::format(
                    "plugin_feedback.pack_error",
                    &[("error", &format!("{err:#}"))]
                )
            );
            1
        }
    }
}
