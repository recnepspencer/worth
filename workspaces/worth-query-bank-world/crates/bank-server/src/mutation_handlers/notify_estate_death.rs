use bank_domain::schema::{DeathNotice, DeathNoticeRecord, EstateRecords};
use bank_domain::{
    estate::{DeathNoticeStatus, EstateAction},
    schema::{
        BankSchema, DeathNoticeIdentityField, DeathNoticeStatusField,
        EstateDeathNotificationEffect, EstateMutationDenial, EstateMutationResult,
        NotifyEstateDeathMutationBinding,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub(crate) struct NotifyEstateDeathHandler;

impl OperationHandler<BankSchema, NotifyEstateDeathMutationBinding> for NotifyEstateDeathHandler {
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
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, NotifyEstateDeathMutationBinding>,
    ) -> Result<EstateAction, HandlerFailure<EstateMutationDenial>> {
        let command = match crate::estate_progression::notify_death::notification_command(*input) {
            Ok(command) => command,
            Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
        };
        let estate = reader.scope().clone();
        match crate::estate_progression::notify_death::project_notification(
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
        candidate: &mut CandidateWriter<'_, BankSchema, NotifyEstateDeathMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let command = match crate::estate_progression::notify_death::notification_command(decision)
        {
            Ok(command) => command,
            Err(_) => return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant)),
        };
        let notice = match candidate.resolve_entity(
            select_field::<_, _, _, <DeathNoticeIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeIdentityField",
            ),
            command.notice,
        ) {
            Ok(notice) => notice,
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        if let Err(denial) = candidate.write_field(
            &notice,
            select_field::<_, _, _, <DeathNoticeStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeStatusField",
            ),
            DeathNoticeStatus::NotificationRequested,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            )));
        }
        if let Err(denial) = candidate.emit_external(
            EstateDeathNotificationEffect::reference(),
            bank_domain::estate::EstateDeathNotificationRequest::new(
                command.estate,
                command.notice,
                command.subject,
            ),
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            )));
        }
        Ok(EstateMutationResult {
            estate: command.estate,
        })
    }
}
