//! An authored notice whose verified completion updates a document.

use std::num::NonZeroU64;

use serde::Serialize;
use worth_http::facade::HttpInboundRoute;
use worth_query_decl::facade::{
    application_schema::{fragment::Registration, *},
    worth_query_effect, WorthQueryAction,
};
use worth_query_host::facade::{
    checkpoint_recovery::{BoundaryProtocolIdentity, BoundaryProtocolVersion},
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryOperationBodyDenial, WorthQueryOperationDurableCapability,
    },
};

use super::{
    program::Documents,
    schema::{Author, ChangeOperation, Document, DocumentRow, DocumentSchema, NAMESPACE},
};

pub(crate) const PROTOCOL: &str = "worth.http.court.notice";
pub(crate) const SOURCE: &str = "document-receiver";
pub(crate) const FAMILY: &str = "document-notice";

#[derive(Clone, Debug, Serialize, WorthQueryAction)]
#[worth_query(schema = DocumentSchema, context = Author, namespace = NAMESPACE,
    input = SendNoticeInput, operation = SendNoticeOperation, binding = SendNoticeBinding,
    delivery = NoticeSent, result = UnitApplicationValueBinding, decision = (),
    member, program, principal_only, reads(Document), emits(NoticeEffect))]
pub struct SendNotice {
    #[worth_query(scope = DocumentRow::COL.document)]
    pub document: u64,
    pub revision: u64,
}

impl ApplicationExternalEffectBinding for SendNoticeInput {
    const PROTOCOL: ApplicationExternalEffectProtocol = ApplicationExternalEffectProtocol::new(
        BoundaryProtocolIdentity::new(PROTOCOL),
        BoundaryProtocolVersion::new(1),
    );
    const MAX_EXTERNAL_BYTES: u64 = 8;

    fn external_effect_bytes(input: &SendNotice) -> Vec<u8> {
        input.revision.to_be_bytes().to_vec()
    }
}

worth_query_effect!(pub NoticeEffect for DocumentSchema, payload SendNoticeInput);

pub struct NoticeEffectRegistration;

impl Registration<DocumentSchema> for NoticeEffectRegistration {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let operation = SendNoticeOperation::reference();
        let effect = NoticeEffect::reference();
        Ok(builder
            .effect(effect)
            .operation_emit(operation, effect)
            .operation_projection_work_budget(operation, 1))
    }
}

impl HttpInboundRoute<SendNoticeOperation> for Documents {}

pub struct SendNoticeHandler;

impl OperationHandler<DocumentSchema, SendNoticeBinding> for SendNoticeHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        use WorthQueryOperationDurableCapability::*;
        Some(&[ExternalEmission, ExternalDispatch, InboundCompletion])
    }

    fn decide(
        &self,
        _: &SendNotice,
        _: &mut DecisionReader<'_, '_, '_, DocumentSchema, SendNoticeBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        Ok(())
    }

    fn build_candidate(
        &self,
        notice: &SendNotice,
        _: (),
        writer: &mut CandidateWriter<'_, DocumentSchema, SendNoticeBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        writer
            .emit_external(NoticeEffect::reference(), notice.clone())
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

pub(super) fn notice_operation(
) -> ApplicationOperationDefinition<DocumentSchema, SendNoticeOperation, SendNotice> {
    SendNoticeOperation::reference()
        .definition()
        .external_effect_with_inbound(
            NoticeEffect::reference(),
            WorthQueryExternalEffectCorrelationFamily::new(FAMILY).unwrap(),
            inbound(),
        )
        .on_complete_operation::<ChangeOperation>()
        .unwrap()
        .no_aftermath()
        .finish()
}

fn inbound() -> ApplicationInboundOccurrenceBinding<NoticeEffect> {
    let positive = |value| NonZeroU64::new(value).unwrap();
    ApplicationInboundOccurrenceBinding::new(
        ApplicationInboundOccurrenceProtocol::new(
            BoundaryProtocolIdentity::new(PROTOCOL),
            BoundaryProtocolVersion::new(1),
        ),
        SOURCE,
        ApplicationInboundOccurrenceLimits {
            maximum_envelope_bytes: positive(64),
            maximum_verifier_work: positive(4096),
            maximum_payload_bytes: positive(8),
            maximum_outstanding_dispatch_provenance: positive(4),
            maximum_accepted_occurrences: positive(4),
            maximum_accepted_bytes: positive(1024),
            maximum_concurrent_publications: positive(1),
            maximum_discovery_work: positive(8),
            replay_window_milliseconds: positive(60_000),
            maximum_cleanup_work: positive(8),
        },
    )
    .unwrap()
}
