//! The replica suffix of the single store manifest. Each imported record
//! commits in one atomic manifest publish after its blobs and WAL frame are
//! durable; periodic checkpoints advance `base` and retire covered WAL segments.
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;
use worth_id::{AuditStream, HomeId};
type Digest = [u8; 32];

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplicaBinding {
    pub lineage: Digest,
    pub release: Digest,
    pub member: Digest,
    pub generation: u64,
    pub channel: Digest,
    pub authority: Digest,
}
impl ReplicaBinding {
    pub(crate) fn stream(self, home: HomeId) -> AuditStream {
        AuditStream::new(home, self.lineage, self.release)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReplicaPoint {
    pub(crate) lsn: u64,
    pub(crate) epoch: u32,
    pub(crate) digest: Digest,
}
impl ReplicaPoint {
    pub fn lsn(self) -> u64 {
        self.lsn
    }
    pub fn epoch(self) -> u32 {
        self.epoch
    }
    pub fn prefix_digest(self) -> Digest {
        self.digest
    }
    pub fn to_bytes(self) -> Vec<u8> {
        let mut out = LeWriter::default();
        self.write(&mut out);
        out.finish()
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("replica point", bytes);
        let point = Self::read(&mut input)?;
        input.end()?;
        Ok(point)
    }
    pub(crate) fn write(self, out: &mut LeWriter) {
        out.u64(self.lsn).u32(self.epoch).bytes(&self.digest);
    }
    pub(crate) fn read(input: &mut LeReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            lsn: input.u64()?,
            epoch: input.u32()?,
            digest: input.array()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Role {
    InstallingReplica,
    Replica,
    Quarantined,
    Retired,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReplicaEnrollment {
    pub binding: ReplicaBinding,
    pub role: Role,
    /// Original base installation seed identity (immutable after install).
    pub installed: ReplicaPoint,
    /// Moving checkpoint continuity base (advances on periodic WAL-retiring checkpoints).
    pub base: ReplicaPoint,
    pub durable: ReplicaPoint,
    pub token: Digest,
}
impl ReplicaEnrollment {
    pub(crate) fn encode(self, out: &mut LeWriter) {
        let b = self.binding;
        out.u8(match self.role {
            Role::InstallingReplica => 5,
            Role::Replica => 6,
            Role::Quarantined => 7,
            Role::Retired => 8,
        })
        .bytes(&b.lineage)
        .bytes(&b.release)
        .bytes(&b.member)
        .u64(b.generation)
        .bytes(&b.channel)
        .bytes(&b.authority);
        self.installed.write(out);
        self.base.write(out);
        self.durable.write(out);
        out.bytes(&self.token);
    }
    pub(crate) fn decode(
        input: &mut LeReader<'_>,
        cut: u64,
        through: u64,
        epoch: u32,
    ) -> Result<Self, Error> {
        let role = match input.u8()? {
            5 => Role::InstallingReplica,
            6 => Role::Replica,
            7 => Role::Quarantined,
            8 => Role::Retired,
            _ => return Err(Error::ReplicaRole),
        };
        let binding = ReplicaBinding {
            lineage: input.array()?,
            release: input.array()?,
            member: input.array()?,
            generation: input.u64()?,
            channel: input.array()?,
            authority: input.array()?,
        };
        let installed = ReplicaPoint::read(input)?;
        let base = ReplicaPoint::read(input)?;
        let durable = ReplicaPoint::read(input)?;
        let token = input.array()?;
        if installed.lsn > base.lsn
            || base.lsn != cut
            || durable.lsn != through
            || cut > through
            || installed.epoch > base.epoch
            || base.epoch > durable.epoch
            || durable.epoch > epoch
            || (role == Role::InstallingReplica) != (cut == 0 && installed.lsn == 0)
        {
            return Err(Error::corrupt("manifest", 0, "invalid imported prefix"));
        }
        Ok(Self {
            binding,
            role,
            installed,
            base,
            durable,
            token,
        })
    }
}
