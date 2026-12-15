//! Declared actions: an action with an external effect is refused on a
//! speculative branch, the ability it requires on its subject is decided
//! before it runs or replays and again in its own commit, a step-up it
//! demands is admitted before it runs and spent in its own commit, and the
//! action writes only the rows and fields it declares.

use worth_authz::{
    Ability, FreshAuthAdmission, FreshAuthDecision, FreshAuthProof, GrantTarget, IntentDigest,
    Rights,
};
use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::{ActionDecl, ActionWrite, EffectPosture, WorthAction};
use worth_relational::{ActionPlan, ReadView, Reader, StepUp, Tx};
use worth_value::Timestamp;

use super::{Run, WriteLog};
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// The intent a step-up proof must be issued for to run action `A` on
/// `subject`.
pub fn action_intent<A: WorthAction>(subject: EntityId) -> IntentDigest {
    IntentDigest::new(derive(
        Domain::Action,
        &[A::ACTION.name().as_bytes(), &subject.to_le_bytes()],
    ))
}

/// An admitted action about to run.
pub(crate) struct ActionRun {
    decl: ActionDecl,
    subject: EntityId,
    intent: IntentDigest,
    view: Option<ReadView>,
    admission: Option<FreshAuthAdmission>,
    approved: Option<(ActionPlan, [u8; 32])>,
}

impl ActionRun {
    /// Admits `decl` on `branch` for `actor`: its effect posture, the
    /// ability it requires on `subject`, then its step-up with `proof` for
    /// `intent` on `subject`. A keyed run is admitted before its receipt
    /// replays, so a revoked ability replays nothing.
    pub(crate) fn admit(
        core: &Core,
        (branch, actor): (BranchId, Reader),
        (decl, subject, intent): (ActionDecl, EntityId, IntentDigest),
        proof: Option<&FreshAuthProof>,
        approved: Option<(ActionPlan, [u8; 32])>,
        mode: Run,
    ) -> Result<Self, Error> {
        core.admit(FrontDoorOp::Act)?;
        if let Some(rule) = decl.approval_rule()
            && approved.is_none()
        {
            return Err(worth_authz::Error::QuorumUnmet {
                branch,
                rule: rule.id(),
            }
            .into());
        }
        if sends_effects(&decl) && core.speculative(branch)? {
            return Err(Error::SpeculativeEffect {
                action: decl.name(),
            });
        }
        // An ordinary fresh action takes its release evidence from its
        // transaction. Committing alone does not require branch entry.
        let run = Self {
            decl,
            subject,
            intent,
            approved,
            admission: None,
            view: None,
        };
        if mode == Run::Fresh
            && decl.required_ability().is_none()
            && decl.fresh_auth_policy().is_none()
        {
            return Ok(run);
        }
        let view = core.open_view(branch, super::writer(actor), None)?.view;
        if matches!(mode, Run::Keyed { .. }) {
            view.require_on_branch(Ability::Commit)?;
        }
        if let Some(ability) = decl.required_ability() {
            let permitted = view.permits(ability, GrantTarget::Entity(subject))?;
            Self::decide(&decl, subject, permitted, actor.principal())?;
        }
        let admission = match decl.fresh_auth_policy() {
            None => None,
            Some(_) => {
                let policy = (core.config.action_policy(decl.name()))
                    .ok_or(Error::StepUpRequired(subject))?;
                let needed = Rights::NONE.with(decl.required_ability().unwrap_or(Ability::Write));
                let step = StepUp {
                    policy,
                    intent,
                    needed,
                };
                match view.step_up(subject, step, proof)? {
                    FreshAuthDecision::Allowed(admission) => Some(admission),
                    FreshAuthDecision::Denied(_) => return Err(Error::StepUpRequired(subject)),
                }
            }
        };
        Ok(Self {
            view: Some(view),
            admission,
            ..run
        })
    }

    pub(super) fn required(&self) -> Option<(Ability, EntityId)> {
        self.decl
            .required_ability()
            .map(|ability| (ability, self.subject))
    }

