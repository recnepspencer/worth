//! Maps Query-admitted estate completions to a service mutation.
use bank_domain::schema::{DeathNoticeRecord, EstateRecords};
use std::{sync::Arc, time::Duration};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use bank_domain::{
    estate::{DeathNoticeId, DeathNoticeStatus, EstateAction},
    proposals::BankIdempotencyKey,
    schema::{
        BankSchema, DeathNotice, DeathNoticeRecordValue, DeathNoticeStatusField,
        NotifyDeathEstateOperation, VerifyDeathNotice, VerifyDeathNoticeBinding,
    },
};
use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
    },
    application_entry::WorthQueryApplicationInboundOccurrencesExt as _,
    declaration::authentication::WorthQueryExternalPrincipalIdentity,
    domain::WorthQueryInstalledApplicationOperation,
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryInboundOccurrenceVerifier, WorthQueryInboundVerifierHandle,
        WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
        WorthQueryOperationDurableCapability, WorthQueryPrimaryGraphApplicationRuntime,
    },
};

use super::BankEstateRailCompletionInstallationDenial as Denial;

worth_query_decl::facade::worth_query_principal_issuer!(BankRailCompletionIssuer);
worth_query_decl::facade::worth_query_authentication_audience!(BankRailCompletionAudience);
worth_query_decl::facade::worth_query_authentication_method!(BankRailCompletionMethod);

pub(crate) fn rail_completion_principal() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(BankRailCompletionIssuer, "estate-verification")
        .expect("fixed completion identity")
}

pub(super) fn install(
    application: &WorthQueryPrimaryGraphApplicationRuntime<BankSchema>,
    clock: WorthQueryAdmissionClock,
    operation: &WorthQueryInstalledApplicationOperation<
        BankSchema,
        NotifyDeathEstateOperation,
        EstateAction,
    >,
    verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
) -> Result<WorthQueryInboundVerifierHandle, Denial> {
    let authentication = WorthQueryLocalProcessPrincipal::new(
        rail_completion_principal(),
        BankRailCompletionAudience,
        BankRailCompletionMethod,
        Duration::from_secs(60),
    )
    .expect("fixed positive authentication lifetime")
    .admit(application.installed_schema(), clock)
    .map_err(|_| Denial::AuthenticationUnavailable)?;
    application
        .inbound_occurrences()
        .install_with_completion(operation, verifier, move |_, claims, scope| {
            // Query has matched these signed bytes to retained outbound provenance.
            let [_, notice, _] = claims.payload.as_chunks::<8>().0 else {
                return None;
            };
            if claims.payload.len() != 24 {
                return None;
            }
            let notice = DeathNoticeId::new(u64::from_be_bytes(*notice))?;
            let key = claims
                .message_identity
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let key = BankIdempotencyKey::new(key).ok()?;
            let principal = authentication.authenticate_local(scope).ok()?;
            Some((principal, VerifyDeathNotice::new(notice), key))
        })
        .map_err(Denial::Verifier)
}

pub(crate) struct VerifyDeathNoticeHandler;

impl OperationHandler<BankSchema, VerifyDeathNoticeBinding> for VerifyDeathNoticeHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &VerifyDeathNotice,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, VerifyDeathNoticeBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<BankSchema, DeathNotice>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        let identity = input.notice().ok_or_else(|| {
            HandlerFailure::Domain(WorthQueryOperationBodyDenial::InputMismatch {
                member: "notice".into(),
            })
        })?;
        let notice = reader
            .resolve_entity(
                DeathNoticeRecordValue::COL.death_notice_identity_field,
                identity,
            )
            .map_err(HandlerFailure::Execution)?;
        let status = reader
            .field(
                &notice,
                DeathNoticeRecordValue::COL.death_notice_status_field,
            )
            .map_err(HandlerFailure::Execution)?;
        if status != Some(DeathNoticeStatus::NotificationRequested) {
            return Err(HandlerFailure::Domain(
                WorthQueryOperationBodyDenial::DeclaredRequirementUnmet {
                    identity: "death-notification-requested".into(),
                },
            ));
        }
        reader
            .mutation_target(&notice)
            .map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        _: &VerifyDeathNotice,
        notice: WorthQueryInvariantMutationTarget<BankSchema, DeathNotice>,
        writer: &mut CandidateWriter<'_, BankSchema, VerifyDeathNoticeBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let notice = writer.projected_entity(&notice).map_err(execution)?;
        writer
            .write_field(
                &notice,
                select_field::<_, _, _, <DeathNoticeStatusField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    DeathNotice,
                    DeathNoticeRecord,
                    "DeathNoticeStatusField",
                ),
                DeathNoticeStatus::Verified,
            )
            .map_err(execution)
    }
}

fn execution(
    cause: impl std::error::Error + Send + Sync + 'static,
) -> HandlerFailure<WorthQueryOperationBodyDenial> {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}
