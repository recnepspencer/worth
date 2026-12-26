use super::{
    Need, Segment, TailBatch, UnflushedWalTail, ValidatedRecord, WalLog, WalState, WalTip,
    SEGMENT_HEADER_BYTES,
};
use crate::wal::frame::decode_segment_header;
use crate::wal::segments::retirable;
use crate::Error;
use worth_id::usize_to_u64;

impl WalLog {
    /// Exclusive voter only, after a durable trim or snapshot switch.
    /// All loans have ended and retention is rebuilt from the new prefix.
    pub(crate) fn reset_tip(&mut self, tip: WalTip) {
        self.state = std::sync::Mutex::new(WalState::from_tip(tip));
    }
}

impl WalState {
    pub(super) fn from_tip(tip: WalTip) -> Self {
        let mut ends = tip.ends;
        ends.reserve(256usize.saturating_sub(ends.len()));
        Self {
            ends,
            hold: None,
            loans: Default::default(),
            next_lsn: tip.last_lsn + 1,
            tail: UnflushedWalTail::default(),
            written: tip.last_lsn,
            ordered: tip.last_lsn,
            durable: tip.last_lsn,
            leader: false,
            demand: Need::Written,
            sealed: tip.sealed,
            active: tip.active,
            active_len: tip.active_len,
        }
    }
    // Indexed only after the actual leader round. A following seal may
    // change the segment but never the offset of a settled frame. Each
    // entry is one LSN's wire length: every frame of a chunked record.
    pub(super) fn index_batch(&mut self, batch: &TailBatch, rolls: &[Segment]) {
        let mut rolls = rolls.iter().peekable();
        let mut end = self.active_len;
        for &(lsn, len) in &batch.frames {
            if rolls.next_if(|s| s.first_lsn == lsn).is_some() {
                end = usize_to_u64(SEGMENT_HEADER_BYTES);
            }
            end += usize_to_u64(len);
            self.ends.push_back(end);
        }
    }

    fn first_lsn(&self) -> u64 {
        self.sealed.first().unwrap_or(&self.active).first_lsn
    }
}

/// An immutable selection. The lowest borrowed generation fences prefix
/// retirement, including every later segment in this loan.
pub struct WalLoan<'a> {
    log: &'a WalLog,
    segments: Vec<Segment>,
    first: u64,
    starts_at: u64,
    ends: Vec<u64>,
}

impl WalLoan<'_> {
    /// The one reader of lent frames: each frame's LSN and exact bytes, in
    /// order, after checking that each segment it enters belongs to this
    /// home and starts where the loan says. Callers decode each frame.
    pub(crate) fn read_frames(&self) -> Result<Vec<(u64, Vec<u8>)>, Error> {
        let media = self.log.media.as_ref();
        let mut frames = Vec::with_capacity(self.ends.len());
        let mut segments = self.segments.iter().peekable();
        let mut offset = self.starts_at;
        let mut current = None;
        for (lsn, &end) in (self.first..).zip(&self.ends) {
            if let Some(segment) = segments.next_if(|seg| seg.first_lsn <= lsn) {
                let name = segment.name();
                let header = media.read_range(&name, 0, SEGMENT_HEADER_BYTES)?;
                if decode_segment_header(&name, &header, self.log.home)? != segment.first_lsn
                    || !header.ends_with(&[0; 4])
                {
                    return Err(Error::ArchiveDiverged);
                }
                if lsn == segment.first_lsn {
                    offset = usize_to_u64(SEGMENT_HEADER_BYTES);
                }
                current = Some(name);
            }
            let name = current.as_ref().ok_or(Error::ArchiveDiverged)?;
            let len = usize::try_from(end.checked_sub(offset).ok_or(Error::ArchiveDiverged)?)
                .map_err(|_| Error::Exhausted)?;
            frames.push((lsn, media.read_range(name, offset, len)?));
            offset = end;
        }
        Ok(frames)
    }
}

