//! Bind each decision to the snapshot it actually read.
use super::{Basis, Candidate, Cut, DecisionValue, Details, Released};
use crate::Error;
use crate::{
    lanes::LaneSet,
    publish::group::Submission,
    publish::{Decided, Decision},
    CommitOutcome, Home,
};
use std::sync::Arc;
use worth_relational::{CloseOp, GatePass, GatedOp, OpenOp};
use worth_relational::{DbRoot, Validity};

impl Home {
    pub(crate) fn up_to_date<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        root: Arc<DbRoot>,
        target: worth_id::BranchId,
        validity: Validity,
    ) -> Result<super::Receipt, Error> {
        let details = Details {
            unchanged_head: Some((target, root.reference(target)?.head)),
            ..Details::default()
        };
        let mut wakes = Vec::new();
        let mut cut = Cut::new(self, self.enter_writer(pass)?, false)?;
        cut.accept(
            Basis::Published(root),
            Decided::<Error>::Nothing(validity),
            (),
            details,
            None,
        );
        CommitOutcome::from(cut.one(&mut wakes)?).into_result()
    }

    pub(crate) fn publish<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnMut(&DbRoot, &mut Validity) -> Result<Decision, Error>,
    ) -> CommitOutcome {
        let mut wakes = Vec::new();
        let outcome = self.publish_decided(pass, &lanes, decide, &mut wakes, None);
        self.release_lanes(lanes, wakes);
        outcome
    }

    pub(crate) fn publish_one<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> CommitOutcome {
        let lanes = match self.lanes(&[action.branch]) {
            Ok(lanes) => lanes,
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        self.publish_submission(pass, &lanes, action, wakes)
    }

    pub(crate) fn publish_submission<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        mut action: Submission,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> CommitOutcome {
        let details = action.details();
        self.publish_decided(
            pass,
            lanes,
            |root, limits| action.decide(root, limits),
            wakes,
            Some((&action, details)),
        )
    }

    fn publish_decided<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        mut decide: impl FnMut(&DbRoot, &mut Validity) -> Result<Decision, Error>,
        wakes: &mut Vec<worth_signal::Wakes>,
        action: Option<(&Submission, Details)>,
    ) -> CommitOutcome {
        let (action, details) = action.unzip();
        let mut writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        // A deferred incarnation always moves home rows inside the cut.
        // Decide a submission there once, just as for a strict group.
        let mut optimistic = None;
        if writer.opening.is_none() || action.is_none() {
            let base = writer.root.clone();
            let version = writer.home_version;
            let basis = Basis::writer(&writer);
            drop(writer);
            let decided = self.prepare(basis.root(&base), lanes, &mut decide);
            writer = match self.enter_writer(pass) {
                Ok(writer) => writer,
                Err(Error::Poisoned) if matches!(basis, Basis::Writer { .. }) => {
                    return CommitOutcome::ProvenNoEffect(Error::DecisionUnavailable);
                }
                Err(error) => return CommitOutcome::ProvenNoEffect(error),
            };
            let moved = writer.home_version != version || writer.opening.is_some();
            let retry = matches!(decided, Decided::Ready(_))
                || matches!(decided, Decided::Nothing(_)) && action.is_some();
            if !moved || !retry {
                optimistic = Some((basis, decided));
            }
            // Otherwise release the obsolete trees and log before rebuilding.
        }
        let mut cut = match Cut::new(self, writer, false) {
            Ok(cut) => cut,
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        let mut held_pins = Vec::new();
        let (basis, decided) = optimistic.unwrap_or_else(|| {
            (
                cut.basis(),
                self.prepare(&cut.batch.root, lanes, &mut decide),
            )
        });
        cut.accept(basis, decided, (), details.unwrap_or_default(), action);
        // Perform at most one off-writer blob flush. If another writer moved
        // the root or changed archive holding meanwhile, re-decide once under
        // WriterGuard and publish directly (retaining `held_pins`).
        let cut = match cut.flush_blobs_off_writer(pass, &mut held_pins) {
            Ok(Ok(ready)) => ready,
            Ok(Err(mut saved)) => {
                let writer = match self.enter_writer(pass) {
                    Ok(writer) => writer,
                    Err(error) => return CommitOutcome::ProvenNoEffect(error),
                };
                let mut cut = match Cut::new(self, writer, false) {
                    Ok(cut) => cut,
                    Err(error) => return CommitOutcome::ProvenNoEffect(error),
                };
                let basis = cut.basis();
                let decided = self.prepare(&cut.batch.root, lanes, &mut decide);
                let details = saved.pop().unwrap_or_default();
                cut.accept(basis, decided, (), details, action);
                cut.batch.attach_pins(held_pins);
                cut
            }
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        cut.one(wakes)
            .map(CommitOutcome::from)
            .unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    pub(crate) fn publish_home<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(&Arc<DbRoot>, &mut Validity) -> Result<Decision, E>,
    ) -> Result<CommitOutcome, E> {
        self.release_home(pass, lanes, |root, limits, _| {
            decide(root, limits).map(|d| (d, ()))
        })
        .map(CommitOutcome::from)
    }

    /// Keep the value calculated from the writer with the delta that justifies it.
    pub(crate) fn publish_change<Op: GatedOp, T>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(&DbRoot, &mut Validity) -> Result<(worth_relational::RootDelta, T), Error>,
    ) -> Result<T, Error> {
        let released = self.release_home(pass, lanes, |root, limits, _| {
            decide(root, limits).map(|(delta, answer)| (Some((delta, None)), answer))
        })?;
        match released {
            Released::Applied(_, answer) => Ok(answer),
            Released::Unchanged(..) => Err(Error::Poisoned),
            Released::ProvenNoEffect(error) => Err(error),
            Released::Indeterminate(error) => Err(Error::OutcomeUnknown(Box::new(error))),
        }
    }

    pub(super) fn release_home<Op: GatedOp, E: From<Error>, T>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(
            &Arc<DbRoot>,
            &mut Validity,
            &mut super::provider::ReplyExpiry,
        ) -> Result<(Decision, T), E>,
    ) -> Result<Released<T>, E> {
        let writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(error) => return Ok(Released::ProvenNoEffect(error)),
        };
        let mut wakes = Vec::new();
        let maintenance = matches!(Op::LIFECYCLE, OpenOp::LIFECYCLE | CloseOp::LIFECYCLE);
        let mut cut = match Cut::new(self, writer, maintenance) {
            Ok(cut) => cut,
            Err(error) => return Ok(Released::ProvenNoEffect(error)),
        };
        let basis = cut.basis();
        let mut limits = Validity::default();
        match decide(&cut.batch.root, &mut limits, &mut cut.batch.reply) {
            Ok((decision, answer)) => {
                let decided = self.prepare(&cut.batch.root, &lanes, |_, validity| {
                    *validity = limits;
                    Ok(decision)
                });
                cut.accept(basis, decided, answer, Details::default(), None);
            }
            Err(error) => cut.candidates.push(Candidate {
                basis,
                value: DecisionValue::Refused(error),
                details: Details::default(),
            }),
        }
        // `decide` is `FnOnce`, so flush any pending blobs under `WriterGuard`
        // inside `flush_inner` rather than dropping the lock and risking a
        // spurious `DecisionUnavailable` on concurrent commits.
        let result = cut.one(&mut wakes);
        self.release_lanes(lanes, wakes);
        result
    }

    /// Log a clean open's deferred incarnation before an operation that
    /// needs this open's identity but logs no record of its own: a
    /// checkpoint, a backup or a close that must keep a later clock.
    pub(crate) fn log_incarnation<Op: GatedOp>(&self, pass: &GatePass<Op>) -> Result<(), Error> {
        if self.writer()?.opening.is_none() {
            return Ok(());
        }
        let writer = self.enter_writer(pass)?;
        let mut wakes = Vec::new();
        let result = super::Batch::new(self, &writer, true).and_then(|batch| {
            batch
                .activate(self, writer, &mut wakes)
                .map_err(|failure| match failure {
                    super::Failure::Rejected(error) | super::Failure::Uncertain(error) => error,
                })
        });
        self.release_lanes(LaneSet::none(), wakes);
        result
    }
}

