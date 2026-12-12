//! One grammar for issuer requests and verification against admitted ranges.
use super::{bad, BackupReceipt, Digest, VerifiedChain};
use crate::little_endian::{LeReader, LeWriter};
use crate::{BackupId, Error};
use worth_id::{usize_to_u64, Derivation, Domain};

const MAGIC: &[u8] = b"WRTAUD01\x01\0";
const LENGTH: usize = 356;

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct AuditSigner {
    pub key_id: Digest,
    pub policy_epoch: u64,
}

#[derive(Clone, Eq, PartialEq)]
pub struct AnchorRequest {
    message: Vec<u8>,
    serial: u64,
    predecessor: Digest,
    end: u64,
    base: Digest,
    prefix: Digest,
    signer: AuditSigner,
}

impl AnchorRequest {
    pub(super) fn covers(&self, base: Digest, through: u64, prefix: Digest) -> bool {
        self.base == base && self.end == through && self.prefix == prefix
    }
    pub fn message(&self) -> &[u8] {
        &self.message
    }
    pub fn id(&self) -> Digest {
        Derivation::new(Domain::AuditAnchor)
            .fixed(&self.message)
            .finish()
    }
    pub fn serial(&self) -> u64 {
        self.serial
    }
    pub fn predecessor(&self) -> Digest {
        self.predecessor
    }
    pub fn end_lsn(&self) -> u64 {
        self.end
    }
    pub fn signer(&self) -> AuditSigner {
        self.signer
    }

    /// Reconstitute a retained request. Admission later compares the complete
    /// message with the bytes derived from the verified chain.
    pub fn from_message(message: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("anchor", message);
        input.expect(MAGIC, "anchor version")?;
        input.take(16 + 3 * 32)?;
        let serial = input.u64()?;
        let predecessor = input.array()?;
        // Skip the complete start point and digest, then the end tag.
        input.take(1 + 8 + 4 + 32 + 1)?;
        let end = input.u64()?;
        input.take(4)?;
        let prefix = input.array()?;
        let base = input.array()?;
        input.take(32)?;
        let signer = AuditSigner {
            key_id: input.array()?,
            policy_epoch: input.u64()?,
        };
        input.end()?;
        Ok(Self {
            message: message.to_vec(),
            serial,
            predecessor,
            end,
            base,
            prefix,
            signer,
        })
    }
}

// v2-guard: plain-data
#[derive(Clone, Eq, PartialEq)]
pub struct SignedAnchor {
    pub request: AnchorRequest,
    pub signatures: Vec<[u8; 64]>,
}

impl SignedAnchor {
    pub(super) fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut out = LeWriter::default();
        let count = match self.signatures.len() {
            1 => 1,
            2 => 2,
            _ => return Err(bad("signature count")),
        };
        out.bytes(self.request.message()).u8(count);
        for sig in &self.signatures {
            out.bytes(sig);
        }
        Ok(out.finish())
    }
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("signed anchor", bytes);
        let request = AnchorRequest::from_message(input.take(LENGTH)?)?;
        let count = input.u8()?;
        if !matches!(count, 1 | 2) {
            return Err(bad("signature count"));
        }
        let signatures = (0..count)
            .map(|_| input.array())
            .collect::<Result<_, _>>()?;
        input.end()?;
        Ok(Self {
            request,
            signatures,
        })
    }
}

/// External endorsements in issue order and later checkpoint identities
/// in switch order. The enrollment base comes from coverage.
// v2-guard: plain-data
pub struct AuditInterval {
    pub anchors: Vec<SignedAnchor>,
    pub rollovers: Vec<BackupId>,
}

impl VerifiedChain {
    fn boundary(&self, lsn: u64) -> Result<usize, Error> {
        if lsn == self.base().receipt().cut.through {
            return Ok(0);
        }
        self.intervals
            .binary_search_by_key(&lsn, |(_, range)| range.through)
            .map(|i| i + 1)
            .map_err(|_| Error::OutsideCoverage)
    }

