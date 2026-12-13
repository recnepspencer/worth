//! Bind each decision to the snapshot it actually read.
use super::{Basis, Candidate, Cut, DecisionValue, Details, Released};
use crate::commit::{DbRoot, Validity};
use crate::home::{
    group::Submission,
    lanes::LaneSet,
    publish::{Decided, Decision},
    CommitOutcome, Home,
};
use crate::lifecycle::{CloseOp, GatePass, GatedOp, OpenOp};
use crate::Error;
use std::sync::Arc;

impl Home {
    pub(in crate::home) fn up_to_date<Op: GatedOp>(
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
        let mut cut = Cut::new(self, self.enter_writer(pass)?, &mut wakes, false);
        cut.accept(
            Basis::Published(root),
            Decided::<Error>::Nothing(validity),
            (),
            details,
            None,
        );
        CommitOutcome::from(cut.one()?).into_result()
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

    pub(in crate::home) fn publish_one<Op: GatedOp>(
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

    pub(in crate::home) fn publish_submission<Op: GatedOp>(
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
            |root, _| action.decide(root),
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
        let published = action.and_then(|action| action.published.clone());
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
                || matches!(decided, Decided::Nothing(_))
                    && action.is_some_and(|a| !a.prepared.observations.is_empty()))
        {
            basis = Basis::writer(&writer);
            decided = self.prepare(&writer.root, lanes, &mut decide);
        }
        let mut cut = Cut::new(self, writer, wakes, false);
        cut.accept(basis, decided, (), details.unwrap_or_default(), action);
        cut.one()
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
    pub(in crate::home) fn publish_change<Op: GatedOp, T>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(&DbRoot, &mut Validity) -> Result<(crate::commit::RootDelta, T), Error>,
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
        let basis = Basis::writer(&writer);
        let mut wakes = Vec::new();
        let maintenance = matches!(Op::LIFECYCLE, OpenOp::LIFECYCLE | CloseOp::LIFECYCLE);
        let mut cut = Cut::new(self, writer, &mut wakes, maintenance);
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
        let result = cut.one();
        self.release_lanes(lanes, wakes);
        result
    }
}
