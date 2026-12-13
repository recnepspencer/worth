//! Independent custody of the exact voter manifest, including genesis,
//! member, boot generation, term, grant and durable log boundaries.
//! Both devices stay exclusively locked for the lifetime of the voter.
use super::refused;
use crate::blob::sha256;
use crate::little_endian::{LeReader, LeWriter};
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::{Error, Media, WriterLease};
use std::sync::Arc;

const NAME: &str = "ballot";
type Digest = [u8; 32];

pub(super) struct Witness {
    _lock: WriterLease,
    device: Arc<dyn Media>,
    current: Digest,
}

impl Witness {
    pub(super) fn bind(
        device: Arc<dyn Media>,
        media: &dyn Media,
        manifest: &Manifest,
        create: bool,
    ) -> Result<Self, Error> {
        let bytes = manifest.encode()?;
        let current = sha256(&bytes);
        let witness = Self {
            _lock: device.lock()?,
            device,
            current,
        };
        if create {
            if !witness.device.list("")?.is_empty() {
                return Err(Error::DirectoryOccupied);
            }
            witness.record(current, current)?;
            media.atomic_replace(MANIFEST_NAME, &bytes)?;
        } else {
            witness.verify()?;
        }
        Ok(witness)
    }

    fn record(&self, before: Digest, after: Digest) -> Result<(), Error> {
        let mut w = LeWriter::with_capacity(68);
        w.bytes(&before).bytes(&after);
        self.device.atomic_replace(NAME, &w.finish_with_crc())
    }

    pub(super) fn verify(&self) -> Result<(), Error> {
        let invalid = || refused("missing or divergent independent voter witness");
        if self.device.stat(NAME)? != Some(68) {
            return Err(invalid());
        }
        let bytes = self.device.read_range(NAME, 0, 68)?;
        let mut r = LeReader::checked(NAME, &bytes)?;
        let pair: [Digest; 2] = [r.array()?, r.array()?];
        if !pair.contains(&self.current) {
            return Err(invalid());
        }
        Ok(())
    }

    // A crash during atomic replacement can leave either manifest. Name
    // exactly those two possibilities before writing, then retire the old
    // one before releasing any vote, durable match or leadership authority.
    pub(super) fn publish(&mut self, media: &dyn Media, manifest: &Manifest) -> Result<(), Error> {
        self.verify()?;
        let bytes = manifest.encode()?;
        let next = sha256(&bytes);
        self.record(self.current, next)?;
        media.atomic_replace(MANIFEST_NAME, &bytes)?;
        self.record(next, next)?;
        self.current = next;
        Ok(())
    }
}
