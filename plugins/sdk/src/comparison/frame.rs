//! Optional native transport for large UTF-8 pairs, independent of provider metadata.
use super::CaptureInput;
use std::io::{self, Write};

/// A comparison helper may write a frame only if the host supplies this variable with value "1".
pub const TEXT_FRAME_ENV: &str = "NANOBUG_COMPARISON_UTF8_FRAME";
const MAGIC: &str = "NANOBUG-COMPARE/1 ";

impl CaptureInput {
    /// Write a JSON envelope (null at the requested pair pointer) followed by the exact two
    /// text buffers. Use standard JSON capture for mixed/binary sources or older hosts.
    pub fn write_frame(
        &self,
        mut output: impl Write,
        envelope: &impl serde::Serialize,
    ) -> serde_json::Result<()> {
        let header = serde_json::to_vec(envelope)?;
        writeln!(
            output,
            "{MAGIC}{} {} {}",
            header.len(),
            self.left.len(),
            self.right.len()
        )
        .map_err(serde_json::Error::io)?;
        for bytes in [
            header.as_slice(),
            self.left.as_bytes(),
            self.right.as_bytes(),
        ] {
            output.write_all(bytes).map_err(serde_json::Error::io)?;
        }
        Ok(())
    }
}

/// Borrow JSON, left and right without allocating from untrusted lengths. An unframed
/// response uses the usual JSON protocol. Malformed frames never fall back to partial text.
pub fn split_frame(stdout: &str) -> io::Result<Option<(&str, &str, &str)>> {
    let Some(bytes) = stdout.strip_prefix(MAGIC) else {
        return Ok(None);
    };
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid comparison text frame");
    let end = bytes
        .as_bytes()
        .iter()
        .take(64)
        .position(|&b| b == b'\n')
        .ok_or_else(invalid)?;
    let mut sizes = bytes[..end].split(' ');
    let mut rest = &bytes[end + 1..];
    let mut take = || {
        let size = sizes.next()?.parse::<usize>().ok()?;
        let (value, tail) = rest.split_at_checked(size)?;
        rest = tail;
        Some(value)
    };
    let parts = (
        take().ok_or_else(invalid)?,
        take().ok_or_else(invalid)?,
        take().ok_or_else(invalid)?,
    );
    if !rest.is_empty() || sizes.next().is_some() {
        return Err(invalid());
    }
    Ok(Some(parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_frame_preserves_bytes_and_detects_incomplete_or_ambiguous_capture() {
        let meta = serde_json::json!({"sources":null,"metadata":"\\😃"});
        let input = CaptureInput {
            left: "a\r\n中文\"\\\0".into(),
            right: "\n😄".into(),
        };
        let mut bytes = Vec::new();
        input.write_frame(&mut bytes, &meta).unwrap();
        let data = String::from_utf8(bytes).unwrap();
        let (header, left, right) = split_frame(&data).unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(header).unwrap(),
            meta
        );
        assert_eq!((left, right), (input.left.as_str(), input.right.as_str()));
        for (end, _) in data.char_indices().filter(|(i, _)| *i >= MAGIC.len()) {
            assert!(split_frame(&data[..end]).is_err());
        }
        assert!(split_frame(&format!("{data}extra")).is_err());
        assert!(split_frame(&format!("{MAGIC}2 1 2\n{{}}中")).is_err());
        assert!(split_frame(&format!("{MAGIC}3 {} 2\n", usize::MAX)).is_err());
        assert!(split_frame("{\"sources\":null}").unwrap().is_none());
        let empty = CaptureInput {
            left: "".into(),
            right: "".into(),
        };
        let mut bytes = Vec::new();
        empty.write_frame(&mut bytes, &meta).unwrap();
        let (_, l, r) = split_frame(std::str::from_utf8(&bytes).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!((l, r), ("", ""));
    }
}
