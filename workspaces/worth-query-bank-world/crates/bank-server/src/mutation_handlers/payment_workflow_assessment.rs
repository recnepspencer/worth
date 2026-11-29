use bank_domain::schema::{
    ApprovedPaymentAssessmentBinding, ApprovedPaymentAssessmentDenial,
    ApprovedPaymentAssessmentInput, ApprovedPaymentAssessmentOutput,
    ApprovedPaymentAssessmentPublished, BankSchema, PaymentIdentityField, PaymentIntent,
    PaymentStatusField,
};
use bank_domain::schema::{PaymentIdentity, PaymentRecords, PaymentState};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};

pub(crate) struct ApprovedPaymentAssessmentHandler;

impl OperationHandler<BankSchema, ApprovedPaymentAssessmentBinding>
    for ApprovedPaymentAssessmentHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &ApprovedPaymentAssessmentInput,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, ApprovedPaymentAssessmentBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<BankSchema, PaymentIntent>,
        HandlerFailure<ApprovedPaymentAssessmentDenial>,
    > {
        let payment = match reader.resolve_entity(
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
            input.payment,
        ) {
            Ok(payment) => payment,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &payment,
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
        ) {
            Ok(Some(status)) if status == input.status => {}
            Ok(_) => {
                return Err(HandlerFailure::Domain(
                    ApprovedPaymentAssessmentDenial::SourceChanged,
                ))
            }
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&payment) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &ApprovedPaymentAssessmentInput,
        target: WorthQueryInvariantMutationTarget<BankSchema, PaymentIntent>,
        writer: &mut CandidateWriter<'_, BankSchema, ApprovedPaymentAssessmentBinding>,
    ) -> Result<ApprovedPaymentAssessmentPublished, HandlerFailure<ApprovedPaymentAssessmentDenial>>
    {
        let payment = match writer.projected_entity(&target) {
            Ok(payment) => payment,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        if let Err(error) = writer.preserve_output::<ApprovedPaymentAssessmentOutput>(&payment) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(ApprovedPaymentAssessmentPublished {
            status: input.status,
        })
    }
}
