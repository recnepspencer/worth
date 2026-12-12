use super::{bad, Digest, Inventory};
use crate::little_endian::{LeReader, LeWriter};
use crate::{BackupId, Error};
use worth_id::{usize_to_u64, CommitId, Derivation, Domain, HomeId};

pub(super) const HEADER: usize = 272;
const CLUSTER: &[u8] = b"WRTBASE1\x02\0\0\0";
const MAGIC: &[u8] = b"WRTBASE1\x01\0\0\0";

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryLimits {
    pub max_parts: u64,
    pub max_bytes: u64,
    pub max_depth: usize,
    pub max_logical_bytes: u64,
    pub max_entries: u64,
}

impl Default for RecoveryLimits {
    fn default() -> Self {
        Self {
            max_parts: 1_000_000,
            max_bytes: 1 << 30,
            max_depth: 128,
            max_logical_bytes: 1 << 34,
            max_entries: 100_000_000,
        }
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct BackupRequest {
    pub attempt: Digest,
    pub deployment: Digest,
    pub limits: RecoveryLimits,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupCut {
    pub home: HomeId,
    pub lineage: Digest,
    pub release: Digest,
    pub declarations: Digest,
    pub generation: u64,
    pub through: u64,
    pub epoch: u32,
    pub incarnation: u64,
    pub authority_floor: i64,
    pub main: CommitId,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupReceipt {
    pub(crate) voter_prefix: Option<Digest>,
    // A copied receipt can expose its report without allowing edited
    // public fields to authorize a different enrollment.
    pub(super) issued: Option<(BackupId, BackupCut)>,
    pub id: BackupId,
    pub cut: BackupCut,
    pub parts: u64,
    pub bytes: u64,
}

pub(super) struct Header {
    pub voter_prefix: Option<Digest>,
    pub cut: BackupCut,
    pub top: Digest,
    pub inventory: Digest,
    pub parts: u64,
    pub bytes: u64,
}

impl Header {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = LeWriter::with_capacity(HEADER);
        let cut = self.cut;
        out.bytes(if self.voter_prefix.is_some() {
            CLUSTER
        } else {
            MAGIC
        })
        .bytes(&cut.home.to_bytes())
        .bytes(&cut.lineage)
        .bytes(&cut.release)
        .bytes(&cut.declarations)
        .u64(cut.generation)
        .u64(cut.through)
        .u32(cut.epoch)
        .u64(cut.incarnation)
        .bytes(&cut.authority_floor.to_le_bytes())
        .bytes(&cut.main.to_bytes())
        .bytes(&self.top)
        .bytes(&self.inventory)
        .u64(self.parts)
        .u64(self.bytes);
        if let Some(prefix) = self.voter_prefix {
            out.bytes(&prefix);
        }
        out.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("base", bytes);
        let clustered = bytes.starts_with(CLUSTER);
        input.expect(
            if clustered { CLUSTER } else { MAGIC },
            "unsupported checkpoint archive",
        )?;
        let cut = BackupCut {
            home: HomeId::from_bytes(input.array()?),
            lineage: input.array()?,
            release: input.array()?,
            declarations: input.array()?,
            generation: input.u64()?,
            through: input.u64()?,
            epoch: input.u32()?,
            incarnation: input.u64()?,
            authority_floor: i64::from_le_bytes(input.array()?),
            main: CommitId::from_bytes(input.array()?),
        };
        let header = Self {
            cut,
            top: input.array()?,
            inventory: input.array()?,
            parts: input.u64()?,
            bytes: input.u64()?,
            voter_prefix: clustered.then(|| input.array()).transpose()?,
        };
        input.end()?;
        if cut.generation == 0 || cut.epoch == 0 || header.parts == 0 {
            return Err(bad("empty checkpoint"));
        }
        Ok(header)
    }

    pub fn receipt(&self, id: BackupId) -> BackupReceipt {
        BackupReceipt {
            voter_prefix: self.voter_prefix,
            issued: None,
            id,
            cut: self.cut,
            parts: self.parts,
            bytes: self.bytes,
        }
    }
}

pub(super) fn inventory_digest(count: u64, bytes: &[u8]) -> Digest {
    Derivation::new(Domain::RecoveryInventory)
        .u64(count)
        .fixed(bytes)
        .finish()
}

pub(super) fn encode_inventory(parts: &Inventory) -> Vec<u8> {
    let mut out = LeWriter::default();
    for ((kind, digest), length) in parts {
        out.u8(*kind).bytes(digest).u64(*length);
    }
    out.finish()
}

pub(super) fn check(value: u64, limit: u64) -> Result<(), Error> {
    if value > limit {
        return Err(Error::TooLarge {
            bytes: value,
            limit,
        });
    }
    Ok(())
}

pub(super) fn size(value: u64) -> Result<usize, Error> {
    usize::try_from(value).map_err(|_| bad("invalid size"))
}

pub(super) fn page_bytes(body: &[u8], links: &[Digest]) -> Result<Vec<u8>, Error> {
    let mut out = LeWriter::default();
    out.u64(usize_to_u64(body.len()))
        .bytes(body)
        .count(links.len())?;
    for link in links {
        out.bytes(link);
    }
    Ok(out.finish())
}
