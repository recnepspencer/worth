use super::{
    Need, Segment, TailBatch, UnflushedWalTail, WalLog, WalState, WalTip, SEGMENT_HEADER_BYTES,
};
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
            history: tip.history,
            hold: None,
            shipping: false,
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
    // change the segment but never the offset of a settled frame.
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
    pub(crate) segments: Vec<Segment>,
    pub(crate) first: u64,
    pub(crate) starts_at: u64,
    pub(crate) ends: Vec<u64>,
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

    /// Only the replica receiver owns this log. Preserve the source frame
    /// verbatim, including its epoch. The ordinary cohort owns sync and rolls.
    pub(crate) fn import(&self, first: u64, frames: &[&[u8]]) -> Result<(), Error> {
        let mut state = self.lock();
        self.health.check()?;
        if state.next_lsn != first || frames.is_empty() {
            return Err(Error::ArchiveDiverged);
        }
        state.next_lsn = first
            .checked_add(usize_to_u64(frames.len()))
            .ok_or(Error::Exhausted)?;
        for (lsn, bytes) in (first..).zip(frames) {
            state.tail.push(lsn, |out| out.extend_from_slice(bytes));
        }
        let last = state.next_lsn - 1;
        drop(state);
        self.drive(last, super::Need::Durable)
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
    pub(crate) fn shipping(&self) {
        self.lock().shipping = true;
    }

    /// The segments a checkpoint through `cutoff` retires, and the index of
    /// the first segment it keeps.
    pub(crate) fn retirement(&self, cutoff: u64) -> (Vec<Segment>, u64) {
        let state = self.lock();
        let count = retirable(&state.sealed, state.active, cutoff);
        // Keep at most four whole segments and 8 MiB behind recovery.
        // No obligation follows the peer. An archive's charged hold wins.
        let mut count = count;
        if state.shipping && state.hold.is_none() {
            let mut budget = 8u64 << 20;
            for _ in 0..4 {
                if count == 0 {
                    break;
                }
                let next = state.sealed.get(count).unwrap_or(&state.active);
                let Some(end) = next
                    .first_lsn
                    .checked_sub(state.first_lsn() + 1)
                    .and_then(|n| usize::try_from(n).ok())
                    .and_then(|i| state.ends.get(i))
                else {
                    break;
                };
                let Some(rest) = budget.checked_sub(*end) else {
                    break;
                };
                budget = rest;
                count -= 1;
            }
        }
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
        state.history.retire(count);
    }
}
