use bank_domain::{
    estate::EstateAction,
    schema::{
        BankSchema, EstateDeathNotificationEffect, EstateMutationDenial, EstateMutationResult,
        RetransmitEstateDeathNoticeMutationBinding,
    },
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub(crate) struct RetransmitEstateDeathNoticeHandler;

impl OperationHandler<BankSchema, RetransmitEstateDeathNoticeMutationBinding>
    for RetransmitEstateDeathNoticeHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[
            Capability::RelationalMutation,
            Capability::ExternalEmission,
            Capability::ExternalDispatch,
            Capability::InboundCompletion,
        ])
    }

    fn decide(
        &self,
        input: &EstateAction,
        reader: &mut DecisionReader<
            '_,
            '_,
            '_,
            BankSchema,
            RetransmitEstateDeathNoticeMutationBinding,
        >,
    ) -> Result<EstateAction, HandlerFailure<EstateMutationDenial>> {
        let command =
            match crate::estate_progression::retransmit_death_notice::retransmit_command(*input) {
                Ok(command) => command,
                Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
            };
        let estate = reader.scope().clone();
        match crate::estate_progression::retransmit_death_notice::project_retransmit(
            reader.reader(),
            &estate,
            command,
        ) {
            Ok(()) => Ok(*input),
            Err(denial) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(denial))),
        }
    }

    fn build_candidate(
        &self,
        _: &EstateAction,
        decision: EstateAction,
        candidate: &mut CandidateWriter<'_, BankSchema, RetransmitEstateDeathNoticeMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::RetransmitDeathNotice {
            estate,
            notice,
            subject,
        } = decision
        else {
            return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant));
        };
        if let Err(denial) = candidate.emit_external(
            EstateDeathNotificationEffect::reference(),
            bank_domain::estate::EstateDeathNotificationRequest::new(estate, notice, subject),
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(denial)));
        }
        Ok(EstateMutationResult { estate })
    }
}
