//! Installed case producers are shared by every session of this Home.
//! A proposal never supplies code, permissions or a publisher identity.
use super::{Core, Recipes};
use crate::Error;
use std::{collections::BTreeMap, sync::Arc};
use worth_id::EntityId;
use worth_query_decl::{lowering::ActionDecl, ProgramDecl};
use worth_relational::{ActionPlan, CaseReview, ReadView};
use worth_value::{encode_column, Value};

pub type CaseProducer = Arc<
    dyn Fn(
            &Arc<Core>,
            &ReadView,
            ActionPlan,
            &[Option<Value>],
            Option<&mut worth_relational::Tx>,
        ) -> Result<CaseReview, Error>
        + Send
        + Sync,
>;

#[derive(Default, Clone)]
// v2-guard: plain-data
pub struct Cases {
    pub producers: BTreeMap<&'static str, (ActionDecl, CaseProducer)>,
    pub invalid: Option<&'static str>,
}

/// The code this home answers questions and approval cases with.
#[derive(Default, Clone)]
// v2-guard: plain-data
pub struct Installed {
    pub answers: super::AnswerChecks,
    pub cases: Cases,
    pub recipes: Recipes,
}

impl Installed {
    /// Refuses `program` unless each question and case it declares has
    /// exactly one implementation here.
    pub fn admit(&mut self, program: &ProgramDecl) -> Result<(), Error> {
        self.cases.admit(program)?;
        self.answers.admit(program)?;
        self.recipes.admit(program)
    }
}

impl Cases {
    fn admit(&self, program: &ProgramDecl) -> Result<(), Error> {
        if let Some(name) = self.invalid {
            return Err(Error::unsupported(
                name,
                "duplicate or mismatched approval case",
            ));
        }
        for action in program.parts().actions {
            if action.approval_case().is_some()
                && self
                    .producers
                    .get(action.name())
                    .is_none_or(|(decl, _)| decl != action)
            {
                return Err(Error::unsupported(
                    action.name(),
                    "missing or mismatched approval case producer",
                ));
            }
        }
        Ok(())
    }
}

impl Core {
    pub fn bind_action(
        &self,
        decl: ActionDecl,
        subject: EntityId,
        input: worth_authz::IntentDigest,
    ) -> Result<ActionPlan, Error> {
        if let Some((entity, expected)) = decl.approval_subject()
            && subject.table() != expected
        {
            return Err(worth_query_decl::Error::WrongTable {
                entity,
                expected,
                found: subject.table(),
            }
            .into());
        }
        let rule = decl.approval_rule().ok_or(Error::unsupported(
            decl.name(),
            "the action declares no quorum",
        ))?;
        Ok(ActionPlan::new(
            decl.name(),
            decl.version(),
            subject,
            *input.as_bytes(),
            (self.lowered).approval(&rule, self.program.parts().entities)?,
        )
        .requiring_fresh_auth(decl.fresh_auth_policy().is_some()))
    }

    pub fn evaluate_case(
        self: &Arc<Self>,
        view: &ReadView,
        action: ActionPlan,
        slots: &[Option<Value>],
        seal: Option<&mut worth_relational::Tx>,
    ) -> Result<CaseReview, Error> {
        let (_, produce) = self.installed.cases.producers.get(action.name()).ok_or(
            worth_relational::Error::StalePlan(worth_relational::StalePlanReason::EvidenceChanged),
        )?;
        produce(self, view, action, slots, seal)
    }

    pub fn refresh_case(
        self: &Arc<Self>,
        view: &ReadView,
        prior: &CaseReview,
        seal: Option<&mut worth_relational::Tx>,
    ) -> Result<CaseReview, Error> {
        // Re-evaluation can lose an expired input and report changed evidence.
        // The reviewed deadline itself tells us why this approval is stale.
        if prior
            .deadline()
            .is_some_and(|end| view.audience().at() >= end)
        {
            return Err(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::Expired,
            )
            .into());
        }
        let (decl, produce) = self
            .installed
            .cases
            .producers
            .get(prior.action().name())
            .ok_or(worth_relational::Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ))?;
        let slots = prior.input();
        let action = self.bind_action(
            *decl,
            prior.action().entity(),
            crate::plan_intent(
                self.program.name(),
                *decl,
                prior.action().entity(),
                encode_column(&slots.to_vec())?.as_bytes(),
                None,
                None,
            ),
        )?;
        produce(self, view, action, slots, seal)
    }
}
