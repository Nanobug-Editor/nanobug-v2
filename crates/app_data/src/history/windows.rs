//! Windows installation-specific history storage with an explicit private DACL.

use anyhow::{Context, Result, ensure};
use nanobug_ui_model::display_path;
use std::{
    ffi::{OsStr, c_void},
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE,
        LocalFree,
    },
    Security::{
        ACCESS_ALLOWED_ACE, ACL,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW,
        },
        DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
        GetTokenInformation, IsValidSid, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
        SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{
        CreateDirectoryW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

/// Windows SYSTEM's well-known account identifier.
const SYSTEM_SID: &str = "S-1-5-18";
/// Built-in administrators are trusted to administer the installation's private data.
const ADMINISTRATORS_SID: &str = "S-1-5-32-544";

/// A security descriptor or SID string allocated by a Windows LocalAlloc API.
struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    /// Release the native allocation exactly once when its borrowed pointers are no longer used.
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// An owned access token handle, separate from the process's pseudo-handle.
struct Token(HANDLE);

impl Drop for Token {
    /// Close the process token after extracting its current user identity.
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Create the current account's private child of the installer-owned `root`.
pub(super) fn private_directory(root: &Path) -> Result<PathBuf> {
    verify_directory(root)
        .context("The installed history root must be created by Nanobug Setup")?;
    if let Some(parent) = root.parent() {
        verify_directory(parent)?;
    }
    let sid = current_sid()?;
    let path = root.join(&sid);
    let descriptor = descriptor(&format!(
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})"
    ))?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let name = wide(path.as_os_str());
    // Supply the private DACL at creation: there is no interval with inherited public access.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 {
        let error = unsafe { GetLastError() };
        ensure!(
            error == ERROR_ALREADY_EXISTS,
            "Create private file history directory: {}",
            std::io::Error::from_raw_os_error(error as i32)
        );
    }
    verify_directory(&path)?;
    let (existing, owner, _) = security(&path)?;
    let owner = sid_string(owner)?;
    ensure!(
        owner == sid || owner == SYSTEM_SID || owner == ADMINISTRATORS_SID,
        "The history directory belongs to another account"
    );
    drop(existing);
    let dacl = descriptor_dacl(descriptor.0)?;
    let status = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        )
    };
    ensure!(
        status == 0,
        "Protect private file history directory: {}",
        std::io::Error::from_raw_os_error(status as i32)
    );
    verify_private_acl_for(&path, &sid)?;
    Ok(path)
}

/// Check that only the account, SYSTEM and administrators receive access.
#[cfg(test)]
pub(super) fn verify_private_acl(path: &Path) -> Result<()> {
    verify_private_acl_for(path, &current_sid()?)
}

/// Reject links and non-directory entries before using a history root or account directory.
fn verify_directory(path: &Path) -> Result<()> {
    let name = wide(path.as_os_str());
    let attributes = unsafe { GetFileAttributesW(name.as_ptr()) };
    ensure!(
        attributes != INVALID_FILE_ATTRIBUTES,
        "Read file history directory {}: {}",
        display_path(path),
        std::io::Error::last_os_error()
    );
    ensure!(
        attributes & FILE_ATTRIBUTE_DIRECTORY != 0
            && attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "File history storage must be a real directory, not a link: {}",
        display_path(path)
    );
    Ok(())
}

/// Return the process account SID, using aligned storage for variable-length token information.
fn current_sid() -> Result<String> {
    let mut handle = null_mut();
    success(
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) },
        "Open process account token",
    )?;
    let token = Token(handle);
    let mut size = 0;
    unsafe {
        GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut size);
    }
    ensure!(
        unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER
            && size as usize >= size_of::<TOKEN_USER>(),
        "Read process account token size"
    );
    let mut storage = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    success(
        unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                storage.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        },
        "Read process account identity",
    )?;
    let user = unsafe { &*storage.as_ptr().cast::<TOKEN_USER>() };
    sid_string(user.User.Sid)
}

/// Convert valid `sid` into an owned string while releasing Windows' temporary allocation.
fn sid_string(sid: PSID) -> Result<String> {
    ensure!(
        !sid.is_null() && unsafe { IsValidSid(sid) } != 0,
        "Invalid file history account SID"
    );
    let mut text = null_mut();
    success(
        unsafe { ConvertSidToStringSidW(sid, &mut text) },
        "Format file history account SID",
    )?;
    let allocation = LocalAllocation(text.cast());
    let mut length = 0;
    while length < 256 && unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    ensure!(length < 256, "Oversized file history account SID");
    let result = String::from_utf16(unsafe { std::slice::from_raw_parts(text, length) })?;
    drop(allocation);
    Ok(result)
}

/// Parse a bounded built-in `sddl` access policy into a native self-relative descriptor.
fn descriptor(sddl: &str) -> Result<LocalAllocation> {
    let text = wide(OsStr::new(sddl));
    let mut descriptor = null_mut();
    success(
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            )
        },
        "Build file history security descriptor",
    )?;
    Ok(LocalAllocation(descriptor))
}

