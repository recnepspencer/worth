use bank_domain::schema::{
    AccountRecords, EstateCase, EstateCaseRecord, EstateRecords, Principal, PrincipalIdentity,
};
use bank_domain::{
    estate::EstateAction,
    schema::{
        BankSchema, EstateCaseIdentityField, EstateExecutor, EstateMutationDenial,
        EstateMutationResult, PrincipalIdentityField, RecognizeEstateExecutorMutationBinding,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub(crate) struct RecognizeEstateExecutorHandler;

impl OperationHandler<BankSchema, RecognizeEstateExecutorMutationBinding>
    for RecognizeEstateExecutorHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &EstateAction,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, RecognizeEstateExecutorMutationBinding>,
    ) -> Result<EstateAction, HandlerFailure<EstateMutationDenial>> {
        let command =
            match crate::estate_progression::recognize_executor::recognition_command(*input) {
                Ok(command) => command,
                Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
            };
        let estate = reader.scope().clone();
        match crate::estate_progression::recognize_executor::project_recognition(
            reader.reader(),
            &estate,
            command,
        ) {
            Ok(()) => Ok(*input),
            Err(denial) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            ))),
        }
    }

    fn build_candidate(
        &self,
        _: &EstateAction,
        decision: EstateAction,
        candidate: &mut CandidateWriter<'_, BankSchema, RecognizeEstateExecutorMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::RecognizeExecutor {
            estate, executor, ..
        } = decision
        else {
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
        let executor_entity = match candidate.resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            executor,
        ) {
            Ok(entity) => entity,
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        if let Err(denial) = candidate.link(
            EstateExecutor::reference(),
            format!("estate-executor:{}:{}", estate.get(), executor.get()),
            &executor_entity,
            &estate_entity,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            )));
        }
        Ok(EstateMutationResult { estate })
    }
}
