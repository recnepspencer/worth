//! A base or extension whose packed stream outgrows one packet travels in
//! numbered parts: `tag (3 base | 4 extension) || point || previous (4
//! only) || stream_sha256 || total_bytes: u64 || part_index: u32 ||
//! total_parts: u32 || slice`, each packet closed by its own CRC32C. The
//! sender reads each part from its spilled stream; the receiver stages parts
//! in order under [`STAGING_DIR`] on its own media, checks the whole stream
//! against its SHA-256 once the last part lands, and sweeps every staged
//! stream when it reopens.
use worth_id::usize_to_u64;

use super::resume::{HeldParts, ReplicaResume};
use super::spill::{Spill, Staged};
use super::{ReplicaStore, ReplicaTransfer};
use crate::little_endian::{LeReader, LeWriter};
use crate::REPLICA_PART_BYTES;
use crate::{Error, Media, ReplicaPoint};

pub(super) const BASE_PART: u8 = 3;
pub(super) const EXTENSION_PART: u8 = 4;
pub(super) const STAGING_DIR: &str = "replica-staging";
/// A staged stream starts with `tag || stream_sha256 || total_bytes ||
/// total_parts`; its parts follow in order.
const STAGED_HEADER: usize = 1 + 32 + 8 + 4;

/// The packed stream of an offer sent in parts, spilled to the sender's
/// media until the receiver confirms its point.
pub(super) struct Stream {
    tag: u8,
    point: ReplicaPoint,
    previous: Option<ReplicaPoint>,
    parts: u32,
    spill: Spill,
}

fn part_count(total: u64, limit: u64) -> Result<u32, Error> {
    let part = usize_to_u64(REPLICA_PART_BYTES);
    if total == 0 || total > limit {
        return Err(Error::TooLarge {
            bytes: total,
            limit,
        });
    }
    u32::try_from(total.div_ceil(part)).map_err(|_| Error::Exhausted)
}

impl Stream {
    pub(super) fn new(
        tag: u8,
        point: ReplicaPoint,
        previous: Option<ReplicaPoint>,
        spill: Spill,
    ) -> Result<Self, Error> {
        Ok(Self {
            tag,
            point,
            previous,
            parts: part_count(spill.total, spill.limit)?,
            spill,
        })
    }

    pub(super) fn parts(&self) -> u32 {
        self.parts
    }

    pub(super) fn part(&self, index: u32) -> Result<ReplicaTransfer, Error> {
        let start = u64::from(index).saturating_mul(usize_to_u64(REPLICA_PART_BYTES));
        if index >= self.parts {
            return Err(Error::OutsideCoverage);
        }
        let len = self
            .spill
            .total
            .saturating_sub(start)
            .min(usize_to_u64(REPLICA_PART_BYTES));
        let slice = self
            .spill
            .read(start, usize::try_from(len).map_err(|_| Error::Exhausted)?)?;
        let mut out = LeWriter::with_capacity(slice.len().saturating_add(160));
        out.u8(self.tag);
        self.point.write(&mut out);
        if let Some(previous) = self.previous {
            previous.write(&mut out);
        }
        out.bytes(&self.spill.sha256)
            .u64(self.spill.total)
            .u32(index)
            .u32(self.parts)
            .count(slice.len())?
            .bytes(&slice);
        let completes = index.checked_add(1) == Some(self.parts);
        ReplicaTransfer::finish(self.point, out, completes)
    }
}

/// One received part, checked against the stream it claims to belong to.
pub(super) struct Part<'a> {
    pub tag: u8,
    pub point: ReplicaPoint,
    pub previous: Option<ReplicaPoint>,
    sha256: [u8; 32],
    total: u64,
    index: u32,
    parts: u32,
    slice: &'a [u8],
}

impl<'a> Part<'a> {
    pub(super) fn read(
        tag: u8,
        mut input: LeReader<'a>,
        config: crate::ReplicaConfig,
    ) -> Result<Self, Error> {
        let point = ReplicaPoint::read(&mut input)?;
        let previous = if tag == EXTENSION_PART {
            Some(ReplicaPoint::read(&mut input)?)
        } else {
            None
        };
        let sha256 = input.array()?;
        let total = input.u64()?;
        let index = input.u32()?;
        let parts = input.u32()?;
        let len = input.count(1)?;
        let slice = input.take(len)?;
        input.end()?;
        let start = u64::from(index).saturating_mul(usize_to_u64(REPLICA_PART_BYTES));
        let expected = total
            .saturating_sub(start)
            .min(usize_to_u64(REPLICA_PART_BYTES));
        // Only part zero starts a staged stream. Charge its actual WAL
        // frame separately so spare protocol capacity cannot fund blobs.
        let limit = if tag == BASE_PART {
            config.recovery_limits().max_bytes
        } else if index == 0 {
            let (_, _, frame) = super::extension::frame_header(slice)?;
            config.recovery_limits().max_bytes + usize_to_u64(crate::config::EXTENSION_HEAD) + frame
        } else {
            config.max_extension_bytes()
        };
        if part_count(total, limit)? != parts || index >= parts || usize_to_u64(len) != expected {
            return Err(Error::corrupt(
                "replica transfer",
                0,
                "part disagrees with its stream",
            ));
        }
        Ok(Self {
            tag,
            point,
            previous,
            sha256,
            total,
            index,
            parts,
            slice,
        })
    }

