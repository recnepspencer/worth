//! An exclusive, independent device per member. It stores no log, vote or
//! election decisions. Its only promise is that this member cannot resume
//! an incarnation older than one which has escaped to a peer.
//!
//! The witness must be outside the voter disk's failure and restore domain.
//! Its enrollment entropy is fresh, single-use and never stored on the voter.
//! Copying or resetting this independent trust root violates the Media
//! contract for custody. Losing it takes this voter out of service.
use super::{ClusterConfig, VoterState};
use crate::little_endian::{LeReader, LeWriter};
use crate::media::read_all;
use crate::{Error, Media, WriterLease};
use worth_id::{Derivation, Domain};

const NAME: &str = "continuity";
const MAGIC: &[u8] = b"WCT1";

/// A currently locked enrollment on an independent, non-rewindable device.
/// Hold the exclusive lease until the voter closes, including during repair.
pub struct VoterWitness {
    media: Box<dyn Media>,
    _lease: WriterLease,
    pin: [u8; 32],
    binding: [u8; 32],
    issued: u32,
    floor: (u32, u64),
}

/// The local enrollment and the fixed group configuration are inseparable
/// at every Store open, including offline repair.
pub struct VoterSite {
    pub(super) config: ClusterConfig,
    pub(super) witness: VoterWitness,
}

impl VoterWitness {
    /// Provision once, before choosing genesis. Supply fresh independent
    /// KMS entropy and discard it after provisioning. Never derive the seed
    /// from a member key, certificate, voter directory or public pin.
    pub fn enroll(media: impl Media + 'static, entropy: [u8; 32]) -> Result<Self, Error> {
        let lease = media.lock()?;
        if !media.list("")?.is_empty() || entropy == [0; 32] {
            return Err(Error::DirectoryOccupied);
        }
        let this = Self {
            _lease: lease,
            media: Box::new(media),
            pin: Self::derive_pin(entropy),
            binding: [0; 32],
            issued: 0,
            floor: (0, 0),
        };
        this.save()?;
        Ok(this)
    }
    pub fn derive_pin(entropy: [u8; 32]) -> [u8; 32] {
        Derivation::new(Domain::VoterEnrollment)
            .fixed(&entropy)
            .finish()
    }
    pub fn pin(&self) -> [u8; 32] {
        self.pin
    }

    /// Missing or corrupt custody never falls back to enrollment.
    pub fn open(media: impl Media + 'static) -> Result<Self, Error> {
        Self::resume(Box::new(media))
    }
    fn resume(media: Box<dyn Media>) -> Result<Self, Error> {
        let lease = media.lock()?;
        let bytes = read_all(media.as_ref(), NAME)?;
        let mut r = LeReader::new(NAME, &bytes);
        r.expect(MAGIC, "voter witness format")?;
        let pin = r.array()?;
        let binding = r.array()?;
        let issued = r.u32()?;
        let floor = (r.u32()?, r.u64()?);
        let checksum = r.u32()?;
        r.end()?;
        if floor.0 > issued
            || checksum
                != crate::crc32c(
                    bytes
                        .get(..bytes.len().saturating_sub(4))
                        .ok_or(Error::VoterRollback)?,
                )
        {
            return Err(Error::VoterRollback);
        }
        Ok(Self {
            _lease: lease,
            media,
            pin,
            binding,
            issued,
            floor,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = LeWriter::default();
        w.bytes(MAGIC)
            .bytes(&self.pin)
            .bytes(&self.binding)
            .u32(self.issued)
            .u32(self.floor.0)
            .u64(self.floor.1);
        let mut bytes = w.finish();
        bytes.extend_from_slice(&crate::crc32c(&bytes).to_le_bytes());
        bytes
    }

    fn save(&self) -> Result<(), Error> {
        self.media.atomic_replace(NAME, &self.encode())
    }

    // A repeat vote or heartbeat need not write anything. Probe the
    // original handle before counting a peer round even on these paths.
    pub(super) fn check(&self) -> Result<(), Error> {
        if read_all(self.media.as_ref(), NAME)? != self.encode() {
            return Err(Error::VoterRollback);
        }
        Ok(())
    }

    pub fn bind(self, config: ClusterConfig) -> Result<VoterSite, Error> {
        let enrolled = config
            .genesis
            .members
            .into_iter()
            .zip(config.genesis.witnesses)
            .any(|(member, pin)| member == config.local && pin == self.pin);
        if !enrolled {
            return Err(Error::VoterRollback);
        }
        Ok(VoterSite {
            config,
            witness: self,
        })
    }
    pub(super) fn vacant(&self) -> Result<(), Error> {
        if self.floor != (0, 0) {
            return Err(Error::VoterRollback);
        }
        Ok(())
    }

    // Reserve a fresh namespace before writing the data manifest. An
    // interrupted open can skip a number but can never reuse it, even if
    // an unconfirmed manifest was copied before a later crash.
    pub(super) fn reserve(&mut self, state: &mut VoterState) -> Result<(), Error> {
        let binding = Derivation::new(Domain::VoterBinding)
            .fixed(&state.config.digest)
            .fixed(&state.config.local)
            .finish();
        if (self.binding != [0; 32] && binding != self.binding)
            || state.lease_epoch > self.issued
            || (state.lease_epoch, state.revision) < self.floor
        {
            return Err(Error::VoterRollback);
        }
        self.binding = binding;
        self.issued = self.issued.checked_add(1).ok_or(Error::Exhausted)?;
        self.save()?;
        state.lease_epoch = self.issued;
        state.revision = 0;
        Ok(())
    }

    // Ordered after full local durability and before returning any promise.
    // A crash in this gap leaves a newer, unpublished local state, which
    // recovery can adopt under a freshly reserved namespace.
    pub(super) fn confirm(&mut self, state: &VoterState) -> Result<(), Error> {
        let next = (state.lease_epoch, state.revision);
        if next <= self.floor || state.lease_epoch != self.issued {
            return Err(Error::VoterRollback);
        }
        self.floor = next;
        self.save()
    }
}
