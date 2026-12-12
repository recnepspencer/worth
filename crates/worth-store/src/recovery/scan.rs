//! Reading the WAL back after a crash.
//!
//! Sealed segments were fully synced before the next one was created, so
//! only the last segment may end in a torn frame (or, if the crash came
//! while it was being created, a torn header). Anything wrong earlier in the
//! chain is corruption of records once reported durable, and is refused.

use worth_id::usize_to_u64;

use crate::manifest::Manifest;
use crate::media::read_all;
use crate::recovery::RecoveredRecord;
use crate::wal::{
    chain_ascends, decode_frames, decode_segment_header, frame_epoch_beyond, parse_segment,
    segment_header_torn, segment_name, Segment, SEGMENT_HEADER_BYTES, WAL_DIR,
};
use crate::{Error, Media};

/// What recovery must do to the end of the log before it can be appended to.
pub(crate) enum TailRepair {
    /// The last segment (`segment`) ends at its last valid frame.
    Clean { segment: Segment },
    /// Cut the last segment back to its last valid frame.
    Truncate {
        segment: Segment,
        valid_end: u64,
        len: u64,
    },
    /// The last segment's header is torn: replace it with a fresh one.
    Recreate { index: u64 },
    /// No segment exists yet: create the first.
    Create { index: u64 },
}

/// The valid prefix of the WAL.
pub(crate) struct WalScan {
    pub(crate) history: crate::wal::History,
    pub(crate) ends: std::collections::VecDeque<u64>,
    pub(crate) chain: Vec<Segment>,
    pub(crate) last_lsn: u64,
    /// Bytes of the last segment's valid prefix.
    pub(crate) active_len: u64,
    pub(crate) records: Vec<RecoveredRecord>,
    pub(crate) repair: TailRepair,
    /// Segments a published checkpoint retired whose removal was cut short.
    pub(crate) stale: Vec<u64>,
    pub(crate) frames_scanned: usize,
    pub(crate) scan_steps: usize,
}

/// Scans every segment the manifest still needs.
pub(crate) fn scan(media: &dyn Media, manifest: &Manifest) -> Result<WalScan, Error> {
    scan_to(media, manifest, None)
}

