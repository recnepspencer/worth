use bank_domain::schema::{EstateCase, EstateCaseRecord, EstateRecords};
use bank_domain::{
    estate::{EstateAction, EstateCaseStatus},
    schema::{
        BankSchema, EstateCaseIdentityField, EstateCaseStatusField, EstateMutationDenial,
        EstateMutationResult, OpenEstateCaseMutationBinding,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub(crate) struct OpenEstateCaseHandler;

impl OperationHandler<BankSchema, OpenEstateCaseMutationBinding> for OpenEstateCaseHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &EstateAction,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, OpenEstateCaseMutationBinding>,
    ) -> Result<EstateAction, HandlerFailure<EstateMutationDenial>> {
        let command =
            match crate::estate_progression::open_estate_case::case_opening_command(*input) {
                Ok(command) => command,
                Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
            };
        let estate = reader.scope().clone();
        match crate::estate_progression::open_estate_case::project_case_opening(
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
        candidate: &mut CandidateWriter<'_, BankSchema, OpenEstateCaseMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::OpenEstateCase { estate, .. } = decision else {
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
            EstateCaseStatus::Open,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            )));
        }
        Ok(EstateMutationResult { estate })
    }
}
