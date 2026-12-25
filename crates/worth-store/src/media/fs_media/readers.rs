//! How a writer and the snapshot readers of one directory see each other:
//! a reader's shared lock on the page index it opened, which the operating
//! system releases however the reader's process ends.

use std::fs::{File, TryLockError};
use std::io;

use cap_std::fs::OpenOptions;

use super::FsMedia;
use crate::{Error, MediaOp};

/// Keeps snapshot readers of every process off one artifact while it lives.
#[must_use = "dropping the exclusion lets readers share the artifact again"]
pub struct ReaderExclusion {
    _lock: Option<File>,
}

impl ReaderExclusion {
    /// For an artifact no snapshot reader can open.
    pub const fn unshared() -> Self {
        Self { _lock: None }
    }
}

/// A snapshot reader's share of one artifact: while it lives, no writer of
/// any process excludes the reader from it.
#[must_use = "dropping the share lets a writer delete the artifact"]
pub(crate) struct ReaderShare {
    _lock: File,
}

impl FsMedia {
    /// Shares `name` until the answer drops; refuses an absent one. Waits
    /// out a writer's exclusion, held only across deletions.
    pub(crate) fn share(&self, name: &str) -> Result<ReaderShare, Error> {
        let absent = || Error::NotFound {
            name: name.to_owned(),
        };
        let file = self
            .lockable(name, OpenOptions::new().read(true))?
            .ok_or_else(absent)?;
        loop {
            match file.lock_shared() {
                Ok(()) => return Ok(ReaderShare { _lock: file }),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(Error::io(MediaOp::Lock, name, &error)),
            }
        }
    }

    pub(super) fn exclude(&self, name: &str) -> Result<Option<ReaderExclusion>, Error> {
        let Some(file) = self.lockable(name, &Self::read_write(false))? else {
            return Ok(Some(ReaderExclusion::unshared()));
        };
        match file.try_lock() {
            Ok(()) => Ok(Some(ReaderExclusion { _lock: Some(file) })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(Error::io(MediaOp::Lock, name, &error)),
        }
    }

    fn lockable(&self, name: &str, options: &OpenOptions) -> Result<Option<File>, Error> {
        self.check(name)?;
        match self.open_file(name, options) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::io(MediaOp::Lock, name, &error)),
        }
    }
}
