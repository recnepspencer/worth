use bank_domain::schema::{Account, AccountRecords, AccountState, Identity};
use bank_domain::{
    estate::EstateAction,
    schema::{
        AccountIdentity, AccountStatus, BankSchema, EstateMutationDenial, EstateMutationResult,
        FreezeEstateAccountMutationBinding, Status,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub(crate) struct FreezeEstateAccountHandler;

impl OperationHandler<BankSchema, FreezeEstateAccountMutationBinding>
    for FreezeEstateAccountHandler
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
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, FreezeEstateAccountMutationBinding>,
    ) -> Result<EstateAction, HandlerFailure<EstateMutationDenial>> {
        let account =
            match crate::estate_progression::freeze_account::freeze_command_account(*input) {
                Ok(account) => account,
                Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
            };
        let estate = reader.scope().clone();
        match crate::estate_progression::freeze_account::project_freeze_account(
            reader.reader(),
            &estate,
            account,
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
        candidate: &mut CandidateWriter<'_, BankSchema, FreezeEstateAccountMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::FreezeAccount { estate, account } = decision else {
            return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant));
        };
        let account = match candidate.resolve_entity(
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
            account,
        ) {
            Ok(account) => account,
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        if let Err(denial) = candidate.write_field(
            &account,
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
            AccountStatus::Frozen,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            )));
        }
        Ok(EstateMutationResult { estate })
    }
}
