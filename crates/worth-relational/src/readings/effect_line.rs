//! A dispatched question is an answer row still waiting for its value. Its
//! answer line alone decides whether the question holds: the complete line
//! is walked off the writer for both audiences, and the writer then judges
//! only the one commit that would supply the value.
use crate::constraints::Facts;
use crate::rows::RowCursor;
use crate::{AnswerLine, DbRoot, EffectFence, EffectQuestion, Error, ReadView, Schema, Tx};
use std::sync::Arc;
use worth_authz::{Ability, Audience, Authorizer, Rights};
use worth_id::{CommitId, EntityId, ScopeKey};
use worth_value::Timestamp;

fn binding(subject: EntityId, digest: [u8; 32]) -> (u128, u128, u128) {
    let (first, last) = digest.split_at(16);
    let mut low = [0; 16];
    let mut high = [0; 16];
    low.copy_from_slice(first);
    high.copy_from_slice(last);
    (
        u128::from_le_bytes(subject.to_le_bytes()),
        u128::from_le_bytes(low),
        u128::from_le_bytes(high),
    )
}

impl EffectQuestion {
    fn closed(&self) -> Error {
        Error::EffectClosed {
            effect: self.effect,
        }
    }

    fn require(
        &self,
        origin: bool,
        candidate: bool,
        authority: bool,
        at: Timestamp,
    ) -> Result<(), Error> {
        let decision = crate::job_admission(
            self.transport_until.is_none(),
            origin,
            candidate,
            authority,
            true,
            self.transport_until.is_some_and(|until| {
                crate::job_admission::job_timely(at.unix_micros(), until.unix_micros())
            }),
        );
        match decision {
            crate::JobDecision::Open => Ok(()),
            crate::JobDecision::LeaseExpired => Err(Error::LeaseChanged),
            crate::JobDecision::JobEnded | crate::JobDecision::UnknownJob => Err(self.closed()),
        }
    }

    fn views(&self, schema: &Schema, root: &DbRoot, at: Timestamp) -> Result<[ReadView; 2], Error> {
        let root = Arc::new(root.clone());
        let view = |who, purpose| {
            let actor = Audience::new(who, self.origin, at).with_purpose(purpose);
            ReadView::at(schema.clone(), root.clone(), actor, None)
        };
        Ok([
            view(self.agent, Some(self.purpose))?,
            view(self.requester, self.requested_for)?,
        ])
    }

    fn authorized(&self, views: &[ReadView; 2], at: Timestamp) -> Result<bool, Error> {
        for view in views {
            if !view.allows_on_branch(Ability::Enter)? || !view.allows_on_branch(Ability::Read)? {
                return Ok(false);
            }
        }
        if let Some(grant) = self.delegation {
            let [worker, _] = views;
            let home = RowCursor::new(&worker.root.home_rows);
            let rows = RowCursor::new(&worker.head.snapshot.rows);
            let facts = Facts::new(&home, &rows);
            let stands = Authorizer::new(&facts, worker.schema.policy()).grant_stands_until(
                grant,
                Some(self.agent),
                at,
                Some(self.purpose),
            );
            facts.settle()?;
            return Ok(stands.is_ok());
        }
        Ok(true)
    }
}

/// The whole question as its answer row recorded it: the line that still
/// holds it, and every witness its content was disclosed through.
// v2-guard: plain-data
#[derive(Clone)]
pub struct EffectEvidence {
    pub subject: EntityId,
    pub digest: [u8; 32],
    pub line: AnswerLine,
    pub below: Vec<Arc<crate::RecordedReads>>,
    pub witnesses: Vec<(EntityId, ScopeKey, Rights)>,
}

impl Tx {
    /// The question's origin as the worker and then the requester are shown
    /// it at this attempt's base, or `None` once either lost the right to
    /// enter it or a named delegation fell. The origin head joins the
    /// attempt's reads: a concurrent advance, an edit and its inverse
    /// between two equal endpoints included, runs the attempt again.
    pub fn effect_views(
        &mut self,
        question: &EffectQuestion,
        at: Timestamp,
    ) -> Result<Option<[ReadView; 2]>, Error> {
        if !self.base.branches.contains_key(&question.origin) {
            return Err(question.closed());
        }
        crate::effects::require_question(
            &self.base.home_rows,
            question.effect,
            question.origin,
            question.kind,
        )?;
        let views = question.views(&self.schema, &self.base, at)?;
        let authorized = question.authorized(&views, at)?;
        let head = self.base.reference(question.origin)?.head;
        self.catalog.rely_on_head(question.origin, head);
        Ok(authorized.then_some(views))
    }

    /// Hold the outcome of walking the question's line under both views.
    /// `None` means it holds for them no longer.
    pub fn effect_fence(
        &self,
        question: EffectQuestion,
        evidence: Option<EffectEvidence>,
        at: Timestamp,
    ) -> Result<EffectFence, Error> {
        let origin = self.base.reference(question.origin)?;
        let bound = evidence.as_ref().is_some_and(|held| {
            crate::job_admission::job_binding(
                binding(question.subject, question.digest),
                binding(held.subject, held.digest),
                origin.is_speculative(),
            )
        });
        question.require(bound, true, true, at)?;
        let evidence = evidence.ok_or_else(|| question.closed())?;
        let head = origin.head;
        let held = HeldQuestion {
            question,
            head,
            evidence,
        };
        Ok(EffectFence(Arc::new(move |schema, base, next, at| {
            held.check(schema, base, next, at)
        })))
    }

    pub fn require_effect_fence(&mut self, fence: EffectFence) {
        self.observations.validity.effects.push(fence);
    }
}

/// A question whose line was walked in full to `head`.
struct HeldQuestion {
    question: EffectQuestion,
    head: CommitId,
    evidence: EffectEvidence,
}

impl HeldQuestion {
    /// The old transport lease has no part in a governed merge. Check the
    /// exact settled result under both readers and the publication clock,
    /// judging at most the one commit after `head`.
    fn check(
        &self,
        schema: &Schema,
        base: &DbRoot,
        next: &DbRoot,
        at: Timestamp,
    ) -> Result<(), Error> {
        let q = &self.question;
        let line = &self.evidence.line;
        let origin = !next.reference(q.origin)?.is_speculative()
            && base.reference(q.origin)?.head == self.head
            && line.deadline().is_none_or(|until| at < until);
        let views = q.views(schema, next, at)?;
        let authorized = q.authorized(&views, at)?;
        let mut candidate = origin && authorized;
        for view in &views {
            candidate = candidate
                && view.rely_on_witnesses(self.evidence.witnesses.iter().cloned())?
                && view.holds_onward(line, self.head, &self.evidence.below)?;
        }
        q.require(origin, candidate, authorized, at)
    }
}
