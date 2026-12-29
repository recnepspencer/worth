//! A replica stream past one packet never sits whole in RAM. The sender
//! packs it into a file under [`EXPORT_DIR`] on its own media, hashing it
//! as it goes, and reads each part back by range; the receiver verifies and
//! unpacks its staged file through bounded reads. Both stores sweep these
//! directories when they reopen.
use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use worth_id::usize_to_u64;

use super::ReplicaTransfer;
use crate::blob::Sha256Stream;
use crate::{Error, Media};

pub(crate) use crate::media::EXPORT_DIR;
/// The most bytes a spilled packer buffers or a staged reader reads at once.
const WINDOW: usize = 1 << 20;
/// The largest body one packet carries after its tag byte and CRC32C.
pub(super) const WHOLE_BODY: usize = ReplicaTransfer::MAX_BYTES - 5;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Packs a stream in RAM while it still fits one packet, then appends it
/// to a fresh file on the sender's media.
pub(super) struct Packer {
    media: Arc<dyn Media>,
    /// The spill file, once the stream outgrew one packet.
    name: Option<String>,
    buf: Vec<u8>,
    total: u64,
    limit: u64,
    hash: Sha256Stream,
}

/// A packed stream: whole, or spilled to a file this value owns.
pub(super) enum Packed {
    Whole(Vec<u8>),
    Spilled(Spill),
}

/// A spilled stream; dropping it removes the file. A store that is gone
/// by then sweeps it when it reopens.
pub(super) struct Spill {
    media: Weak<dyn Media>,
    name: String,
    pub total: u64,
    pub limit: u64,
    pub sha256: [u8; 32],
}

impl Packer {
    pub(super) fn new(media: Arc<dyn Media>, limit: u64) -> Self {
        Self {
            media,
            name: None,
            buf: Vec::new(),
            total: 0,
            limit,
            hash: Sha256Stream::default(),
        }
    }

    pub(super) fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let total = self
            .total
            .checked_add(usize_to_u64(bytes.len()))
            .ok_or(Error::Exhausted)?;
        let limit = self.limit;
        if total > limit {
            return Err(Error::TooLarge {
                bytes: total,
                limit,
            });
        }
        self.total = total;
        self.hash.update(bytes);
        let room = if self.name.is_some() {
            WINDOW
        } else {
            WHOLE_BODY
        };
        if self.buf.len().saturating_add(bytes.len()) <= room {
            self.buf.extend_from_slice(bytes);
            return Ok(());
        }
        self.flush()?;
        if bytes.len() >= WINDOW {
            self.media.append(spill_name(&mut self.name), bytes)?;
        } else {
            self.buf.extend_from_slice(bytes);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Error> {
        let buf = std::mem::take(&mut self.buf);
        if !buf.is_empty() {
            self.media.append(spill_name(&mut self.name), &buf)?;
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<Packed, Error> {
        if self.name.is_none() {
            return Ok(Packed::Whole(std::mem::take(&mut self.buf)));
        }
        self.flush()?;
        let name = self.name.take().ok_or(Error::Exhausted)?;
        Ok(Packed::Spilled(Spill {
            media: Arc::downgrade(&self.media),
            name,
            total: self.total,
            limit: self.limit,
            sha256: std::mem::take(&mut self.hash).finish(),
        }))
    }
}

/// The packer's spill file, named when it first spills.
fn spill_name(name: &mut Option<String>) -> &str {
    name.get_or_insert_with(|| {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        format!("{EXPORT_DIR}/{n}.stream")
    })
}

impl Drop for Packer {
    /// A packing refused part-way leaves no spill behind.
    fn drop(&mut self) {
        if let Some(name) = &self.name {
            drop(self.media.remove(name));
        }
    }
}

impl Spill {
    pub(super) fn read(&self, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let media = self.media.upgrade().ok_or(Error::OutsideCoverage)?;
        media.read_range(&self.name, offset, len)
    }
}

impl Drop for Spill {
    fn drop(&mut self) {
        if let Some(media) = self.media.upgrade() {
            drop(media.remove(&self.name));
        }
    }
}

/// A verified stream staged on the receiver's media; dropping it removes
/// the file.
pub(super) struct Staged {
    media: Arc<dyn Media>,
    name: String,
    start: u64,
    total: u64,
}

impl Staged {
    pub(super) fn new(media: Arc<dyn Media>, name: String, start: u64, total: u64) -> Self {
        Self {
            media,
            name,
            start,
            total,
        }
    }

    /// The SHA-256 of the staged stream, read in bounded windows.
    pub(super) fn sha256(&self) -> Result<[u8; 32], Error> {
        let mut hash = Sha256Stream::default();
        let end = self.start.saturating_add(self.total);
        let mut at = self.start;
        while at < end {
            let len = usize::try_from(end - at).map_or(WINDOW, |left| left.min(WINDOW));
            hash.update(&self.media.read_range(&self.name, at, len)?);
            at = at.saturating_add(usize_to_u64(len));
        }
        Ok(hash.finish())
    }

    /// The staged stream as a bounded [`Read`].
    pub(super) fn reader(&self) -> StagedReader<'_> {
        StagedReader {
            staged: self,
            at: self.start,
            window: Vec::new(),
            pos: 0,
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        drop(self.media.remove(&self.name));
    }
}

pub(super) struct StagedReader<'a> {
    staged: &'a Staged,
    at: u64,
    window: Vec<u8>,
    pos: usize,
}

impl Read for StagedReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.window.len() {
            let end = self.staged.start.saturating_add(self.staged.total);
            let left = end.saturating_sub(self.at);
            if left == 0 || out.is_empty() {
                return Ok(0);
            }
            let len = usize::try_from(left).map_or(WINDOW, |left| left.min(WINDOW));
            self.window = self
                .staged
                .media
                .read_range(&self.staged.name, self.at, len)?;
            self.at = self.at.saturating_add(usize_to_u64(len));
            self.pos = 0;
        }
        let ready = self.window.get(self.pos..).unwrap_or_default();
        let n = ready.len().min(out.len());
        if let (Some(dst), Some(src)) = (out.get_mut(..n), ready.get(..n)) {
            dst.copy_from_slice(src);
        }
        self.pos = self.pos.saturating_add(n);
        Ok(n)
    }
}
