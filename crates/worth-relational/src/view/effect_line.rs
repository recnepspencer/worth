//! A dispatch is the asking write for its ordered attachment fields. The
//! ledger retains the question after transport custody is released. Its
//! issuing branch commit carries the effect id. A home-only dispatch
//! instead observes its opening head without advancing the branch.
use crate::constraints::Facts;
use crate::rows::RowCursor;
use crate::{DbRoot, EffectFence, EffectInput, EffectQuestion, Error, ReadView, Schema, Tx};
use std::sync::Arc;
use worth_authz::{Ability, Audience, Authorizer};
use worth_exec::{ChargedBytes, Work};
use worth_value::{Timestamp, Value};

impl ReadView {
    fn holds_inputs(&self, inputs: &[EffectInput]) -> Result<bool, Error> {
        for input in inputs {
            let (entity, aspect) = input.source();
            let Some((_, cell)) = self.visible_authored_field(entity, aspect)? else {
                return Ok(false);
            };
            if !matches!(cell.fields()?, [Value::Blob(blob)] if **blob == input.blob()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn holds_line(
        &self,
        question: &EffectQuestion,
        inputs: &[EffectInput],
        work: &Work,
    ) -> Result<bool, Error> {
        let mut history = self.history();
        while let Some(step) = history.step()? {
            work.charge(1 + worth_id::usize_to_u64(inputs.len()), ChargedBytes::ZERO)?;
            let at = self.historical_view(step.commit.clone());
            if crate::kernel::line_step(false, !at.holds_inputs(inputs)?) {
                return Ok(false);
            }
            if step.commit.id == question.basis {
                return Ok(true);
            }
            if step.commit.effects.contains(&question.effect) {
                return Ok(step.commit.branch == question.origin);
            }
        }
        Ok(false)
    }
}

impl EffectQuestion {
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
            self.transport_until.is_some_and(|until| at < until),
        );
        match decision {
            crate::JobDecision::Open => Ok(()),
            crate::JobDecision::LeaseExpired => Err(Error::LeaseChanged),
            crate::JobDecision::JobEnded | crate::JobDecision::UnknownJob => {
                Err(Error::EffectClosed {
                    effect: self.effect,
                })
            }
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

impl Tx {
    /// Check the complete history off the writer and retain its exact head.
    /// An ordinary action retries on a concurrent origin advance, including
    /// an edit and its inverse between two equal endpoints.
    pub fn effect_fence(
        &mut self,
        question: EffectQuestion,
        at: Timestamp,
        work: &Work,
    ) -> Result<EffectFence, Error> {
        if !self.base.branches.contains_key(&question.origin) {
            return Err(Error::EffectClosed {
                effect: question.effect,
            });
        }
        let inputs = crate::effects::question_inputs(
            &self.base.home_rows,
            question.effect,
            question.origin,
            question.kind,
        )?;
        let views = question.views(&self.schema, &self.base, at)?;
        let authorized = question.authorized(&views, at)?;
        let current = authorized
            && views.iter().try_fold(true, |held, view| {
                Ok::<_, Error>(held && view.holds_line(&question, &inputs, work)?)
            })?;
        work.check_stop()?;
        question.require(current, true, authorized, at)?;
        let head = self.base.reference(question.origin)?.head;
        self.catalog.rely_on_head(question.origin, head);
        Ok(EffectFence {
            question,
            head,
            inputs,
        })
    }

    pub fn require_effect_fence(&mut self, fence: EffectFence) {
        self.observations.validity.effects.push(fence);
    }
}

impl EffectFence {
    /// Called after the private splice, before WAL assignment. The old
    /// transport lease has no part in a governed merge. Check the exact
    /// settled result under both readers and the publication clock.
    pub fn check(
        &self,
        schema: &Schema,
        base: &DbRoot,
        next: &DbRoot,
        at: Timestamp,
    ) -> Result<(), Error> {
        let q = &self.question;
        let origin = base.reference(q.origin)?.head == self.head;
        let views = q.views(schema, next, at)?;
        let authorized = q.authorized(&views, at)?;
        let candidate = authorized
            && views.iter().try_fold(true, |held, view| {
                Ok::<_, Error>(held && view.holds_inputs(&self.inputs)?)
            })?;
        q.require(origin, candidate, authorized, at)
    }
}