impl<'a, E, T> Cut<'a, E, T> {
    /// Flushes any pending overlays/spills in ONE coalesced pass completely
    /// OFF `WriterGuard`, then re-acquires `WriterGuard`. Returns `Ok(Ok(self))`
    /// when writer state and archive holding did not move while syncing blobs,
    /// or `Ok(Err(details))` (keeping `held_pins` alive) when the caller must
    /// re-decide once on the moved root.
    pub(super) fn flush_blobs_off_writer<Op: GatedOp>(
        mut self,
        pass: &GatePass<Op>,
        held_pins: &mut Vec<worth_store::BlobPin>,
    ) -> Result<Result<Self, Vec<Details>>, Error> {
        if !self.batch.has_pending_blobs() {
            if !held_pins.is_empty() {
                self.batch.attach_pins(std::mem::take(held_pins));
            }
            return Ok(Ok(self));
        }
        let (overlays, spills) = self.batch.take_pending_blobs();
        let saved_lsn = self.batch.start;
        let saved_version = self.writer.home_version;
        let saved_opening = self.writer.opening.is_some();
        let saved_holding = self.batch.charges_active();
        let Self {
            home,
            writer,
            mut batch,
            candidates,
        } = self;
        drop(writer);
        let pins = super::batch::flush_blobs_for_cut(home, &overlays, &spills)?;
        held_pins.extend(pins);
        let writer = home.enter_writer(pass)?;
        if home.last_lsn().get() == saved_lsn
            && writer.home_version == saved_version
            && writer.opening.is_some() == saved_opening
            && home.store().archive_holding() == saved_holding
        {
            batch.attach_pins(std::mem::take(held_pins));
            Ok(Ok(Self {
                home,
                writer,
                batch,
                candidates,
            }))
        } else {
            Ok(Err(candidates.into_iter().map(|c| c.details).collect()))
        }
    }
}