/// Get an owned descriptor plus owner and DACL pointers valid for the allocation's lifetime.
fn security(path: &Path) -> Result<(LocalAllocation, PSID, *mut ACL)> {
    let name = wide(path.as_os_str());
    let (mut owner, mut dacl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    let status = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    ensure!(
        status == 0,
        "Read file history permissions: {}",
        std::io::Error::from_raw_os_error(status as i32)
    );
    Ok((LocalAllocation(descriptor), owner, dacl))
}

/// Return the explicit, non-null DACL owned by `descriptor`.
fn descriptor_dacl(descriptor: PSECURITY_DESCRIPTOR) -> Result<*mut ACL> {
    let (mut present, mut defaulted, mut dacl) = (0, 0, null_mut());
    success(
        unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) },
        "Read private history DACL",
    )?;
    ensure!(
        present != 0 && !dacl.is_null(),
        "File history requires an explicit access list"
    );
    Ok(dacl)
}

/// Check the effective `path` policy grants only `sid`, SYSTEM and administrators access.
fn verify_private_acl_for(path: &Path, sid: &str) -> Result<()> {
    let (descriptor, _, dacl) = security(path)?;
    let (mut control, mut revision) = (0, 0);
    success(
        unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) },
        "Read history inheritance flags",
    )?;
    ensure!(
        control & SE_DACL_PROTECTED != 0 && !dacl.is_null(),
        "File history privacy is not protected from parent inheritance"
    );
    ensure!(
        unsafe { (*dacl).AceCount } == 3,
        "Unexpected file history access entries"
    );
    let mut expected = std::collections::HashSet::from([
        sid.to_owned(),
        SYSTEM_SID.into(),
        ADMINISTRATORS_SID.into(),
    ]);
    for index in 0..unsafe { (*dacl).AceCount } {
        let mut ace = null_mut();
        success(
            unsafe { GetAce(dacl, index as u32, &mut ace) },
            "Read history access entry",
        )?;
        let allowed = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        ensure!(
            allowed.Header.AceType == 0 && allowed.Mask == FILE_ALL_ACCESS,
            "Unexpected file history access rule"
        );
        let trustee = sid_string((&allowed.SidStart as *const u32).cast_mut().cast())?;
        ensure!(
            expected.remove(&trustee),
            "Another account can access private file history"
        );
    }
    ensure!(
        expected.is_empty(),
        "File history is missing an authorized account"
    );
    Ok(())
}

/// Return Windows error context when `result` is a failing BOOL.
fn success(result: i32, operation: &str) -> Result<()> {
    ensure!(
        result != 0,
        "{operation}: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

/// Encode `text` for a synchronous Windows call with a terminating UTF-16 NUL.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply the installer's real root policy and create a writable but private account store.
    #[test]
    fn installer_policy_allows_private_sid_creation_without_shared_read_or_write() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path().join("history");
        std::fs::create_dir(&root)?;
        let script = include_str!("../../../../packaging/windows/installer.iss");
        let policy = script
            .lines()
            .find(|line| line.contains("HistoryConvertDescriptor('"))
            .and_then(|line| line.split('\'').nth(1))
            .context("Installer root policy")?;
        let root_descriptor = descriptor(policy)?;
        let dacl = descriptor_dacl(root_descriptor.0)?;
        let name = wide(root.as_os_str());
        let status = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                dacl,
                null(),
            )
        };
        ensure!(status == 0, "Install root test policy: {status}");
        let result = (|| -> Result<()> {
            // Inspect the descriptor again while retaining its owner for every borrowed ACE.
            let (owner, _, dacl) = security(&root)?;
            let mut users = None;
            for index in 0..unsafe { (*dacl).AceCount } {
                let mut ace = null_mut();
                success(
                    unsafe { GetAce(dacl, index as u32, &mut ace) },
                    "Inspect installer root ACL",
                )?;
                let allowed = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
                if sid_string((&allowed.SidStart as *const u32).cast_mut().cast())?
                    == "S-1-5-32-545"
                {
                    users = Some(allowed.Mask);
                }
            }
            drop(owner);
            let users = users.context("Installer grants directory creation to Users")?;
            ensure!(
                users & 4 != 0,
                "Users cannot create their account directory"
            );
            ensure!(
                users & (1 | 2 | 0x40 | 0x100 | 0x40000 | 0x10000) == 0,
                "Users can list, alter or delete shared history"
            );
            let private = private_directory(&root)?;
            std::fs::write(private.join("private.txt"), b"secret snapshot")?;
            verify_private_acl(&private)?;
            Ok(())
        })();
        // Restore a private full-control root so the temporary test tree can always be removed.
        let cleanup = descriptor(&format!(
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})",
            current_sid()?
        ))?;
        let cleanup_dacl = descriptor_dacl(cleanup.0)?;
        let status = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                cleanup_dacl,
                null(),
            )
        };
        ensure!(status == 0, "Restore temporary history ACL: {status}");
        result
    }
}
