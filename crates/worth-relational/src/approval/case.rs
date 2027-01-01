//! Each evaluation is evidence for one disclosure and publication root.
//! Only the canonical result travels across roots in the vote table.
use super::{ActionPlan, ApprovalProgress, GateReadiness, ReadinessReason};
use crate::{
    kernel, ApprovalRow, AuthorityPosture, BranchHead, DbRoot, Error, ReadView, StandingVerdict,
};
use worth_authz::{ApprovalDiscard, Audience, FreshAuthProof};
use worth_id::{derive, Domain, EntityId};
use worth_value::{encode_column, Timestamp, Value};

type Digest = [u8; 32];

#[derive(Clone)]
pub struct CaseReview {
    input: Vec<Option<Value>>,
    output: Vec<Option<Value>>,
    action: ActionPlan,
    digest: Digest,
    fields: Vec<Digest>,
    names: Vec<Option<&'static str>>,
    head: BranchHead,
    posture: AuthorityPosture,
    principal: EntityId,
    deadline: Option<Timestamp>,
    answers: Vec<StandingVerdict>,
}

impl std::fmt::Debug for CaseReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaseReview").finish_non_exhaustive()
    }
}

impl CaseReview {
    pub fn output(&self) -> &[Option<Value>] {
        &self.output
    }
    pub fn input(&self) -> &[Option<Value>] {
        &self.input
    }
    pub fn branch(&self) -> worth_id::BranchId {
        self.head.branch
    }
    pub fn home(&self) -> worth_id::HomeId {
        self.head.home
    }
    pub fn deadline(&self) -> Option<Timestamp> {
        self.deadline
    }
    pub fn digest(&self) -> Digest {
        self.digest
    }
    pub fn action(&self) -> ActionPlan {
        self.action
    }
    pub fn vote_fields(&self) -> &[Digest] {
        &self.fields
    }

