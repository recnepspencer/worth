#[cfg(not(windows))]
mod capability_entries;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub(super) use capability_entries::{open, DirectoryEntries};
#[cfg(windows)]
pub(super) use windows::{open, DirectoryEntries};
