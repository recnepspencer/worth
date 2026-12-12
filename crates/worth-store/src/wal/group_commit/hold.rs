use super::{RecordPayload, Segment, WalLog};
use crate::{BlobId, BlobPin, Error, PinnedBlobs};
use std::collections::BTreeMap;
use worth_id::usize_to_u64;

const HEADER: u64 = 40;
const MAINTENANCE: u64 = 4096;

/// Project the exact segment rolls at assignment time, including cohorts
/// still owned by a leader. A seal rolls only with an empty, written tail.
pub(super) struct Hold {
    cap: u64,
    bytes: u64,
    segments: BTreeMap<u64, u64>,
    blobs: BTreeMap<BlobId, (u64, u64, BlobPin)>,
    by_lsn: BTreeMap<u64, Vec<BlobId>>,
}

struct Projection<P> {
    total: u64,
    rolls: Vec<(u64, u64)>,
    touched: BTreeMap<BlobId, (u64, u64, P)>,
}

impl Hold {
    pub(super) fn reserve(
        &mut self,
        first: u64,
        records: &[RecordPayload<'_>],
        limit: u64,
        charges: Vec<PinnedBlobs>,
        maintenance: bool,
    ) -> Result<(), Error> {
        let Projection {
            total,
            rolls,
            touched,
        } = self.project(first, records, limit, charges, maintenance)?;
        self.segments.extend(rolls);
        self.bytes = total;
        for (id, (lsn, length, pin)) in touched {
            self.blobs.insert(id, (lsn, length, pin));
            self.by_lsn.entry(lsn).or_default().push(id);
        }
        Ok(())
    }

    // Admission can price the exact batch before reserving an epoch or
    // staging producer bytes. Assignment repeats it with the actual pins.
    fn project<P>(
        &self,
        first: u64,
        records: &[RecordPayload<'_>],
        limit: u64,
        charges: impl IntoIterator<Item = BTreeMap<BlobId, (u64, P)>>,
        maintenance: bool,
    ) -> Result<Projection<P>, Error> {
        let (mut index, mut len) = self
            .segments
            .last_key_value()
            .map(|(&i, &n)| (i, n))
            .ok_or(Error::ArchiveState)?;
        let mut total = self.bytes;
        let mut rolls = Vec::new();
        for record in records {
            let size = usize_to_u64(record.frame_len());
            if len > HEADER && len.saturating_add(size) > limit {
                rolls.push((index, len));
                index = index.checked_add(1).ok_or(Error::Exhausted)?;
                len = HEADER;
                total = total.checked_add(HEADER).ok_or(Error::Exhausted)?;
            }
            total = total.checked_add(size).ok_or(Error::Exhausted)?;
            len = len.checked_add(size).ok_or(Error::Exhausted)?;
        }
        let mut touched = BTreeMap::new();
        for (lsn, row) in (first..).zip(charges) {
            for (id, (length, pin)) in row {
                let prior = touched
                    .insert(id, (lsn, length, pin))
                    .map(|(_, len, _)| len)
                    .or_else(|| self.blobs.get(&id).map(|(_, len, _)| *len));
                if let Some(old) = prior {
                    if old != length {
                        return Err(Error::ArchiveDiverged);
                    }
                } else {
                    total = total.checked_add(length).ok_or(Error::Exhausted)?;
                }
            }
        }
        // Incarnations and closing discards keep the drain path reachable
        // even after repeated crashes consume the reserve. Charge them in
        // full so ordinary appends stay blocked until turnover.
        if !maintenance && total > self.cap.saturating_sub(MAINTENANCE) {
            return Err(Error::ArchivePressure);
        }
        rolls.push((index, len));
        Ok(Projection {
            total,
            rolls,
            touched,
        })
    }

    pub(super) fn roll(&mut self, index: u64) {
        self.segments.insert(index, HEADER);
        self.bytes += HEADER;
    }

    pub(super) fn retire(&mut self, segments: &[Segment]) {
        for seg in segments {
            self.bytes -= self.segments.remove(&seg.index).unwrap_or_default();
        }
    }
}

impl WalLog {
    pub(crate) fn check_cap(&self, cap: u64) -> Result<(), Error> {
        if cap < MAINTENANCE + HEADER + usize_to_u64(crate::kernel::FRAME_HEADER_BYTES) {
            return Err(Error::ArchivePressure);
        }
        Ok(())
    }

    pub(crate) fn check_hold(
        &self,
        records: &[&[u8]],
        charges: &[crate::BlobCharges],
    ) -> Result<(), Error> {
        let state = self.lock();
        if let Some(hold) = &state.hold {
            let records = records
                .iter()
                .map(|r| RecordPayload::new(r))
                .collect::<Result<Vec<_>, _>>()?;
            let rows = charges
                .iter()
                .map(|row| row.iter().map(|(&id, &len)| (id, (len, ()))).collect());
            hold.project(state.next_lsn, &records, self.segment_bytes, rows, false)?;
        }
        Ok(())
    }

    pub(crate) fn begin_hold(&self, cut: u64, cap: u64) -> Result<(), Error> {
        self.check_cap(cap)?;
        self.seal()?;
        let mut s = self.lock();
        if s.hold.is_some()
            || !s.loans.is_empty()
            || s.next_lsn - 1 != cut
            || s.active_len != HEADER
        {
            return Err(Error::ArchiveState);
        }
        s.hold = Some(Hold {
            cap,
            bytes: HEADER,
            segments: BTreeMap::from([(s.active.index, HEADER)]),
            blobs: BTreeMap::new(),
            by_lsn: BTreeMap::new(),
        });
        Ok(())
    }

    pub(crate) fn resume_hold(&self, cap: u64) -> Result<(), Error> {
        let mut s = self.lock();
        let mut segments = BTreeMap::new();
        let mut bytes = s.active_len;
        for seg in &s.sealed {
            let size = self
                .media
                .stat(&seg.name())?
                .ok_or(Error::ArchiveDiverged)?;
            segments.insert(seg.index, size);
            bytes = bytes.checked_add(size).ok_or(Error::Exhausted)?;
        }
        segments.insert(s.active.index, s.active_len);
        s.hold = Some(Hold {
            cap,
            bytes,
            segments,
            blobs: BTreeMap::new(),
            by_lsn: BTreeMap::new(),
        });
        Ok(())
    }

    pub(crate) fn restore_charges(&self, lsn: u64, charges: PinnedBlobs) -> Result<(), Error> {
        let mut s = self.lock();
        let hold = s.hold.as_mut().ok_or(Error::ArchiveState)?;
        for (id, (len, pin)) in charges {
            if hold.blobs.insert(id, (lsn, len, pin)).is_none() {
                hold.bytes = hold.bytes.checked_add(len).ok_or(Error::Exhausted)?;
            }
            hold.by_lsn.entry(lsn).or_default().push(id);
        }
        Ok(())
    }

    pub(crate) fn acknowledged(&self, through: u64) {
        if let Some(hold) = &mut self.lock().hold {
            while hold
                .by_lsn
                .first_key_value()
                .is_some_and(|(&lsn, _)| lsn <= through)
            {
                if let Some((lsn, ids)) = hold.by_lsn.pop_first() {
                    for id in ids {
                        if let Some((last, len, _)) = hold.blobs.get(&id)
                            && *last == lsn
                        {
                            hold.bytes -= len;
                            hold.blobs.remove(&id);
                        }
                    }
                }
            }
        }
    }
    pub(crate) fn held(&self) -> Option<u64> {
        self.lock().hold.as_ref().map(|h| h.bytes)
    }
    pub(crate) fn end_hold(&self) {
        self.lock().hold = None;
    }
}