    fn header(&self) -> Vec<u8> {
        let mut out = LeWriter::with_capacity(STAGED_HEADER);
        out.u8(self.tag)
            .bytes(&self.sha256)
            .u64(self.total)
            .u32(self.parts);
        out.finish()
    }
}

fn staging_name(point: ReplicaPoint) -> String {
    format!("{STAGING_DIR}/{}.stream", crate::blob::hex(&point.digest))
}

impl ReplicaStore {
    /// How many leading parts of the stream for `point` are staged, so a
    /// sender can resume with [`super::ExportCursor::resume_part`].
    pub fn staged_parts(&self, point: ReplicaPoint) -> Result<u32, Error> {
        let name = staging_name(point);
        let Some(len) = self.media.stat(&name)? else {
            return Ok(0);
        };
        // A header torn by a crash holds no part.
        if len < usize_to_u64(STAGED_HEADER) {
            return Ok(0);
        }
        let header = self.media.read_range(&name, 0, STAGED_HEADER)?;
        let mut input = LeReader::new("replica staging", &header);
        let (_, _, total, parts) = (
            input.u8()?,
            input.array::<32>()?,
            input.u64()?,
            input.u32()?,
        );
        held(len, total, parts)
    }

    /// The offer this replica holds a prefix of: a part of it arrived
    /// since this replica opened, and no install, import or role change
    /// has superseded it since.
    pub fn staged(&self) -> Result<Option<ReplicaResume>, Error> {
        let Some(mut offer) = self.staging.clone().filter(|_| self.reseed().is_none()) else {
            return Ok(None);
        };
        if let Some(held) = offer.held {
            let parts = self.staged_parts(offer.point)?;
            offer.held = Some(HeldParts { parts, ..held });
        }
        if let Some(need) = &mut offer.need {
            let start = worth_id::u32_to_usize(need.offset);
            need.bits = need
                .bits
                .get(start..)
                .ok_or(Error::OutsideCoverage)?
                .iter()
                .take(super::resume::NEED_WINDOW)
                .copied()
                .collect();
        }
        Ok(Some(offer))
    }

    /// Stages `part` and returns the whole verified stream once its last
    /// part is in. An earlier part arriving again changes nothing; a part
    /// past the staged prefix is refused so the sender resumes in order.
    /// Only a part that lands moves the offer [`Self::staged`] reports,
    /// with the token it arrived with.
    pub(super) fn stage(
        &mut self,
        part: &Part<'_>,
        token: [u8; 32],
    ) -> Result<Option<Staged>, Error> {
        let media = self.media.as_ref();
        let name = staging_name(part.point);
        let header = part.header();
        let mut staged = 0;
        let mut len = 0;
        if let Some(found_len) = media.stat(&name)?
            && found_len >= usize_to_u64(STAGED_HEADER)
            && media.read_range(&name, 0, STAGED_HEADER)? == header
        {
            staged = held(found_len, part.total, part.parts)?;
            len = found_len;
        }
        if part.index < staged {
            return Ok(None);
        }
        if part.index > staged {
            return Err(Error::OutsideCoverage);
        }
        if staged == 0 {
            // The sweep drops whatever prefix was held before.
            self.staging = None;
            self.sweep_staging()?;
            media.append(&name, &header)?;
        } else {
            // Cut a part torn by an interrupted append before the next lands.
            let whole = u64::from(staged).saturating_mul(usize_to_u64(REPLICA_PART_BYTES));
            let end = usize_to_u64(STAGED_HEADER).saturating_add(whole);
            if len != end {
                media.truncate(&name, end)?;
            }
        }
        media.append(&name, part.slice)?;
        if part.index.checked_add(1) != Some(part.parts) {
            self.staging = Some(ReplicaResume {
                point: part.point,
                token,
                held: Some(HeldParts {
                    parts: 0,
                    base: part.tag == BASE_PART,
                }),
                need: None,
            });
            return Ok(None);
        }
        self.staging = None;
        let stream = Staged::new(
            self.media.clone(),
            name,
            usize_to_u64(STAGED_HEADER),
            part.total,
        );
        if stream.sha256()? != part.sha256 {
            return Err(Error::ArchiveDiverged);
        }
        Ok(Some(stream))
    }

    /// Drops every staged stream and scratch namespace; a reopen calls it
    /// so an interrupted transfer restarts from its first part.
    pub(super) fn sweep_staging(&self) -> Result<(), Error> {
        crate::media::sweep(self.media.as_ref(), STAGING_DIR)
    }
}

/// The whole parts a staged file of `len` bytes holds; a torn last append
/// counts as missing.
fn held(len: u64, total: u64, parts: u32) -> Result<u32, Error> {
    let Some(body) = len.checked_sub(usize_to_u64(STAGED_HEADER)) else {
        return Ok(0);
    };
    if body >= total {
        // Only a reopen before its removal can find a whole stream; resend
        // its last part so the receiver verifies and installs it.
        return Ok(parts.saturating_sub(1));
    }
    u32::try_from(body / usize_to_u64(REPLICA_PART_BYTES)).map_err(|_| Error::Exhausted)
}
