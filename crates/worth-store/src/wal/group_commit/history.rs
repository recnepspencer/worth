//! One point before the first retained frame, then one per frame.
//! Only standalone writers issue these. Voters have their own LogCoord,
//! and followers recover from their certified import manifest.
use super::WalLog;
use crate::{Error, ReplicaPoint};
use std::collections::VecDeque;
use worth_id::{AuditStream, CommitSeq, HomeId, RecoveryEpoch, Stamp};

#[derive(Default)]
pub(crate) struct History {
    points: VecDeque<ReplicaPoint>,
}

impl ReplicaPoint {
    // The WAL predates enrollment and can span releases. The authenticated
    // channel binds the deployment, lineage, release and destination.
    fn stream(home: HomeId) -> AuditStream {
        AuditStream::new(home, [0; 32], [0; 32])
    }

    pub(crate) fn successor(self, home: HomeId, stamp: Stamp, bytes: &[u8]) -> Self {
        Self {
            lsn: stamp.seq().get(),
            epoch: stamp.epoch().get(),
            digest: Self::stream(home).link(self.digest, stamp, 1, bytes),
        }
    }
}

impl History {
    pub(crate) fn writer(floor: ReplicaPoint) -> Self {
        let mut points = VecDeque::with_capacity(257);
        points.push_back(floor);
        Self { points }
    }

    pub(crate) fn push(&mut self, home: HomeId, lsn: u64, epoch: u32, bytes: &[u8]) {
        if let Some(last) = self.points.back() {
            let stamp = Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(lsn));
            self.points.push_back(last.successor(home, stamp, bytes));
        }
    }

    fn at(&self, lsn: u64) -> Result<ReplicaPoint, Error> {
        let floor = self.points.front().ok_or(Error::ReplicaRole)?;
        let offset = lsn.checked_sub(floor.lsn).ok_or(Error::OutsideCoverage)?;
        self.points
            .get(usize::try_from(offset).map_err(|_| Error::Exhausted)?)
            .copied()
            .ok_or(Error::ArchiveDiverged)
    }

    pub(super) fn retire(&mut self, count: usize) {
        if !self.points.is_empty() {
            self.points.drain(..count);
        }
    }
}

impl WalLog {
    pub(crate) fn seed_history(&mut self, floor: ReplicaPoint) {
        self.lock().history = History::writer(floor);
    }

    pub(crate) fn point(&self, lsn: u64) -> Result<ReplicaPoint, Error> {
        let state = self.lock();
        self.health.check()?;
        if lsn > state.durable {
            return Err(Error::ArchiveDiverged);
        }
        state.history.at(lsn)
    }

    pub(crate) fn retained_floor(&self, retired: usize) -> Result<ReplicaPoint, Error> {
        let state = self.lock();
        let kept = state.sealed.get(retired).unwrap_or(&state.active);
        state.history.at(kept.first_lsn - 1)
    }
}
