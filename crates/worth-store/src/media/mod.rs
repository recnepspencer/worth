//! The `Media` seam and its two implementations.
//!
//! Every byte the store keeps goes through [`Media`]: [`FsMedia`] confines it
//! to one directory of a real file system, [`RamMedia`] keeps it on a
//! [`RamDisk`] that models exactly what survives a power loss and can crash
//! at a chosen operation ([`FaultPlan`]).

mod append_handles;
mod counters;
mod faults;
mod fs_media;
mod fused;
#[cfg_attr(windows, path = "os_synchronization_windows.rs")]
mod os_synchronization;
mod ram_disk;
mod ram_media;
mod seam;

pub use counters::{MediaCounterObserver, MediaCounterSnapshot};
pub use faults::{FaultEffect, FaultPlan};
pub use fs_media::FsMedia;
pub use ram_disk::RamDisk;
pub use ram_media::RamMedia;
pub use seam::{AchievedDurability, Media, SyncStrength, WriterLease};

/// Random-access page file shared by the pager and retained-handle policy.
pub(crate) const SLOTS_NAME: &str = "pages/slots.dat";

pub(crate) use fused::{FusedMedia, Health};
pub(crate) use seam::{read_all, sync_full};

/// Which directory opens the caller authorizes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectoryMode {
    /// Initialize missing or vacant media. Never recover an existing home.
    CreateOnly,
    /// Require an existing checkpoint or journal. Never initialize media.
    ExistingOnly,
}
