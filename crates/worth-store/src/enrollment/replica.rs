//! The replica suffix of the single store manifest. The checkpoint is
//! immutable. A prepared successor lets recovery recognize a complete
//! append whose final manifest publication lost the race with a crash.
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
    pub clustered: bool,
    pub base: ReplicaPoint,
    pub durable: ReplicaPoint,
    pub token: Digest,
    pub prepared: Option<(ReplicaPoint, Digest)>,
}
impl ReplicaEnrollment {
    pub(crate) fn encode(self, out: &mut LeWriter) {
        let b = self.binding;
        let code = match self.role {
            Role::InstallingReplica => 5,
            Role::Replica => 6,
            Role::Quarantined => 7,
            Role::Retired => 8,
        };
        out.u8(if self.clustered { code + 4 } else { code })
            .bytes(&b.lineage)
            .bytes(&b.release)
            .bytes(&b.member)
            .u64(b.generation)
            .bytes(&b.channel)
            .bytes(&b.authority);
        self.base.write(out);
        self.durable.write(out);
        out.bytes(&self.token);
        if let Some((point, token)) = self.prepared {
            point.write(out);
            out.bytes(&token);
        }
    }
    pub(crate) fn decode(
        input: &mut LeReader<'_>,
        cut: u64,
        through: u64,
        epoch: u32,
    ) -> Result<Self, Error> {
        let code = input.u8()?;
        let clustered = matches!(code, 10..=12);
        let role = match if clustered { code - 4 } else { code } {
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
        let base = ReplicaPoint::read(input)?;
        let durable = ReplicaPoint::read(input)?;
        let token = input.array()?;
        let prepared = if input.rest().is_empty() {
            None
        } else {
            Some((ReplicaPoint::read(input)?, input.array()?))
        };
        if base.lsn != cut
            || durable.lsn != through
            || cut > through
            || base.epoch > durable.epoch
            || durable.epoch > epoch
            || (role == Role::InstallingReplica) != (cut == 0)
            || prepared.is_some_and(|(next, _)| {
                through.checked_add(1) != Some(next.lsn) || next.epoch != epoch
            })
        {
            return Err(Error::corrupt("manifest", 0, "invalid imported prefix"));
        }
        Ok(Self {
            binding,
            clustered,
            role,
            base,
            durable,
            token,
            prepared,
        })
    }
}
