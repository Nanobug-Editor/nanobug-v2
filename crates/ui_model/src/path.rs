//! User-facing filesystem paths shared by native code and WebAssembly guests.
use std::{borrow::Cow, path::Path};

/// Format a path for labels, messages and the clipboard without accessing the disk.
/// Keep the original path for I/O, identity, storage and transport.
pub fn display_path(path: &Path) -> Cow<'_, str> {
    let text = path.to_string_lossy();
    // A guest can receive a Windows path even when its target has no Windows path parser.
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return text;
    };
    if let [drive, b':', b'\\', ..] = rest.as_bytes()
        && drive.is_ascii_alphabetic()
    {
        return match text {
            Cow::Borrowed(s) => Cow::Borrowed(&s[4..]),
            Cow::Owned(mut s) => {
                s.drain(..4);
                Cow::Owned(s)
            }
        };
    }
    if let Some((kind, network)) = rest.split_once('\\')
        && kind.eq_ignore_ascii_case("UNC")
        && let Some((server, share)) = network.split_once('\\')
        && !server.is_empty()
        && !share.is_empty()
        && !share.starts_with('\\')
    {
        return Cow::Owned(format!(r"\\{network}"));
    }
    // Device and volume namespaces do not have a drive-letter equivalent.
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drive_and_network_prefixes_have_display_equivalents() {
        for (raw, expected) in [
            (r"\\?\C:\", r"C:\"),
            (r"\\?\d:\目录\file name.txt", r"d:\目录\file name.txt"),
            (r"\\?\UNC\server\share", r"\\server\share"),
            (r"\\?\unc\server\共享\a.txt", r"\\server\共享\a.txt"),
        ] {
            let value = display_path(Path::new(raw));
            assert_eq!(value, expected);
            assert_eq!(display_path(Path::new(value.as_ref())), expected);
        }
        for raw in [
            "",
            "src/main.rs",
            "/tmp/a",
            r"C:\普通",
            r"\\server\share",
            r"\\.\pipe\name",
            r"\\?\Volume{1234}\a",
            r"\\?\GLOBALROOT\Device",
            r"\\?\UNC\server",
            r"\\?\C:relative",
            r"dir\foo\\?\C:\a",
        ] {
            assert_eq!(display_path(Path::new(raw)), raw);
        }
    }
}
