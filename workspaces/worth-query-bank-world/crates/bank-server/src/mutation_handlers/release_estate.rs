use bank_domain::schema::{
    AccountRecords, EstateCase, EstateCaseRecord, EstateRecords, Principal, PrincipalIdentity,
};
use bank_domain::{
    estate::{EstateAction, EstateCaseStatus},
    schema::{
        BankSchema, EstateCaseIdentityField, EstateCaseStatusField, EstateExecutor,
        EstateMutationDenial, EstateMutationResult, PrincipalIdentityField,
        ReleaseEstateMutationBinding,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub(crate) struct ReleaseEstateHandler;

impl OperationHandler<BankSchema, ReleaseEstateMutationBinding> for ReleaseEstateHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &EstateAction,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, ReleaseEstateMutationBinding>,
    ) -> Result<EstateAction, HandlerFailure<EstateMutationDenial>> {
        let command = match crate::estate_progression::release_estate::release_command(*input) {
            Ok(command) => command,
            Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
        };
        let estate = reader.scope().clone();
        match crate::estate_progression::release_estate::project_release_readiness(
            reader.reader(),
            &estate,
            command,
        ) {
            Ok(()) => {}
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        let executor = match reader.resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            command.executor,
        ) {
            Ok(executor) => executor,
            Err(denial) => return Err(HandlerFailure::Execution(denial)),
        };
        let relations = match reader.relations_from(EstateExecutor::reference(), &executor) {
            Ok(relations) => relations,
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        let observed = relations
            .iter()
            .filter(|relation| relation.to() == &estate)
            .count();
        if observed != 1 {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                crate::BankEstateReleaseProjectionDenial::ExecutorRelationCardinality { observed },
            )));
        }
        Ok(*input)
    }

    fn build_candidate(
        &self,
        _: &EstateAction,
        decision: EstateAction,
        candidate: &mut CandidateWriter<'_, BankSchema, ReleaseEstateMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::ReleaseEstate { estate, .. } = decision else {
            return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant));
        };
        let estate_entity = match candidate.resolve_entity(
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseIdentityField",
            ),
            estate,
        ) {
            Ok(entity) => entity,
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        if let Err(denial) = candidate.write_field(
            &estate_entity,
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseStatusField",
            ),
            EstateCaseStatus::Released,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            )));
        }
        Ok(EstateMutationResult { estate })
    }
}
