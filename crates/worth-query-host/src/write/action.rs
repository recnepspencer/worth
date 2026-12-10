//! Declared actions run as a batch: an action with an external effect is
//! refused on a speculative branch, a step-up the action demands is
//! admitted before the batch runs and spent in the batch's own commit, and
//! the batch may write only the rows the action declares.

use worth_authz::{
    Ability, FreshAuthAdmission, FreshAuthDecision, FreshAuthProof, IntentDigest, Rights,
};
use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::{ActionDecl, EffectPosture, WorthAction};
use worth_relational::{Reader, StepUp, Tx};

use super::Write;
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

/// An admitted action a batch runs.
#[derive(Clone, Copy)]
pub(crate) struct ActionRun {
    decl: ActionDecl,
    subject: EntityId,
    admission: Option<FreshAuthAdmission>,
}

impl ActionRun {
    /// Admits `decl` on `branch` for `actor`: its effect posture, then
    /// its step-up with `proof` for `intent` on `subject`.
    pub(crate) fn admit(
        core: &Core,
        (branch, actor): (BranchId, Reader),
        (decl, subject, intent): (ActionDecl, EntityId, IntentDigest),
        proof: Option<&FreshAuthProof>,
    ) -> Result<Self, Error> {
        core.admit(FrontDoorOp::Batch)?;
        if decl.effect() == EffectPosture::ExternalEffect && core.speculative(branch)? {
            return Err(Error::SpeculativeEffect {
                action: decl.name(),
            });
        }
        let admission = match decl.fresh_auth_policy() {
            None => None,
            Some(_) => {
                let policy = (core.config.action_policy(decl.name()))
                    .ok_or(Error::StepUpRequired(subject))?;
                let needed = Rights::of(&[Ability::Write]);
                let step = StepUp {
                    policy,
                    intent,
                    needed,
                };
                let view = core.open_view(branch, super::writer(actor), None)?.view;
                match view.step_up(subject, step, proof)? {
                    FreshAuthDecision::Allowed(admission) => Some(admission),
                    FreshAuthDecision::Denied(_) => return Err(Error::StepUpRequired(subject)),
                }
            }
        };
        Ok(Self {
            decl,
            subject,
            admission,
        })
    }

    pub(crate) fn decl(&self) -> &ActionDecl {
        &self.decl
    }

    /// Spends the admitted proof in `tx`, so it is spent exactly when the
    /// action commits; a proof spent meanwhile refuses as missing.
    pub(crate) fn spend(&self, tx: &mut Tx, principal: EntityId) -> Result<(), Error> {
        let Some(admission) = self.admission else {
            return Ok(());
        };
        match tx.spend_fresh_auth(principal, admission) {
            Ok(()) => Ok(()),
            Err(worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused {
                ..
            })) => Err(Error::StepUpRequired(self.subject)),
            Err(other) => Err(other.into()),
        }
    }
}

/// Refuses a write action `decl` does not declare.
pub(crate) fn confine<P>(decl: &ActionDecl, write: &Write<'_, P>) -> Result<(), Error> {
    let declared = decl.written();
    let mut wrote = (write.log.changes.iter().map(|(entity, _)| *entity))
        .chain(write.log.homes.iter().copied());
    match wrote.find(|entity| !declared.contains(entity)) {
        Some(wrote) => Err(Error::UndeclaredWrite {
            action: decl.name(),
            wrote,
        }),
        None => Ok(()),
    }
}
