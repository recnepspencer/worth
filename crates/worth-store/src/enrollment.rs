pub(crate) mod replica;
use crate::little_endian::{LeReader, LeWriter};
use crate::{BackupId, Error};

type Digest = [u8; 32];
pub type ArchiveId = Digest;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveEnd {
    Drain,
    BreakCoverage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveState {
    Starting,
    Active,
    Drained,
    Broken,
    SourceDamaged,
    CoverageLost,
}

/// A portable custody record. Like BackupId it is a verification input only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RangeReceipt {
    pub(crate) archive: ArchiveId,
    pub(crate) base: BackupId,
    pub(crate) through: u64,
    pub(crate) prefix: Digest,
    pub(crate) range: Digest,
    pub(crate) key: Digest,
    pub(crate) base_prefix: Digest,
}

impl RangeReceipt {
    pub fn through(self) -> u64 {
        self.through
    }
    pub fn prefix_digest(self) -> Digest {
        self.prefix
    }
    pub fn base(self) -> BackupId {
        self.base
    }
    pub fn archive_id(self) -> ArchiveId {
        self.archive
    }
    pub fn to_bytes(self) -> Vec<u8> {
        let mut out = LeWriter::default();
        out.bytes(&self.archive)
            .bytes(&self.base.to_bytes())
            .u64(self.through)
            .bytes(&self.prefix)
            .bytes(&self.range)
            .bytes(&self.key)
            .bytes(&self.base_prefix);
        out.finish()
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("range receipt", bytes);
        let receipt = Self {
            archive: input.array()?,
            base: BackupId::from_bytes(input.array()?),
            through: input.u64()?,
            prefix: input.array()?,
            range: input.array()?,
            key: input.array()?,
            base_prefix: input.array()?,
        };
        input.end()?;
        Ok(receipt)
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArchiveStatus {
    pub archive_id: ArchiveId,
    pub attempt: Digest,
    pub cut_lsn: u64,
    pub state: ArchiveState,
    pub held_bytes: u64,
    pub bytes_at_risk: u64,
    pub verified_through: Option<u64>,
    pub witnessed_through: Option<u64>,
    pub last_drill: Option<u64>,
    pub retired_through: u64,
    pub unwitnessed: bool,
    pub acknowledged: Option<RangeReceipt>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Enrollment {
    pub(crate) archive: ArchiveId,
    pub(crate) attempt: Digest,
    pub(crate) lineage: Digest,
    pub(crate) deployment: Digest,
    pub(crate) release: Digest,
    pub(crate) cut: u64,
    pub(crate) generation: u64,
    pub(crate) state: ArchiveState,
    pub(crate) ack: Option<RangeReceipt>,
    pub(crate) floor: u32,
    pub(crate) verified: Option<u64>,
    pub(crate) witness: Option<u64>,
    pub(crate) drill: Option<u64>,
    pub(crate) cap: u64,
    pub(crate) max_frames: u64,
}

fn optional(n: u64) -> Option<u64> {
    (n != u64::MAX).then_some(n)
}

impl Enrollment {
    pub(crate) fn live(self) -> bool {
        !matches!(self.state, ArchiveState::Broken | ArchiveState::Drained)
    }
    pub(crate) fn status(
        self,
        (held_bytes, bytes_at_risk, retired_through): (u64, u64, u64),
    ) -> ArchiveStatus {
        ArchiveStatus {
            archive_id: self.archive,
            attempt: self.attempt,
            cut_lsn: self.cut,
            state: self.state,
            held_bytes,
            bytes_at_risk,
            retired_through,
            verified_through: self.verified,
            witnessed_through: self.witness,
            last_drill: self.drill,
            unwitnessed: self.ack.is_some_and(|a| Some(a.through) != self.witness),
            acknowledged: self.ack,
        }
    }
    pub(crate) fn encode(self, out: &mut LeWriter) {
        out.u8(match self.state {
            ArchiveState::Starting => 1,
            ArchiveState::Active => 2,
            ArchiveState::Drained => 3,
            ArchiveState::Broken => 4,
            ArchiveState::SourceDamaged => 9,
            ArchiveState::CoverageLost => 10,
        })
        .bytes(&self.archive)
        .bytes(&self.attempt)
        .bytes(&self.lineage)
        .bytes(&self.deployment)
        .bytes(&self.release)
        .u64(self.cut)
        .u64(self.generation)
        .u64(self.cap)
        .u64(self.max_frames)
        .u32(self.floor);
        for n in [self.verified, self.witness, self.drill] {
            out.u64(n.unwrap_or(u64::MAX));
        }
        out.u8(u8::from(self.ack.is_some()));
        if let Some(ack) = self.ack {
            out.bytes(&ack.to_bytes());
        }
    }
    pub(crate) fn decode(
        input: &mut LeReader<'_>,
        checkpoint: u64,
        durable: u64,
    ) -> Result<Option<Self>, Error> {
        let bad = || Error::corrupt("manifest", 0, "archive enrollment");
        if input.rest().is_empty() {
            return Ok(None);
        }
        let state = match input.u8()? {
            1 => ArchiveState::Starting,
            2 => ArchiveState::Active,
            3 => ArchiveState::Drained,
            4 => ArchiveState::Broken,
            9 => ArchiveState::SourceDamaged,
            10 => ArchiveState::CoverageLost,
            _ => return Err(bad()),
        };
        let mut value = Self {
            state,
            archive: input.array()?,
            attempt: input.array()?,
            lineage: input.array()?,
            deployment: input.array()?,
            release: input.array()?,
            cut: input.u64()?,
            generation: input.u64()?,
            cap: input.u64()?,
            max_frames: input.u64()?,
            floor: input.u32()?,
            verified: optional(input.u64()?),
            witness: optional(input.u64()?),
            drill: optional(input.u64()?),
            ack: None,
        };
        if input.u8()? == 1 {
            let ack = RangeReceipt::from_bytes(input.take(232)?)?;
            if ack.archive != value.archive
                || ack.base.attempt != value.attempt
                || !(value.cut..=durable).contains(&ack.through)
                || state == ArchiveState::Starting
            {
                return Err(bad());
            }
            value.ack = Some(ack);
        }
        if value.max_frames == 0
            || value.cap == 0
            || value.cut > checkpoint
            || (matches!(state, ArchiveState::Active | ArchiveState::Drained)
                && value.ack.is_none())
            || (value.live() && checkpoint > value.ack.map_or(value.cut, RangeReceipt::through))
        {
            return Err(bad());
        }
        Ok(Some(value))
    }
}
