//! Check the DOS path used by Win32 against the open directory.

use std::ffi::OsStr;
use std::io;

use cap_std::fs::Dir;
use windows_namespace_request_sys::{FinalPathFlags, QueryFileIdInfo, QueryFinalPath};

/// Verify the *same* DOS spelling cap-primitives will use, including mount
/// prefixes, not just the path relative to the volume GUID. The stripped
/// path must reopen the pinned directory, never a device or another entry.
pub(super) fn require_dos_path(dir: &Dir) -> io::Result<()> {
    let query = QueryFinalPath::new(dir.try_clone()?.into_std_file())
        .with_flags(FinalPathFlags::VOLUME_NAME_DOS);
    let path = query
        .perform()
        .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?;
    verify_identity(dir, &path.to_os_string())
}

pub(super) fn require_component(name: &OsStr) -> io::Result<()> {
    if name.to_str().is_none_or(|part| part.ends_with(['.', ' '])) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ambiguous Windows directory path",
        ));
    }
    Ok(())
}

pub(super) fn verify_identity(dir: &Dir, path: &OsStr) -> io::Result<()> {
    let ambiguous = || {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "ambiguous Windows directory path",
        )
    };
    let dos = path
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .ok_or_else(ambiguous)?;
    if !matches!(dos.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..]) {
        return Err(ambiguous());
    }
    for part in dos.split('\\') {
        require_component(OsStr::new(part))?;
    }
    let reopened = Dir::open_ambient_dir(dos, cap_std::ambient_authority())
        .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?;
    let original = QueryFileIdInfo::new(dir.try_clone()?.into_std_file())
        .perform()
        .map_err(io::Error::from)?;
    let actual = QueryFileIdInfo::new(reopened.into_std_file())
        .perform()
        .map_err(io::Error::from)?;
    if original != actual {
        return Err(ambiguous());
    }
    Ok(())
}
