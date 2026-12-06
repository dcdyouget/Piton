//! Windows equivalent of the credential store's Unix 0700/0600 permissions.
//! Use a protected DACL with one current-user ACE. No credential manager or subprocess.
use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
use std::path::Path;
use std::ptr::{addr_of_mut, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    GetSecurityDescriptorControl, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION, PSID,
    SE_DACL_PROTECTED, SetFileSecurityW, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ALL_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::{Error, Result};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct Local(*mut core::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

// A word-aligned allocation holds TOKEN_USER and its variable-length SID together.
struct User(Vec<usize>);
impl User {
    fn current() -> Result<Self> {
        let mut token = null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(Error::CredentialStorage);
        }
        let token = Handle(token);
        let mut size = 0;
        unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut size) };
        if size < std::mem::size_of::<TOKEN_USER>() as u32 || size > 64 * 1024 {
            return Err(Error::CredentialStorage);
        }
        let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        if unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        } == 0
        {
            return Err(Error::CredentialStorage);
        }
        Ok(Self(buffer))
    }

    fn sid(&self) -> PSID {
        // GetTokenInformation populated TOKEN_USER and points within the retained allocation.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn sid_string(&self) -> Result<String> {
        let mut sid = null_mut();
        if unsafe { ConvertSidToStringSidW(self.sid(), &mut sid) } == 0 {
            return Err(Error::CredentialStorage);
        }
        let _free = Local(sid.cast());
        let mut length = 0;
        // ConvertSidToStringSidW returns a NUL-terminated string allocated by LocalAlloc.
        while unsafe { *sid.add(length) } != 0 {
            length += 1;
        }
        String::from_utf16(unsafe { std::slice::from_raw_parts(sid, length) })
            .map_err(|_| Error::CredentialStorage)
    }
}

pub(super) fn reject_reparse_point(metadata: &std::fs::Metadata) -> Result<()> {
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Error::CredentialStorage);
    }
    Ok(())
}

fn apply_sddl(path: &Path, sddl: &str) -> Result<()> {
    let sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(Error::CredentialStorage);
    }
    let _free = Local(descriptor);
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe {
        SetFileSecurityW(
            path.as_ptr(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor,
        )
    } == 0
    {
        return Err(Error::CredentialStorage);
    }
    Ok(())
}

pub(super) fn make_private(path: &Path) -> Result<()> {
    let user = User::current()?;
    // Inheritance propagates only this user to new files; P blocks parent ACLs.
    apply_sddl(path, &format!("D:P(A;OICI;FA;;;{})", user.sid_string()?))?;
    require_private(path)
}

pub(super) fn require_private(path: &Path) -> Result<()> {
    let user = User::current()?;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut descriptor = null_mut();
    let mut acl: *mut ACL = null_mut();
    if unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        )
    } != 0
    {
        return Err(Error::CredentialStorage);
    }
    let _free = Local(descriptor);
    let mut control = 0;
    let mut revision = 0;
    if descriptor.is_null()
        || unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0
        || control & SE_DACL_PROTECTED == 0
        || acl.is_null()
        || unsafe { (*acl).AceCount } != 1
    {
        return Err(Error::CredentialStorage);
    }
    let mut ace = null_mut();
    if unsafe { GetAce(acl, 0, &mut ace) } == 0 || ace.is_null() {
        return Err(Error::CredentialStorage);
    }
    let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
    // ACCESS_ALLOWED_ACE_TYPE is 0. Reject all other ACEs and all other trustees.
    if unsafe {
        (*ace).Header.AceType != 0
            || usize::from((*ace).Header.AceSize) < std::mem::size_of::<ACCESS_ALLOWED_ACE>()
            || (*ace).Mask != FILE_ALL_ACCESS
            || EqualSid(addr_of_mut!((*ace).SidStart).cast(), user.sid()) == 0
    } {
        return Err(Error::CredentialStorage);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Secrets;
    use crate::file_credentials::Files;

    #[test]
    fn credential_acl_is_private_even_below_a_shared_parent() {
        let root = tempfile::tempdir().unwrap();
        apply_sddl(root.path(), "D:P(A;OICI;FA;;;WD)").unwrap();
        let files = Files::new(root.path());
        let secret = "windows-fixture-key-not-a-real-server-key";
        files.write("fixture", secret).unwrap();
        let directory = root.path().join("link-credentials");
        let path = directory.join(format!("{}.json", crate::digest(b"fixture")));
        require_private(&directory).unwrap();
        require_private(&path).unwrap();
        assert_eq!(files.read("fixture").unwrap(), secret);

        apply_sddl(&path, "D:P(A;;FA;;;WD)").unwrap();
        assert!(
            files.read("fixture").is_err(),
            "refuse a shared credential file"
        );
        files.write("fixture", secret).unwrap();
        require_private(&path).unwrap();
        assert_eq!(files.read("fixture").unwrap(), secret);
        files.delete("fixture").unwrap();
        assert!(!path.exists());
    }
}
