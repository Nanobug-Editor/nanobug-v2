use nanobug_plugin_sdk::files::display_path;
use std::path::Path;

#[test]
fn guests_format_host_paths_without_resolving_them() {
    let raw = Path::new(r"\\?\UNC\host\share\子目录\不存在.txt");
    assert_eq!(display_path(raw), r"\\host\share\子目录\不存在.txt");
    assert_eq!(display_path(Path::new("src/lib.rs")), "src/lib.rs");
}