impl Drop for WalLoan<'_> {
    fn drop(&mut self) {
        let mut state = self.log.lock();
        if let Some(segment) = self.segments.first()
            && let Some(count) = state.loans.get_mut(&segment.index)
        {
            *count -= 1;
            if *count == 0 {
                state.loans.remove(&segment.index);
            }
        }
    }
}

impl WalLog {
    pub(crate) fn after_active(&self) -> Result<u64, Error> {
        self.lock()
            .active
            .index
            .checked_add(1)
            .ok_or(Error::Exhausted)
    }

    /// Only the replica receiver owns this log, so nothing else can take
    /// `lsn` between the check and the reservation. An imported payload keeps
    /// its source epoch and re-encodes to the source's exact frame.
    pub(crate) fn import(&self, lsn: u64, record: ValidatedRecord<'_>) -> Result<(), Error> {
        if self.last_lsn().checked_add(1) != Some(lsn) {
            return Err(Error::ArchiveDiverged);
        }
        let (reserved, _) =
            self.reserve(&mut [record], Vec::new(), crate::AdmissionClass::Normal)?;
        self.drive(reserved, Need::Durable)
    }

    pub(crate) fn loan(&self, after: u64, through: u64) -> Result<WalLoan<'_>, Error> {
        let mut s = self.lock();
        self.health.check()?;
        if after >= through || through > s.durable {
            return Err(Error::OutsideCoverage);
        }
        let first = after + 1;
        let start = if first >= s.active.first_lsn {
            s.sealed.len()
        } else {
            s.sealed
                .partition_point(|seg| seg.first_lsn <= first)
                .saturating_sub(1)
        };
        let segments: Vec<_> = s
            .sealed
            .iter()
            .skip(start)
            .chain([&s.active])
            .take_while(|seg| seg.first_lsn <= through)
            .copied()
            .collect();
        let segment = segments
            .first()
            .filter(|seg| seg.first_lsn <= first)
            .ok_or(Error::OutsideCoverage)?;
        let index = |lsn: u64| usize::try_from(lsn - s.first_lsn()).map_err(|_| Error::Exhausted);
        let start = index(first)?;
        let starts_at = if first == segment.first_lsn {
            usize_to_u64(SEGMENT_HEADER_BYTES)
        } else {
            *s.ends.get(start - 1).ok_or(Error::ArchiveDiverged)?
        };
        let last = index(through)?;
        if last >= s.ends.len() {
            return Err(Error::ArchiveDiverged);
        }
        let ends = s.ends.range(start..=last).copied().collect();
        *s.loans.entry(segment.index).or_default() += 1;
        Ok(WalLoan {
            log: self,
            segments,
            first,
            starts_at,
            ends,
        })
    }
    /// The segments a checkpoint through `cutoff` retires, and the index of
    /// the first segment it keeps.
    pub(crate) fn retirement(&self, cutoff: u64) -> (Vec<Segment>, u64) {
        let state = self.lock();
        let count = retirable(&state.sealed, state.active, cutoff);
        let count = state.loans.first_key_value().map_or(count, |(&index, _)| {
            count.min(state.sealed.partition_point(|s| s.index < index))
        });
        let retired = state.sealed.iter().take(count).copied().collect();
        // The verified count never includes the active segment, which is
        // the first kept once every sealed segment retires.
        let first_kept = state.sealed.get(count).unwrap_or(&state.active).index;
        (retired, first_kept)
    }

    /// Forgets segments a published checkpoint retired.
    pub(crate) fn forget(&self, retired: &[Segment]) {
        let mut state = self.lock();
        if let Some(hold) = &mut state.hold {
            hold.retire(retired);
        }
        let before = state.first_lsn();
        state.sealed.drain(..retired.len());
        let count = usize::try_from(state.first_lsn() - before).unwrap_or(state.ends.len());
        state.ends.drain(..count);
    }
}
