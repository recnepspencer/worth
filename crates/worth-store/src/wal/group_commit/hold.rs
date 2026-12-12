use super::{RecordPayload, Segment, WalLog};
use crate::{BlobId, BlobPin, Error, PinnedBlobs};
use std::collections::BTreeMap;
use worth_id::usize_to_u64;

const HEADER: u64 = 40;
const MAINTENANCE: u64 = 4096;

/// Project the exact segment rolls at assignment time, including cohorts
/// still owned by a leader. A seal rolls only with an empty, written tail.
pub(super) struct Hold {
    capacity: std::sync::Arc<std::sync::Mutex<crate::blob::Capacity>>,
    cap: u64,
    bytes: u64,
    segments: BTreeMap<u64, u64>,
    blobs: BTreeMap<BlobId, (u64, u64, BlobPin)>,
    covered: crate::BlobCharges,
    needs_inventory: bool,
    by_lsn: BTreeMap<u64, Vec<BlobId>>,
}

impl Hold {
    fn refresh(&self) {
        self.capacity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .available(Some(
                self.cap
                    .saturating_sub(MAINTENANCE)
                    .saturating_sub(self.bytes),
            ));
    }
    fn staged(&self) -> u64 {
        self.capacity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .staged()
    }

    pub(super) fn reserve(
        &mut self,
        first: u64,
        records: &[RecordPayload<'_>],
        limit: u64,
        charges: Vec<PinnedBlobs>,
        maintenance: bool,
    ) -> Result<(), Error> {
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
                if self
                    .covered
                    .get(&id)
                    .is_some_and(|previous| *previous != length)
                {
                    return Err(Error::ArchiveDiverged);
                }
                let prior = touched
                    .insert(id, (lsn, length, pin))
                    .map(|(_, len, _)| len)
                    .or_else(|| self.blobs.get(&id).map(|(_, len, _)| *len));
                if let Some(old) = prior {
                    if old != length {
                        return Err(Error::ArchiveDiverged);
                    }
                } else if !self.covered.contains_key(&id) {
                    total = total.checked_add(length).ok_or(Error::Exhausted)?;
                }
            }
        }
        // Incarnations and closing discards keep the drain path reachable
        // even after repeated crashes consume the reserve. Charge them in
        // full so ordinary appends stay blocked until turnover.
        let mut budget = self
            .capacity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !maintenance
            && total.saturating_add(budget.staged()) > self.cap.saturating_sub(MAINTENANCE)
        {
            return Err(Error::ArchivePressure);
        }
        budget.available(Some(
            self.cap.saturating_sub(MAINTENANCE).saturating_sub(total),
        ));
        drop(budget);
        self.segments.extend(rolls);
        self.segments.insert(index, len);
        self.bytes = total;
        for (id, (lsn, length, pin)) in touched {
            self.blobs.insert(id, (lsn, length, pin));
            self.by_lsn.entry(lsn).or_default().push(id);
        }
        Ok(())
    }

    pub(super) fn roll(&mut self, index: u64) {
        self.segments.insert(index, HEADER);
        self.bytes += HEADER;
        self.refresh();
    }

    pub(super) fn retire(&mut self, segments: &[Segment]) {
        for seg in segments {
            self.bytes -= self.segments.remove(&seg.index).unwrap_or_default();
        }
        self.refresh();
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.capacity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .available(None);
    }
}

impl WalLog {
    pub(crate) fn needs_inventory(&self) -> bool {
        self.lock().hold.as_ref().is_some_and(|h| h.needs_inventory)
    }

    // A writer may have referenced an old, already archived object
    // while the new base was flushing. Its pin lives through ack. Reprice
    // those suffix pins against the new inventory in one WAL transition.
    pub(crate) fn replace_coverage(&self, blobs: crate::BlobCharges) {
        if let Some(h) = &mut self.lock().hold {
            for (id, (_, len, _)) in &h.blobs {
                match (h.covered.contains_key(id), blobs.contains_key(id)) {
                    (true, false) => h.bytes += len,
                    (false, true) => h.bytes -= len,
                    _ => (),
                }
            }
            h.covered = blobs;
            h.needs_inventory = false;
            h.refresh();
        }
    }
    pub(crate) fn cover_blobs(&self, blobs: crate::BlobCharges) {
        if let Some(h) = &mut self.lock().hold {
            for (id, len) in blobs {
                if h.covered.insert(id, len).is_none() && h.blobs.contains_key(&id) {
                    h.bytes -= len;
                }
            }
            h.refresh();
        }
    }
    pub(crate) fn uncovered(&self, blobs: &mut crate::BlobCharges) {
        if let Some(h) = &self.lock().hold {
            blobs.retain(|id, len| h.covered.get(id) != Some(len));
        }
    }
    pub(crate) fn track_staging(&self, blobs: &crate::BlobStore) {
        if let Some(hold) = &mut self.lock().hold {
            hold.capacity = blobs.inner.capacity.clone();
            hold.refresh();
        }
    }

    pub(crate) fn begin_hold(&self, cut: u64, cap: u64) -> Result<(), Error> {
        if cap < MAINTENANCE + HEADER + usize_to_u64(crate::kernel::FRAME_HEADER_BYTES) {
            return Err(Error::ArchivePressure);
        }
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
            capacity: Default::default(),
            cap,
            bytes: HEADER,
            segments: BTreeMap::from([(s.active.index, HEADER)]),
            needs_inventory: false,
            blobs: BTreeMap::new(),
            covered: Default::default(),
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
            capacity: Default::default(),
            cap,
            bytes,
            segments,
            needs_inventory: true,
            blobs: BTreeMap::new(),
            covered: Default::default(),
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
        hold.refresh();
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
                            if !hold.covered.contains_key(&id) {
                                hold.bytes -= len;
                            }
                            hold.blobs.remove(&id);
                        }
                    }
                }
            }
            hold.refresh();
        }
    }
    pub(crate) fn exposure(&self, through: u64) -> (u64, u64, u64) {
        let s = self.lock();
        let retired = s.first_lsn().saturating_sub(1);
        let Some(h) = &s.hold else {
            return (0, 0, retired);
        };
        let held = h.bytes.saturating_add(h.staged());
        let mut risk = h.bytes;
        if s.next_lsn.saturating_sub(1) <= through {
            risk = 0;
        } else if through >= s.first_lsn() {
            let mut spans = s.sealed.iter().chain([&s.active]).peekable();
            while let Some(seg) = spans.next() {
                if spans.peek().is_some_and(|next| next.first_lsn <= through) {
                    risk = risk
                        .saturating_sub(h.segments.get(&seg.index).copied().unwrap_or_default());
                } else {
                    if let Ok(i) = usize::try_from(through - s.first_lsn())
                        && let Some(&end) = s.ends.get(i)
                    {
                        risk = risk.saturating_sub(end);
                    }
                    break;
                }
            }
        }
        (held, risk, retired)
    }
    pub(crate) fn held(&self) -> Option<u64> {
        self.lock()
            .hold
            .as_ref()
            .map(|h| h.bytes.saturating_add(h.staged()))
    }
    pub(crate) fn end_hold(&self) {
        self.lock().hold = None;
    }
}