    pub fn anchor_request(
        &self,
        previous: Option<&AnchorRequest>,
        end: u64,
        signer: AuditSigner,
        rollover: Option<BackupReceipt>,
    ) -> Result<AnchorRequest, Error> {
        let enrollment = self.base().receipt();
        let cut = enrollment.cut;
        let start = previous.map_or(cut.through, |p| p.end);
        let mut current = previous.map_or(enrollment.id.digest, |p| p.base);
        if let Some(next) = rollover {
            let c = next.cut;
            if previous.is_none()
                || c.home != cut.home
                || c.lineage != cut.lineage
                || c.release != cut.release
                || c.through != end
                || next.id.digest == current
            {
                return Err(Error::ArchiveDiverged);
            }
            current = next.id.digest;
        }
        let (serial, predecessor) = if let Some(prev) = previous {
            if prev.signer.policy_epoch > signer.policy_epoch
                || (start == end && prev.signer.key_id == signer.key_id && rollover.is_none())
            {
                return Err(Error::ArchiveDiverged);
            }
            (
                prev.serial.checked_add(1).ok_or(Error::Exhausted)?,
                prev.id(),
            )
        } else {
            if start != end {
                return Err(Error::ArchiveDiverged);
            }
            (0, [0; 32])
        };
        let ranges = self
            .intervals
            .get(self.boundary(start)?..self.boundary(end)?)
            .ok_or(Error::OutsideCoverage)?;
        let mut inventory = Derivation::new(Domain::RecoveryInventory)
            .fixed(b"WRTRLIST")
            .u64(usize_to_u64(ranges.len()));
        for (_, range) in ranges {
            inventory = inventory.fixed(&range.digest);
        }
        let mut out = LeWriter::with_capacity(LENGTH);
        out.bytes(MAGIC)
            .bytes(&cut.home.to_bytes())
            .bytes(&cut.lineage)
            .bytes(&cut.release)
            .bytes(&enrollment.id.digest)
            .u64(serial)
            .bytes(&predecessor);
        for lsn in [start, end] {
            let point = self.point(lsn)?;
            out.u8(u8::from(point.epoch().is_some()))
                .u64(lsn)
                .u32(point.epoch().unwrap_or(cut.epoch))
                .bytes(&point.prefix_digest());
        }
        out.bytes(&current)
            .bytes(&inventory.finish())
            .bytes(&signer.key_id)
            .u64(signer.policy_epoch);
        AnchorRequest::from_message(&out.finish())
    }

    pub(super) fn compare<'a>(
        &self,
        anchors: &'a [SignedAnchor],
        bases: &[BackupReceipt],
    ) -> Result<&'a AnchorRequest, Error> {
        let mut issued = Vec::<&SignedAnchor>::new();
        let mut bases = bases.iter();
        for signed in anchors {
            let request = &signed.request;
            // A delayed retry can arrive after later serials. Only an exact
            // match may be ignored, and it must not rewind the tip.
            let index = usize::try_from(request.serial).map_err(|_| Error::Exhausted)?;
            if issued.get(index) == Some(&signed) {
                continue;
            }
            let prior = issued.last().map(|s| &s.request);
            let rollover = if prior.is_some_and(|p| p.base != request.base) {
                Some(*bases.next().ok_or(Error::ArchiveDiverged)?)
            } else {
                None
            };
            let expected = self.anchor_request(prior, request.end, request.signer, rollover)?;
            if request != &expected {
                return Err(Error::corrupt(
                    "audit anchor",
                    request.serial,
                    "archive differs from anchor",
                ));
            }
            issued.push(signed);
        }
        if bases.next().is_some() {
            return Err(Error::ArchiveDiverged);
        }
        issued
            .last()
            .map(|s| &s.request)
            .ok_or(Error::OutsideCoverage)
    }
}