    fn check(
        &self,
        root: &DbRoot,
        actor: Audience,
        policy: &worth_authz::RebacPolicy,
    ) -> Result<(), Error> {
        if !same_principal(actor.principal(), self.principal) {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        if actor.branch() != self.head.branch() {
            return Err(Error::StalePlan(crate::StalePlanReason::WrongBranch));
        }
        if root.reference(actor.branch())?.token(root.home) != self.head {
            return Err(Error::StalePlan(crate::StalePlanReason::HeadMoved));
        }
        if self.deadline.is_some_and(|end| actor.at() >= end) {
            return Err(Error::StalePlan(crate::StalePlanReason::Expired));
        }
        if crate::posture_of(root, policy, actor, root.head(actor.branch())?.as_ref())?
            != self.posture
        {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        Ok(())
    }

    pub(super) fn fence(
        &self,
        tx: &mut crate::Tx,
        proof: Option<&FreshAuthProof>,
    ) -> Result<(), Error> {
        let actor = tx.audience()?;
        self.check(&tx.base, actor, tx.schema.policy())?;
        if proof.is_some_and(|p| !same_principal(actor.principal(), p.principal())) {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        tx.retain_boundary(self.deadline);
        Ok(())
    }

    pub(super) fn check_vote(
        &self,
        root: &DbRoot,
        actor: Audience,
        schema: &crate::Schema,
        expected: Digest,
    ) -> Result<(), Error> {
        self.check(root, actor, schema.policy())?;
        if self.digest != expected {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        Ok(())
    }

    /// A denied retry needs no post-commit projection when its receipt
    /// already answers the request. Otherwise refresh before challenging.
    pub fn check_challenge<E: From<Error>>(
        &self,
        keyed_answered: bool,
        refresh: impl FnOnce() -> Result<Self, E>,
    ) -> Result<(), E> {
        let equal = !keyed_answered && refresh()?.digest == self.digest;
        self.step(equal, keyed_answered)?;
        Ok(())
    }

    /// Only an unanswered run reaches the transaction's spend.
    pub(super) fn requires_step(&self, expected: Digest) -> Result<bool, Error> {
        self.step(self.digest == expected, false)
    }

    fn step(&self, equal: bool, keyed_answered: bool) -> Result<bool, Error> {
        match kernel::case_step(equal, self.action.requires_fresh_auth(), keyed_answered) {
            kernel::CaseStep::Stale => {
                Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged))
            }
            kernel::CaseStep::StepUpRequired => Ok(true),
            kernel::CaseStep::Proceed => Ok(false),
        }
    }

    pub(super) fn seal(&self, expected: Digest) -> crate::commit::CaseSeal {
        crate::commit::CaseSeal {
            equal: self.digest == expected,
            answers: self.answers.clone(),
            deadline: self.deadline,
        }
    }

    pub(super) fn explain(
        &self,
        view: &ReadView,
        expected: Digest,
        progress: &mut ApprovalProgress,
    ) -> Result<(), Error> {
        if progress.verdict == GateReadiness::Unknown {
            return Ok(());
        }
        if self.answers.contains(&StandingVerdict::ForeignLine) {
            progress.verdict = GateReadiness::Unknown;
            progress.reason = Some(ReadinessReason::CaseUnavailable);
        } else if self.deadline.is_some_and(|end| view.audience.at() >= end) {
            progress.verdict = GateReadiness::Fail;
            progress.reason = Some(ReadinessReason::CaseExpired);
        } else if self.answers.iter().any(|v| *v != StandingVerdict::Current) {
            progress.verdict = GateReadiness::Fail;
            progress.reason = Some(ReadinessReason::AnswerNotCurrent);
        } else if !progress.met() {
            for (who, why) in &progress.discarded {
                if *why != ApprovalDiscard::PlanChanged {
                    continue;
                }
                let Some(Value::Entity(who)) = who.value() else {
                    continue;
                };
                let key = self.action.key(view.branch).with_item(*who);
                let Some(row) = view.root.home_rows.get(&key)? else {
                    continue;
                };
                let prior = ApprovalRow::decode(row.cell())?;
                let changed = self.changed_field(&prior.fields);
                progress.reason = Some(changed.map_or(
                    ReadinessReason::CaseUnavailable,
                    ReadinessReason::CaseChanged,
                ));
                if changed.is_none() {
                    progress.verdict = GateReadiness::Unknown;
                }
                return Ok(());
            }
        }
        // New signatures on a replacement must never make the old plan ready.
        if expected != self.digest && progress.reason.is_none() {
            progress.verdict = GateReadiness::Unknown;
            progress.reason = Some(ReadinessReason::CaseUnavailable);
            progress.approvers.clear();
        }
        Ok(())
    }

    fn changed_field(&self, prior: &[Digest]) -> Option<&'static str> {
        if prior.len() != self.fields.len() || prior.first()? != self.fields.first()? {
            return None;
        }
        self.fields
            .iter()
            .zip(prior)
            .zip(&self.names)
            .find_map(|((a, b), name)| (a != b).then_some(*name))
            .flatten()
    }
}

fn same_principal(actor: EntityId, owner: EntityId) -> bool {
    kernel::case_principal(
        u128::from_le_bytes(actor.to_le_bytes()),
        u128::from_le_bytes(owner.to_le_bytes()),
    )
}

impl ReadView {
    /// The input commitment already frames action name, action version,
    /// canonical input and subject. Field commitments are diagnostic only.
    pub fn review_case(
        &self,
        action: ActionPlan,
        input: &[Option<Value>],
        producer: (&'static str, u16, &[crate::RecordedRead]),
        output: (Vec<Option<Value>>, Vec<Option<&'static str>>),
        references: (Vec<Digest>, Vec<StandingVerdict>, Option<Timestamp>),
    ) -> Result<CaseReview, Error> {
        self.action_subject(action.subject)?
            .ok_or(Error::UnknownEntity(action.subject))?;
        let (values, names) = output;
        let (ids, answers, deadline) = references;
        if names.len() != values.len() || answers.len() != ids.len() {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        let deadline = self.valid_until()?.into_iter().chain(deadline).min();
        // Commit to the disclosed route, including the answers received by
        // nested questions. A change elsewhere on the branch is immaterial.
        let mut evidence = worth_id::Derivation::new(Domain::ActionPlan).framed(b"review-evidence");
        for read in producer.2 {
            let mut fields = Vec::new();
            read.encode(&mut fields)?;
            evidence = evidence.framed(encode_column(&fields)?.as_bytes());
        }
        let producer = derive(
            Domain::ActionPlan,
            &[b"case", producer.0.as_bytes(), &producer.1.to_le_bytes()],
        );
        let encoded = encode_column(&values)?;
        let mut output = worth_id::Derivation::new(Domain::ActionPlan).framed(encoded.as_bytes());
        output = output
            .fixed(&evidence.finish())
            .framed(encode_column(&deadline)?.as_bytes());
        for id in ids {
            output = output.fixed(&id);
        }
        let parts = kernel::case_frames(
            action.input,
            producer,
            output.finish(),
            self.commit().to_bytes(),
        );
        let head = self.branch_head()?.0;
        let mut plan = worth_id::Derivation::new(Domain::ActionPlan)
            .framed(b"approved-case")
            .fixed(&head.home.to_bytes())
            .fixed(&head.branch.get().to_le_bytes());
        for part in parts {
            plan = plan.fixed(&part);
        }
        let mut fields = vec![derive(Domain::ActionPlan, &[&action.input, &producer])];
        for value in &values {
            fields.push(derive(
                Domain::ActionPlan,
                &[encode_column(value)?.as_bytes()],
            ));
        }
        Ok(CaseReview {
            input: input.to_vec(),
            output: values,
            action,
            digest: ActionPlan::reviewed_digest(action.input, plan.finish()),
            fields,
            names: std::iter::once(None).chain(names).collect(),
            head,
            posture: self.posture()?,
            principal: self.audience.principal(),
            deadline,
            answers,
        })
    }
}
