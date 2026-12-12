//! Bind each decision to the snapshot it actually read.
use super::{changes, Basis, Candidate, Cut, DecisionValue, Details, Released};
use crate::commit::{DbRoot, Observations};
use crate::home::{
    group::{Submission, Waiting},
    lanes::LaneSet,
    posture::PostureWakes,
    publish::{Decided, Decision},
    CommitOutcome, Home,
};
use crate::lifecycle::{CloseOp, GatePass, GatedOp, OpenOp};
use crate::Error;
use std::sync::Arc;
use worth_value::Timestamp;

impl Home {
    pub(in crate::home) fn up_to_date<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        root: Arc<DbRoot>,
        target: worth_id::BranchId,
    ) -> Result<super::Receipt, Error> {
        let details = Details {
            unchanged_head: Some((target, root.reference(target)?.head)),
            ..Details::default()
        };
        let mut wakes = PostureWakes::default();
        let mut cut = Cut::new(self, self.enter_writer(pass)?, &mut wakes, false);
        cut.accept(
            Basis::Published(root),
            Decided::<Error>::Nothing,
            (),
            details,
            &Observations::default(),
            None,
        );
        cut.one()?.outcome().into_result()
    }

    pub(crate) fn publish<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        observations: &Observations,
        deadline: Option<Timestamp>,
        decide: impl FnMut(&DbRoot) -> Result<Decision, Error>,
    ) -> CommitOutcome {
        let mut wakes = PostureWakes::default();
        let outcome = self.publish_decided(
            pass,
            &lanes,
            decide,
            (observations, deadline),
            &mut wakes,
            None,
        );
        self.release_lanes(lanes, wakes);
        outcome
    }

    pub(in crate::home) fn publish_one<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
        wakes: &mut PostureWakes,
    ) -> CommitOutcome {
        let lanes = match self.lanes(&[action.branch]) {
            Ok(lanes) => lanes,
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        self.publish_submission(pass, &lanes, action, wakes)
    }

    pub(in crate::home) fn publish_submission<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        mut action: Submission,
        wakes: &mut PostureWakes,
    ) -> CommitOutcome {
        let details = action.details();
        self.publish_decided(
            pass,
            lanes,
            |root| action.decide(root),
            (&action.prepared.observations, action.lease_deadline),
            wakes,
            Some((action.published.clone(), details)),
        )
    }

    fn publish_decided<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        mut decide: impl FnMut(&DbRoot) -> Result<Decision, Error>,
        (observations, deadline): (&Observations, Option<Timestamp>),
        wakes: &mut PostureWakes,
        action: Option<(Option<Arc<DbRoot>>, Details)>,
    ) -> CommitOutcome {
        let (published, details) = action.unwrap_or_default();
        let (base, version, mut basis) = match self.enter_writer(pass) {
            Ok(writer) => (
                writer.root.clone(),
                writer.home_version,
                published.map_or_else(|| Basis::writer(&writer), Basis::Published),
            ),
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        let mut decided = self.prepare(basis.root(&base), lanes, &mut decide);
        let writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(Error::Poisoned) if matches!(basis, Basis::Writer { .. }) => {
                return CommitOutcome::ProvenNoEffect(Error::DecisionUnavailable);
            }
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        if writer.home_version != version
            && (matches!(decided, Decided::Ready(_))
                || matches!(decided, Decided::Nothing) && !observations.is_empty())
        {
            basis = Basis::writer(&writer);
            decided = self.prepare(&writer.root, lanes, &mut decide);
        }
        let mut cut = Cut::new(self, writer, wakes, false);
        cut.accept(basis, decided, (), details, observations, deadline);
        cut.one()
            .map(Released::outcome)
            .unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    pub(crate) fn publish_home<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(&Arc<DbRoot>) -> Result<Decision, E>,
    ) -> Result<CommitOutcome, E> {
        self.release_home(pass, lanes, |root| decide(root).map(|d| (d, ())))
            .map(Released::outcome)
    }

    /// Keep the value calculated from the writer with the delta that justifies it.
    pub(in crate::home) fn publish_change<Op: GatedOp, T>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(&DbRoot) -> Result<(crate::commit::RootDelta, T), Error>,
    ) -> Result<T, Error> {
        let released = self.release_home(pass, lanes, |root| {
            decide(root).map(|(delta, answer)| (Some((delta, None)), answer))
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
        decide: impl FnOnce(&Arc<DbRoot>) -> Result<(Decision, T), E>,
    ) -> Result<Released<T>, E> {
        let writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(error) => return Ok(Released::ProvenNoEffect(error)),
        };
        let basis = Basis::writer(&writer);
        let mut wakes = PostureWakes::default();
        let maintenance = matches!(Op::LIFECYCLE, OpenOp::LIFECYCLE | CloseOp::LIFECYCLE);
        let mut cut = Cut::new(self, writer, &mut wakes, maintenance);
        match decide(&cut.batch.root) {
            Ok((decision, answer)) => {
                let decided = self.prepare(&cut.batch.root, &lanes, |_| Ok(decision));
                cut.accept(
                    basis,
                    decided,
                    answer,
                    Details::default(),
                    &Observations::default(),
                    None,
                );
            }
            Err(error) => cut.candidates.push(Candidate {
                basis,
                value: DecisionValue::Refused(error),
                details: Details::default(),
            }),
        }
        let result = cut.one();
        self.release_lanes(lanes, wakes);
        result
    }

    pub(in crate::home) fn publish_group<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        group: Vec<Waiting>,
        wakes: &mut PostureWakes,
    ) {
        let mut waiting = group.into_iter();
        while !waiting.as_slice().is_empty() {
            let writer = match self.enter_writer(pass) {
                Ok(writer) => writer,
                Err(error) => {
                    for caller in waiting {
                        caller.finish(CommitOutcome::ProvenNoEffect(error.clone()));
                    }
                    return;
                }
            };
            let mut cut = Cut::new(self, writer, wakes, false);
            let mut used = 0;
            for caller in waiting.as_mut_slice() {
                let action = &mut caller.action;
                let basis = if let Some(root) = action.published.clone() {
                    Basis::Published(root)
                } else if used > 0 {
                    Basis::Writer {
                        through: cut.batch.last,
                    }
                } else {
                    Basis::writer(&cut.writer)
                };
                let decided = if action.fence.admits(self.lifecycle()) {
                    self.prepare(basis.root(&cut.batch.root), lanes, |root| {
                        action.decide(root)
                    })
                } else {
                    Decided::NoEffect(Error::HomeClosed)
                };
                let cost = if let Decided::Ready(prepared) = &decided {
                    let cost = changes(&prepared.staged);
                    if cut.batch.full(prepared.bytes.len(), used + cost) {
                        break;
                    }
                    cost
                } else {
                    0
                };
                if cut.accept(
                    basis,
                    decided,
                    (),
                    action.details(),
                    &action.prepared.observations,
                    action.lease_deadline,
                ) {
                    used += cost;
                }
            }
            for (result, caller) in cut.resolve().into_iter().zip(waiting.by_ref()) {
                caller.finish(
                    result
                        .map(Released::outcome)
                        .unwrap_or_else(CommitOutcome::ProvenNoEffect),
                );
            }
        }
    }
}
