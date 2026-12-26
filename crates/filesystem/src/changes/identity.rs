//! Platform identity is evidence for a rename, never a substitute for checking its contents.

use std::{
    fs::{File, OpenOptions},
    path::Path,
};

/// Stable filesystem object identifier; equal contents alone cannot establish this identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileIdentity(u64, u64, u64);

impl FileIdentity {
    /// Inspect an already opened handle without following a second pathname lookup.
    pub(super) fn of(file: &File) -> Option<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
            };
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
                return None;
            }
            Some(Self(
                info.dwVolumeSerialNumber as u64,
                (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64,
                (info.ftCreationTime.dwHighDateTime as u64) << 32
                    | info.ftCreationTime.dwLowDateTime as u64,
            ))
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = file.metadata().ok()?;
            Some(Self(meta.dev(), meta.ino(), 0))
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = file;
            None
        }
    }

    /// Check the volume and file index immediately across a successful exclusive rename.
    /// Windows may reuse the destination name's prior creation time (NTFS tunnelling).
    /// Ordinary stale checks still compare the complete identity including creation time.
    pub fn same_object_after_rename(self, other: Self) -> bool {
        (self.0, self.1) == (other.0, other.1)
    }

    /// Read a real file or directory identity; links are deliberately not associated as moves.
    pub fn at(path: &Path) -> Option<Self> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink() {
            return None;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            };
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return None;
            }
            Self::of(
                &OpenOptions::new()
                    .read(true)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                    .open(path)
                    .ok()?,
            )
        }
        #[cfg(not(windows))]
        {
            Self::of(&OpenOptions::new().read(true).open(path).ok()?)
        }
    }

    /// For content stability only, follow the already-authorized document path just as open does.
    pub(super) fn target_at(path: &Path) -> Option<Self> {
        Self::of(&File::open(path).ok()?)
    }
}
