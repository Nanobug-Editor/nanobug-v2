//! Preserve image file identity without exposing binary bytes to text editing or writes.

use super::{Document, DocumentContent};
use crate::i18n;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

/// Whether `path` names a default Image preview format, ignoring extension case.
pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png"
                    | "jpg"
                    | "jpeg"
                    | "jpe"
                    | "svg"
                    | "gif"
                    | "webp"
                    | "bmp"
                    | "ico"
                    | "tif"
                    | "tiff"
            )
        })
}

impl Document {
    /// Whether this view represents an image whose bytes must never be saved as text.
    pub fn is_image(&self) -> bool {
        self.image
    }

    /// Retain the image at `path` without reading or decoding its bytes.
    pub(super) fn image_placeholder(path: PathBuf) -> Self {
        let mut document = Self::new("");
        document.path = Some(path);
        document.image = true;
        document.publish_content();
        document
    }

    /// Revalidate a retained image path while preserving its type and Session identity.
    pub(super) fn reload_image_placeholder(&mut self) -> Result<()> {
        let path = self
            .path
            .as_deref()
            .context(i18n::text("document.missing_filename"))?;
        ensure!(
            std::fs::metadata(path)?.is_file(),
            i18n::format("document.not_a_file", &[("path", &path.display())])
        );
        self.replace_file_contents(Self::image_placeholder(path.to_owned()));
        Ok(())
    }
}

impl DocumentContent {
    /// Reject text persistence for an image before creating or replacing any destination.
    pub(super) fn require_text(&self) -> Result<()> {
        ensure!(!self.image, i18n::text("editor.read_only_preview"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every image write path rejects the placeholder, including explicit and copied destinations.
    #[test]
    fn image_documents_never_write_placeholder_text() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let original = directory.path().join("image.PNG");
        let bytes = b"\x89PNG\0\xffbinary image bytes";
        std::fs::write(&original, bytes)?;
        let mut image = Document::open(&original)?;
        assert!(image.is_image());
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
        assert!(image.shared_view().is_image());
        assert!(image.fork().is_image());
        assert!(image.saved_version().is_image());
        let renamed = directory.path().join("drawing.data");
        std::fs::rename(&path, &renamed)?;
        image.relocate(renamed.clone());
        image.reload_file()?;
        image.unload_file_contents();
        image.load_file_contents()?;
        assert!(image.is_image());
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
        assert!(image.is_image());
        assert!(image.text.is_empty());
        let missing = Document::open(&directory.path().join("missing.gif"))?;
        assert!(missing.is_image());
        Ok(())
    }
}
