//! Retain whole adjacency before applying the exact declared endpoint change.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationAttemptDenial,
};
pub struct PlanarIslandCouplingHandler;

impl<S: TopologySchemaBinding> OperationHandler<S, PlanarIslandCouplingBinding<S>>
    for PlanarIslandCouplingHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &PlanarIslandCoupling,
        reader: &mut DecisionReader<'_, '_, '_, S, PlanarIslandCouplingBinding<S>>,
    ) -> Result<
        [WorthQueryInvariantMutationTarget<S, Body>; 2],
        HandlerFailure<PlanarIslandCouplingDenial>,
    > {
        if input.scope_key == input.target_key {
            return Err(HandlerFailure::Domain(
                PlanarIslandCouplingDenial::SameVertex,
            ));
        }
        let observed = (|| {
            let from = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;
            let to = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                input.target_key.clone(),
            )?;
            let adjacent = reader
                .relations_from(PlanarCoupling::reference(), &from)
                .map_err(HandlerExecutionDenial::new)?;
            let linked = adjacent.iter().any(|edge| edge.to() == &to);
            Ok((
                linked,
                [reader.mutation_target(&from)?, reader.mutation_target(&to)?],
            ))
        })();
        match observed {
            Ok((linked, _)) if linked == input.linked => Err(HandlerFailure::Domain(
                PlanarIslandCouplingDenial::AlreadyInRequestedState,
            )),
            Ok((_, targets)) => Ok(targets),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &PlanarIslandCoupling,
        targets: [WorthQueryInvariantMutationTarget<S, Body>; 2],
        writer: &mut CandidateWriter<'_, S, PlanarIslandCouplingBinding<S>>,
    ) -> Result<PlanarIslandCouplingResult, HandlerFailure<PlanarIslandCouplingDenial>> {
        let written: Result<_, WorthQueryApplicationAttemptDenial> = (|| {
            let from = writer.projected_entity(&targets[0])?;
            let to = writer.projected_entity(&targets[1])?;
            if input.linked {
                writer.link(
                    PlanarCoupling::reference(),
                    format!("island:{}:{}", input.scope_key, input.target_key),
                    &from,
                    &to,
                )?;
            } else {
                // The schema permits at most one physical edge for this pair.
                writer.unlink(PlanarCoupling::reference(), &from, &to)?;
            }
            Ok(PlanarIslandCouplingResult)
        })();
        match written {
            Ok(result) => Ok(result),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
