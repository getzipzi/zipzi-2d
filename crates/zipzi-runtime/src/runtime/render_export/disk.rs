use crate::{error, Result};
use std::path::Path;

#[cfg(unix)]
pub(super) fn available(directory: &Path) -> Result<Option<u64>> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let path = CString::new(directory.as_os_str().as_bytes())
        .map_err(|e| error("INVALID_DESTINATION", &e.to_string()))?;
    let mut stat = MaybeUninit::<libc::statvfs>::uninit();
    // statvfs initializes the output on success, and both pointers live through the call.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(error(
            "RENDER_IO",
            &std::io::Error::last_os_error().to_string(),
        ));
    }
    let stat = unsafe { stat.assume_init() };
    let bytes = u128::from(stat.f_bavail) * u128::from(stat.f_frsize);
    Ok(Some(u64::try_from(bytes).unwrap_or(u64::MAX)))
}

#[cfg(windows)]
pub(super) fn available(directory: &Path) -> Result<Option<u64>> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<_> = directory.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0;
    // The API receives a live NUL-terminated directory and one writable u64.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, ptr::null_mut(), ptr::null_mut()) }
        == 0
    {
        return Err(error(
            "RENDER_IO",
            &std::io::Error::last_os_error().to_string(),
        ));
    }
    Ok(Some(free))
}

#[cfg(not(any(unix, windows)))]
pub(super) fn available(_directory: &Path) -> Result<Option<u64>> {
    Ok(None)
}
