//! One validated component, opened relative to the held directory without links.
use cap_std::fs::Dir;
use rustix::fs::{Mode, OFlags};
use std::{ffi::CStr, ffi::CString, io};

use super::media_open::FileAccess;

// The normal native component limit is 255 bytes. Longer names still reach
// the filesystem so it retains ownership of the resulting error.
const NATIVE_NAME_BUFFER_BYTES: usize = 256;

fn with_name<T>(component: &str, open: impl FnOnce(&CStr) -> io::Result<T>) -> io::Result<T> {
    super::path::validate_component(component).map_err(|_| io::ErrorKind::InvalidInput)?;
    let capacity = component
        .len()
        .checked_add(1)
        .ok_or(io::ErrorKind::InvalidInput)?;
    if capacity <= NATIVE_NAME_BUFFER_BYTES {
        let mut storage = [0; NATIVE_NAME_BUFFER_BYTES];
        storage[..component.len()].copy_from_slice(component.as_bytes());
        let name = CStr::from_bytes_with_nul(&storage[..=component.len()])
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        return open(name);
    }
    let mut bytes = Vec::with_capacity(capacity);
    bytes.extend_from_slice(component.as_bytes());
    bytes.push(0);
    let name = CString::from_vec_with_nul(bytes).map_err(|_| io::ErrorKind::InvalidInput)?;
    open(&name)
}

pub(in crate::filesystem_media) fn directory(parent: &Dir, component: &str) -> io::Result<Dir> {
    with_name(component, |name| {
        let fd = rustix::fs::openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
        )?;
        Ok(Dir::from_std_file(std::fs::File::from(fd)))
    })
}

pub(super) fn file(
    parent: &Dir,
    component: &str,
    access: FileAccess,
) -> io::Result<cap_std::fs::File> {
    let access = match access {
        FileAccess::ReadOnly => OFlags::RDONLY,
        FileAccess::ReadWrite => OFlags::RDWR,
    };
    with_name(component, |name| {
        let fd = rustix::fs::openat(
            parent,
            name,
            access | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
        )?;
        Ok(cap_std::fs::File::from_std(std::fs::File::from(fd)))
    })
}
