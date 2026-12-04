//! Admit the next discovered source at the same C as the applied prefix.
use super::super::authored_edit::{
    AuthoredEditStageContext, AuthoredStageImage, CapturedAuthoredEditStage,
};
use super::*;
use crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_relational::facade::{
    history::RelationalDescriptiveTouchGraph, runtime::RelationalPinnedRead,
};

impl<S: ApplicationSchema> CoupledApplicationAssembly<'_, '_, '_, S> {
    pub(super) fn discover_authored_stage(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        before: &RelationalPinnedRead,
        reading_basis: &WorthQueryApplicationReadObservation,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
        ordinal: usize,
        authored_touches: Option<&RelationalDescriptiveTouchGraph>,
    ) -> Result<Option<CapturedAuthoredEditStage<S>>, CoupledSourceReadStop> {
        let Some(discover) = self
            .all_stage_captures()
            .first()
            .and_then(|prefix| prefix.discovery.as_ref())
        else {
            return Ok(None);
        };
        let context = AuthoredEditStageContext {
            phase: self.phase,
            application: self.application,
            outer_application: self.outer_application,
        };
        candidate.require_current_discovery_basis()?;
        let pin = candidate.pin_source(execution)?;
        let discovered = discover(
            &context,
            AuthoredStageImage {
                before,
                reading_basis,
                applied: &pin,
                authored_touches,
            },
            ordinal,
        );
        candidate.require_current_discovery_basis()?;
        let stage = discovered?;
        if let Some(stage) = &stage {
            if &stage.before != self.before.observation() || stage.identity.ordinal() != ordinal {
                return Err(WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
                        ordinal,
                        binding: stage.binding,
                    },
                    "the discovered writer was not admitted at the envelope's C basis",
                )
                .into());
            }
            self.application
                .runtime
                .primary_provider
                .graph_ref()
                .with_runtime(execution, |runtime| {
                    candidate.admit_next_authored_stage(runtime, execution, stage.source)
                })?;
        }
        Ok(stage)
    }
}
