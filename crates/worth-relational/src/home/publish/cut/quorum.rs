//! Exactly one private cut at a time. While the writer and branch lanes
//! are yielded, competing mutations wait outside both before deciding.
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
        // Every drive turn, send/probe settlement and lease renewal uses
        // this same door. Refresh before any time-dependent decision.
        let _slot = lanes.outside(|| self.proposal_slot())?;
        self.publish_locked(pass, lanes, observations, deadline, wakes, prepare)
    }

    pub(in crate::home) fn ensure_clock(&self) -> Result<(), Error> {
        if self.is_voter() && self.clock_expired()? {
            drop(self.proposal_slot()?);
        }
        Ok(())
    }

    fn proposal_slot(&self) -> Result<std::sync::MutexGuard<'_, ()>, Error> {
        let leader = self.leader()?;
        let slot = leader.slot.lock().map_err(|_| Error::Poisoned)?;
        leader.check()?;
        // A preceding publisher may already have reserved the next window.
        if self.clock_expired()? {
            let pass = crate::lifecycle::admit::<crate::lifecycle::OpenOp>(&self.shared.admission)?;
            let lanes = LaneSet::none();
            self.publish_locked(
                &pass,
                &lanes,
                &Observations::default(),
                None,
                &mut PostureWakes::default(),
                |base| {
                    self.prepare(base, &lanes, &mut |_| {
                        Ok::<_, Error>(Some((
                            crate::commit::RootDelta::Home {
                                writes: vec![],
                                effects: vec![],
                            },
                            None,
                        )))
                    })
                },
            )?
            .into_result()?;
        }
        Ok(slot)
    }
    fn publish_locked<Op: GatedOp, E: From<Error>>(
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