pub(crate) fn scan_to(
    media: &dyn Media,
    manifest: &Manifest,
    through: Option<u64>,
) -> Result<WalScan, Error> {
    // A seeded store must have room for its first WAL position. Reject
    // exhaustion before the epoch reservation or segment creation.
    if manifest.checkpoint_lsn == u64::MAX {
        return Err(Error::Exhausted);
    }
    let mut indexes: Vec<u64> = media
        .list(WAL_DIR)?
        .iter()
        .filter_map(|file| parse_segment(file))
        .collect();
    indexes.sort_unstable();
    let (stale, kept): (Vec<u64>, Vec<u64>) = indexes
        .into_iter()
        .partition(|&index| index < manifest.wal_first_segment);
    let writer = manifest.voter.is_none() && manifest.replica.is_none();
    let mut scan = WalScan {
        history: if writer {
            crate::wal::History::writer(manifest.wal_floor)
        } else {
            Default::default()
        },
        ends: Default::default(),
        chain: Vec::with_capacity(kept.len()),
        last_lsn: manifest.checkpoint_lsn,
        active_len: usize_to_u64(SEGMENT_HEADER_BYTES),
        records: Vec::new(),
        repair: TailRepair::Create {
            index: manifest.wal_first_segment,
        },
        stale,
        frames_scanned: 0,
        scan_steps: 0,
    };
    let mut epoch_floor = manifest.wal_floor.epoch;
    let trim = manifest
        .voter
        .as_ref()
        .and_then(|v| v.pending_trim)
        .map(|p| p.lsn)
        .or(through);
    for (position, &index) in kept.iter().enumerate() {
        if trim.is_some_and(|lsn| scan.last_lsn >= lsn) {
            scan.stale.push(index);
            continue;
        }
        let last = position + 1 == kept.len();
        let name = segment_name(index);
        if Some(index)
            != manifest
                .wal_first_segment
                .checked_add(usize_to_u64(position))
        {
            return Err(Error::corrupt(&name, 0, "the WAL segment chain has a gap"));
        }
        let bytes = read_all(media, &name)?;
        let first_lsn = match decode_segment_header(&name, &bytes, manifest.home) {
            Ok(first_lsn) => first_lsn,
            Err(Error::Corrupt { .. }) if last && segment_header_torn(&bytes) => {
                scan.repair = TailRepair::Recreate { index };
                break;
            }
            Err(error) => return Err(error),
        };
        let expected = scan
            .chain
            .last()
            .map_or(manifest.checkpoint_lsn + 1, |_| scan.last_lsn + 1);
        let continues = if scan.chain.is_empty() {
            first_lsn <= expected && (!writer || first_lsn - 1 == manifest.wal_floor.lsn)
        } else {
            first_lsn == expected
        };
        if !continues {
            return Err(Error::corrupt(
                &name,
                0,
                "the segment does not continue the WAL",
            ));
        }
        let segment = Segment { index, first_lsn };
        scan.chain.push(segment);
        let mut decoded = decode_frames(
            &bytes,
            first_lsn,
            epoch_floor,
            manifest.epoch,
            manifest.voter.is_some(),
        )?;
        if let Some(lsn) = trim {
            let keep = usize::try_from((lsn + 1).saturating_sub(first_lsn))
                .map_err(|_| Error::Exhausted)?;
            if keep < decoded.frames.len() {
                decoded.frames.truncate(keep);
                decoded.valid_end = SEGMENT_HEADER_BYTES
                    + decoded
                        .frames
                        .iter()
                        .map(|f| crate::kernel::FRAME_HEADER_BYTES + f.payload.len())
                        .sum::<usize>();
            }
        }
        if frame_epoch_beyond(&bytes, decoded.valid_end, manifest.epoch) {
            return Err(Error::corrupt(
                &name,
                usize_to_u64(decoded.valid_end),
                "a frame names an epoch no recovery reserved",
            ));
        }
        if decoded.valid_end < bytes.len() && !last && trim.is_none() {
            return Err(Error::corrupt(
                &name,
                usize_to_u64(decoded.valid_end),
                "a sealed segment holds an invalid frame",
            ));
        }
        scan.frames_scanned += decoded.frames.len();
        scan.scan_steps += decoded.scan_steps;
        scan.last_lsn = first_lsn
            .checked_add(usize_to_u64(decoded.frames.len()))
            .ok_or(Error::Exhausted)?
            - 1;
        scan.active_len = usize_to_u64(decoded.valid_end);
        let mut end = usize_to_u64(SEGMENT_HEADER_BYTES);
        for frame in decoded.frames {
            end += usize_to_u64(crate::kernel::FRAME_HEADER_BYTES + frame.payload.len());
            scan.ends.push_back(end);
            epoch_floor = frame.epoch;
            scan.history
                .push(manifest.home, frame.lsn, frame.epoch, frame.payload);
            if frame.lsn > manifest.checkpoint_lsn {
                scan.records.push(frame.into());
            }
        }
        scan.repair = if decoded.valid_end < bytes.len() {
            TailRepair::Truncate {
                segment,
                valid_end: usize_to_u64(decoded.valid_end),
                len: usize_to_u64(bytes.len()),
            }
        } else {
            TailRepair::Clean { segment }
        };
    }
    if writer && scan.chain.is_empty() && manifest.wal_floor.lsn != scan.last_lsn {
        return Err(Error::corrupt(WAL_DIR, 0, "missing retained prefix"));
    }
    if !chain_ascends(&scan.chain) {
        return Err(Error::corrupt(WAL_DIR, 0, "WAL segments do not ascend"));
    }
    if scan.last_lsn
        < manifest
            .checkpoint_lsn
            .max(manifest.recovery_cut)
            .max(manifest.durable_through)
    {
        return Err(Error::corrupt(
            WAL_DIR,
            0,
            "the readable WAL ends before the manifest requires",
        ));
    }
    Ok(scan)
}
