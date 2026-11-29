//! Authenticated issuer revocation through the ordinary production candidate owner.
use bank_domain::schema::*;
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};
pub struct ProgramDeploymentRevocationHandler;

impl OperationHandler<BankSchema, ProgramDeploymentRevocationBinding>
    for ProgramDeploymentRevocationHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &ProgramDeploymentRevocationInput,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, ProgramDeploymentRevocationBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<BankSchema, ProgramDeploymentGrant>,
        HandlerFailure<ProgramDeploymentRevocationDenial>,
    > {
        let grant =
            match reader.resolve_entity(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantIdentity as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantIdentity",
                ),
                input.grant_identity.clone(),
            ) {
                Ok(grant) => grant,
                Err(error) => return Err(HandlerFailure::Execution(error)),
            };
        match reader.field(
            &grant,
            select_field::<_, _, _, <ProgramDeploymentGrantStatus as RecordSelection>::Value, _, _>(
                DeploymentRecords,
                ProgramDeploymentGrant,
                ProgramDeploymentGrantFacts,
                "ProgramDeploymentGrantStatus",
            ),
        ) {
            Ok(Some(current)) if current == "revoked" => {
                return Err(HandlerFailure::Domain(
                    ProgramDeploymentRevocationDenial::Unchanged,
                ))
            }
            Ok(_) => {}
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&grant) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        _input: &ProgramDeploymentRevocationInput,
        target: WorthQueryInvariantMutationTarget<BankSchema, ProgramDeploymentGrant>,
        writer: &mut CandidateWriter<'_, BankSchema, ProgramDeploymentRevocationBinding>,
    ) -> Result<ProgramDeploymentRevocationChanged, HandlerFailure<ProgramDeploymentRevocationDenial>>
    {
        let grant = match writer.projected_entity(&target) {
            Ok(grant) => grant,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        if let Err(error) = writer.write_field(
            &grant,
            select_field::<_, _, _, <ProgramDeploymentGrantStatus as RecordSelection>::Value, _, _>(
                DeploymentRecords,
                ProgramDeploymentGrant,
                ProgramDeploymentGrantFacts,
                "ProgramDeploymentGrantStatus",
            ),
            "revoked".to_owned(),
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(ProgramDeploymentRevocationChanged)
    }
}
