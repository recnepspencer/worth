//! Exactly one private cut at a time. While the writer and branch lanes
//! are yielded, competing mutations must refuse before deciding.
use super::{
    Arc, CommitOutcome, Cut, DbRoot, Decided, Error, GatePass, GatedOp, Home, LaneSet,
    Observations, Ordering, PostureWakes, Publishing, Timestamp,
};
use worth_store::{LogCoord, QuorumCommitted};

fn consume(
    witness: QuorumCommitted,
    previous: LogCoord,
    at: crate::commit::LogPosition,
    current: LogCoord,
) -> Result<(), Error> {
    let point = witness.point();
    if point != current
        || previous.lsn.checked_add(1) != Some(point.lsn)
        || point.lsn != at.lsn
        || point.term != u64::from(at.stamp.epoch().get())
    {
        return Err(Error::HomeClosed);
    }
    Ok(())
}
impl Home {
    pub(in crate::home::publish) fn publish_voter<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        observations: &Observations,
        deadline: Option<Timestamp>,
        wakes: &mut PostureWakes,
        prepare: impl FnOnce(&Arc<DbRoot>) -> Decided<E>,
    ) -> Result<CommitOutcome, E> {
        let writer = self.enter_writer(pass)?;
        let leader = self.leader()?;
        let _slot = leader.slot.try_lock().map_err(|_| Error::HomeClosed)?;
        let previous = leader.point()?;
        if previous.lsn != self.shared.synced.load(Ordering::Acquire) {
            return Err(Error::HomeClosed.into());
        }
        let base = writer.root.clone();
        let mut cut = Cut::new(self, &base, false);
        cut.last = previous.lsn;
        let receipt = match cut.stage_receipt(self, prepare(&base), observations, deadline)? {
            Ok(receipt) => receipt,
            Err(error) => return Ok(CommitOutcome::ProvenNoEffect(error)),
        };
        let Some(mut step) = cut.steps.pop() else {
            // No delta, hence no assigned position or durability claim.
            return Ok(CommitOutcome::Committed(receipt));
        };
        let objects: Vec<_> = cut
            .charges
            .as_ref()
            .and_then(|v| v.first())
            .ok_or(Error::Poisoned)?
            .keys()
            .copied()
            .collect();
        let ceiling = self.reservation()?;
        pass.recheck(&self.shared.admission)?;
        drop(writer);
        let mut publishing = Publishing(Some(self));
        let result = lanes.outside(|| leader.append(previous, ceiling, &step.bytes, &objects));
        let witness = match result {
            Ok(w) => w,
            Err(e) => {
                publishing.0 = None;
                return Ok(CommitOutcome::append_failure(e));
            }
        };
        let apply = || -> Result<(), Error> {
            let mut writer = self.enter_writer(pass)?;
            consume(witness, previous, step.at, leader.point()?)?;
            if !Arc::ptr_eq(&writer.root, &base) {
                return Err(Error::Poisoned);
            }
            step.showing.ready = true;
            writer.root = cut.root;

            self.show(&mut writer, wakes, |shown, roots| {
                shown.admit(roots, step.staged, step.at, step.showing)
            })?;
            self.shared.synced.store(cut.last, Ordering::Release);
            self.shared.shown.notify_all();
            drop(writer);
            if cut.reconcile {
                self.reconciliation_moved(wakes)
            }
            Ok(())
        };
        let result = apply();
        publishing.0 = None;
        if let Err(error) = result {
            let _resigned = leader.resign();
            return Ok(CommitOutcome::Indeterminate(self.poisoned_by(error)));
        }
        Ok(CommitOutcome::Committed(receipt))
    }
}
