//! Preserve read-only file identity without exposing binary bytes to text editing or writes.

use super::{Document, DocumentContent};
use crate::i18n;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

thread_local! {
    /// Additional file associations belong to the editor's active plugin profile.
    static EXTENSIONS: std::cell::RefCell<std::collections::BTreeSet<String>> = const {std::cell::RefCell::new(std::collections::BTreeSet::new())};
}

/// Replace the UI thread's declared preview formats before opening or restoring buffers.
pub fn set_preview_extensions(extensions: impl Iterator<Item = String>) {
    EXTENSIONS.with(|slot| *slot.borrow_mut() = extensions.collect());
}

/// Reserved file associations stay read-only even when their preview package is absent.
pub fn is_preview_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            include_str!("../../assets/preview-extensions.txt")
                .split_ascii_whitespace()
                .any(|v| v.eq_ignore_ascii_case(ext))
                || EXTENSIONS.with(|slot| slot.borrow().contains(&ext.to_ascii_lowercase()))
        })
}

impl Document {
    /// Whether this view represents a preview whose bytes must never be saved as text.
    pub fn is_file_surface(&self) -> bool {
        self.file_surface
    }

    /// Retain the file at `path` without reading or decoding its bytes.
    pub(super) fn preview_placeholder(path: PathBuf) -> Self {
        let mut document = Self::new("");
        document.path = Some(path);
        document.file_surface = true;
        document.publish_content();
        document
    }

    /// Revalidate a retained preview path while preserving its type and Session identity.
    pub(super) fn reload_preview_placeholder(&mut self) -> Result<()> {
        let path = self
            .path
            .as_deref()
            .context(i18n::text("document.missing_filename"))?;
        ensure!(
            std::fs::metadata(path)?.is_file(),
            i18n::format("document.not_a_file", &[("path", &path.display())])
        );
        self.replace_file_contents(Self::preview_placeholder(path.to_owned()));
        Ok(())
    }
}

impl DocumentContent {
    /// Reject text persistence for a preview before creating or replacing any destination.
    pub(super) fn require_text(&self) -> Result<()> {
        ensure!(!self.file_surface, i18n::text("editor.read_only_preview"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_associations_are_replaceable_and_case_insensitive() {
        let path = Path::new("sample.ThirdParty");
        set_preview_extensions(["thirdparty".into()].into_iter());
        assert!(is_preview_path(path));
        set_preview_extensions(std::iter::empty());
        assert!(!is_preview_path(path));
        assert!(is_preview_path(Path::new("icon.SVG")));
    }

    /// Every image write path rejects the placeholder, including explicit and copied destinations.
    #[test]
    fn image_documents_never_write_placeholder_text() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let original = directory.path().join("image.PNG");
        let bytes = b"\x89PNG\0\xffbinary image bytes";
        std::fs::write(&original, bytes)?;
        let mut image = Document::open(&original)?;
        assert!(image.is_file_surface());
        assert!(image.text.is_empty());
        image.replace(0..0, "overwrite", true);
        assert!(image.text.is_empty());
        assert!(!image.modified());
        let copy = directory.path().join("copy.txt");
        assert!(image.save(None).is_err());
        assert!(image.save(Some(&original)).is_err());
        assert!(image.save_new(&copy).is_err());
        assert!(image.write_copy(&original, true).is_err());
        assert!(image.write_copy(&copy, true).is_err());
        assert!(image.write_undo_file(&original, true).is_err());
        assert_eq!(std::fs::read(&original)?, bytes);
        assert!(!copy.exists());
        Ok(())
    }

    /// Forks, saved views and lazy reloads keep image safety after the filename changes.
    #[test]
    fn image_identity_survives_shared_views_and_reload() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("drawing.svg");
        std::fs::write(&path, "<svg/>")?;
        let mut image = Document::open(&path)?;
        let number = image.buffer_number();
        assert!(image.shared_view().is_file_surface());
        assert!(image.fork().is_file_surface());
        assert!(image.saved_version().is_file_surface());
        let renamed = directory.path().join("drawing.data");
        std::fs::rename(&path, &renamed)?;
        image.relocate(renamed.clone());
        image.reload_file()?;
        image.unload_file_contents();
        image.load_file_contents()?;
        assert!(image.is_file_surface());
        assert_eq!(image.buffer_number(), number);
        assert!(image.save(None).is_err());
        assert_eq!(std::fs::read_to_string(renamed)?, "<svg/>");
        Ok(())
    }

    /// Text limits do not reject images; loading the preview remains a separate lazy operation.
    #[test]
    fn image_open_does_not_decode_or_apply_text_size_limit() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("large.webp");
        std::fs::File::create(&path)?.set_len(17 * 1024 * 1024)?;
        let image = Document::open(&path)?;
        assert!(image.is_file_surface());
        assert!(image.text.is_empty());
        let missing = Document::open(&directory.path().join("missing.gif"))?;
        assert!(missing.is_file_surface());
        Ok(())
    }
}
