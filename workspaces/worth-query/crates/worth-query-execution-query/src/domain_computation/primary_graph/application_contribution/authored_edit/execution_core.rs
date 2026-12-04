//! Shared refusal and inspection mechanics for authored mutation stages.
use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::effect_program::candidate_planning::CandidateFootprint,
    WorthQueryApplicationUncommitted,
};
use worth_relational::facade::identity::EntityId;

pub(super) struct ErasedAuthoredStageCore {
    ordinal: usize,
    binding: &'static str,
}

impl ErasedAuthoredStageCore {
    pub(super) fn new(ordinal: usize, binding: &'static str) -> Self {
        Self { ordinal, binding }
    }

    pub(super) fn refuse(&self, detail: &'static str) -> WorthQueryOutputDemandDenial {
        WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
                ordinal: self.ordinal,
                binding: self.binding,
            },
            detail,
        )
    }

    pub(super) fn stopped(
        &self,
        cause: WorthQueryApplicationCommitOutcome,
    ) -> WorthQueryOutputDemandDenial {
        let denial = self.refuse("authored stage protocol");
        match cause.landed() {
            Err(WorthQueryApplicationUncommitted::Denied(cause)) => {
                denial.with_authored_stage_cause(cause)
            }
            Err(cause) => denial.with_uncommitted(cause),
            Ok(_) => denial,
        }
    }

    pub(super) fn require_source(
        &self,
        expected: EntityId,
        admitted: EntityId,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        if admitted != expected {
            return Err(self.refuse("the admitted stage source changed before candidate execution"));
        }
        Ok(())
    }

    pub(super) fn require_footprint(
        &self,
        expected: &super::planning::Footprint,
        actual: Result<Option<CandidateFootprint>, WorthQueryApplicationAttemptDenial>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let actual = actual.map_err(|cause| {
            self.refuse("candidate footprint")
                .with_authored_stage_cause(cause)
        })?;
        if actual.as_ref() != Some(expected) {
            return Err(self.refuse("the cold candidate changed its admitted footprint"));
        }
        Ok(())
    }
}
