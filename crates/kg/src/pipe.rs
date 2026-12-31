use std::{io, os::windows::ffi::OsStrExt as _, path::Path, ptr};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
        },
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

#[derive(Debug)]
pub(crate) struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is an immutable allocation from Win32, freed only on drop.
unsafe impl Send for SecurityDescriptor {}

impl SecurityDescriptor {
    pub(crate) fn as_ptr(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from ConvertStringSecurityDescriptorToSecurityDescriptorW and is freed once here.
        unsafe { LocalFree(self.0) };
    }
}

/// Clears the inherit flag on this process's std handles, so a child started next does not hold
/// the caller's pipes open even when Rust's `Command` passes handles on.
pub(crate) fn stop_inheriting_std_handles() {
    use std::os::windows::io::AsRawHandle;

    let handles = [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        // SAFETY: a std handle belongs to the process; clearing its inherit flag changes nothing else.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

pub(crate) fn current_user_only() -> io::Result<SecurityDescriptor> {
    current_user_security(false)
}

fn current_user_security(inherit: bool) -> io::Result<SecurityDescriptor> {
    let sddl: Vec<u16> = if inherit {
        format!("D:P(A;OICI;GA;;;{})", current_user_sid()?)
    } else {
        format!("D:P(A;;GA;;;{})", current_user_sid()?)
    }
    .encode_utf16()
    .chain([0])
    .collect();
    let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
    // SAFETY: sddl is NUL-terminated; sd is written on success.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut sd,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(SecurityDescriptor(sd))
}

pub(crate) fn secure_file(path: &Path) -> io::Result<()> {
    apply_current_user_dacl(path, false)
}

pub(crate) fn secure_directory(path: &Path) -> io::Result<()> {
    apply_current_user_dacl(path, true)
}

fn apply_current_user_dacl(path: &Path, inherit: bool) -> io::Result<()> {
    let security = current_user_security(inherit)?;
    let mut present = 0;
    let mut dacl = ptr::null_mut();
    let mut defaulted = 0;
    // SAFETY: `security` holds a valid descriptor, and the three out-pointers are valid for the call.
    if unsafe {
        GetSecurityDescriptorDacl(
            security.as_ptr(),
            &raw mut present,
            &raw mut dacl,
            &raw mut defaulted,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if present == 0 {
        return Err(io::Error::other("current-user DACL is missing"));
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is NUL-terminated, `dacl` belongs to `security` and outlives the call.
    let error = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            dacl.cast_const(),
            ptr::null(),
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(
            i32::try_from(error).unwrap_or(i32::MAX),
        ));
    }
    Ok(())
}

pub(crate) fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: the pseudo handle from GetCurrentProcess needs no closing; `token` is written on success.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    token_sid(token)
}

pub(crate) fn process_user_sid(process: HANDLE) -> io::Result<String> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: `process` is an open handle; `token` is written on success.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    token_sid(token)
}

fn token_sid(token: HANDLE) -> io::Result<String> {
    let sid = token_user_sid(token);
    // SAFETY: `token` is an open handle owned here.
    unsafe { CloseHandle(token) };
    sid
}

fn token_user_sid(token: HANDLE) -> io::Result<String> {
    let mut len = 0u32;
    // SAFETY: a null buffer only asks the needed length; then `buffer` holds at least `len` bytes.
    let (filled, buffer) = unsafe {
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &raw mut len);
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        let filled = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            len,
            &raw mut len,
        );
        (filled, buffer)
    };
    if filled == 0 {
        return Err(io::Error::last_os_error());
    }
    if (len as usize) < std::mem::size_of::<TOKEN_USER>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "token user buffer is smaller than TOKEN_USER",
        ));
    }
    // SAFETY: GetTokenInformation filled `buffer` with a TOKEN_USER whose SID lives in `buffer`.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text = ptr::null_mut();
    // SAFETY: `sid` is valid while `buffer` lives; `text` is written on success.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `text` is a NUL-terminated string from ConvertSidToStringSidW, freed with LocalFree.
    let sid = unsafe {
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        sid
    };
    Ok(sid)
}