    pub(super) fn releases(&self, core: &Core, attempt: Option<&ReadView>) -> bool {
        self.releases_judged(attempt, |views, deadline| {
            Ok(core.rel.can_release(views, deadline)?)
        })
    }

    /// As [`Self::releases`], with the views and the admission's deadline
    /// handed to `judge`, which may hold further disclosures to the same
    /// deadline.
    pub(super) fn releases_judged(
        &self,
        attempt: Option<&ReadView>,
        judge: impl FnOnce(&[&ReadView], Option<Timestamp>) -> Result<bool, Error>,
    ) -> bool {
        let Some(view) = attempt.or(self.view.as_ref()) else {
            return false;
        };
        let check = || -> Result<bool, Error> {
            let deadline = self
                .admission
                .map(|a| a.deadline(view.audience().principal(), self.intent))
                .transpose()
                .map_err(worth_authz::Error::from)?
                .flatten();
            // A replay relies on admission alone. An execution also relies on
            // every disclosure made by its final attempt, including queries.
            if let (Some(admitted), Some(attempt)) = (&self.view, attempt) {
                judge(&[admitted, attempt], deadline)
            } else {
                judge(&[view], deadline)
            }
        };
        check().unwrap_or(false)
    }

    pub(crate) fn decl(&self) -> &ActionDecl {
        &self.decl
    }

    /// Seal approvals against the committed subject before any caller writes.
    pub(super) fn seal(&self, tx: &mut Tx) -> Result<(), Error> {
        if let Some((plan, expected)) = &self.approved {
            tx.spend_action_approval(plan, *expected)?;
        }
        Ok(())
    }

    /// Fences the admitted action into `tx`: decides its required ability
    /// on its subject again through the transaction's tracked facts, and
    /// requires it of the commit's seal, so a revocation landing since
    /// admission, or a grant lapsing before the seal, refuses the commit;
    /// and spends
    /// the admitted proof, so it is spent exactly when the action commits;
    /// a proof spent meanwhile refuses as missing.
    pub(crate) fn fence(&self, tx: &mut Tx, principal: EntityId) -> Result<(), Error> {
        if let Some(ability) = self.decl.required_ability() {
            let permitted = tx.permits(ability, self.subject)?;
            Self::decide(&self.decl, self.subject, permitted, principal)?;
            tx.require(ability, self.subject);
        }
        let Some(admission) = self.admission else {
            return Ok(());
        };
        match tx.spend_fresh_auth(principal, self.intent, admission) {
            Ok(_) => Ok(()),
            Err(worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused {
                ..
            })) => Err(Error::StepUpRequired(self.subject)),
            Err(other) => Err(other.into()),
        }
    }

    /// Refuses `principal` the required ability on the subject unless it
    /// was `permitted`; an unseen subject refuses alike.
    fn decide(
        decl: &ActionDecl,
        subject: EntityId,
        permitted: bool,
        principal: EntityId,
    ) -> Result<(), Error> {
        match (permitted, decl.required_ability()) {
            (false, Some(ability)) => Err(worth_authz::Error::MissingRight {
                principal,
                ability,
                target: GrantTarget::Entity(subject),
            }
            .into()),
            (true, _) | (_, None) => Ok(()),
        }
    }
}

/// Whether action `decl` may send external effects.
pub(super) fn sends_effects(decl: &ActionDecl) -> bool {
    decl.effect() == EffectPosture::ExternalEffect
}

/// Backstop for handwritten `Writes` and `WritesField` implementations.
/// A whole row covers every slot. Even all its individual fields together
/// do not authorize a whole-row operation.
pub(super) fn confine(decl: &ActionDecl, log: &WriteLog) -> Result<(), Error> {
    for &(row, slot) in &log.fields.wrote {
        let permitted = decl.written().iter().any(|target| match target {
            ActionWrite::Row(name) => *name == row,
            ActionWrite::Field(field) => field.row() == row && Some(field.index()) == slot,
        });
        if !permitted {
            return Err(Error::UndeclaredWrite {
                action: decl.name(),
                wrote: row,
            });
        }
    }
    Ok(())
}
