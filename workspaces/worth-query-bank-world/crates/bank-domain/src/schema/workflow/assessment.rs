use crate::schema::{PaymentIdentity, PaymentRecords, PaymentState};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{worth_query_operation, worth_query_structured_value_binding};

use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationOutputDemand, WorthQueryApplicationProducerProvider,
        WorthQueryProducerApplicability, WorthQueryProducerLifecyclePosture,
        WorthQueryProducerOutputFamily, WorthQueryUndeclaredProducerDenial,
        WorthQueryWorkflowAssessmentOutputFamily, WorthQueryWorkflowAssessmentPosture,
    },
    declaration::{
        application_operation::{
            ApplicationMutationBinding, ApplicationMutationFieldScope, ApplicationMutationIntent,
            ApplicationMutationOutputContract, ApplicationMutationOutputRoleDescriptor,
            ApplicationMutationOutputRoleFamilyDescriptor, ApplicationQueryMutationSource,
            WorthQueryApplicationDeclaredOutputRole, WorthQueryApplicationOutputRole,
            WorthQueryExactlyOneOutput, WorthQueryPreserveOutput,
        },
        application_schema::{ApplicationPrincipalBindingRef, ApplicationSchemaDeclarationBuilder},
    },
};

use crate::{
    model::{BankPrincipalId, PaymentId},
    proposals::BankIdempotencyKey,
    queries::{PaymentDetailQuery, PaymentDetailQueryBinding, PaymentDetailRequest},
    reads::PaymentSummary,
    schema::{
        BankPrincipalBinding, BankPrincipalIdBinding, BankSchema, ExternalPrincipalMapping,
        PaymentIdentityField, PaymentIntent, PaymentStatus, PaymentStatusField, Principal,
    },
};

const INITIAL: WorthQueryProducerApplicability = WorthQueryProducerApplicability::new(
    "approved-payment-assessment",
    WorthQueryProducerLifecyclePosture::Initial,
);
const PRESERVE: WorthQueryProducerApplicability = WorthQueryProducerApplicability::new(
    "approved-payment-assessment",
    WorthQueryProducerLifecyclePosture::Preserve,
);
const APPLICABILITY: &[WorthQueryProducerApplicability] = &[INITIAL, PRESERVE];

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ApprovedPaymentAssessmentInput {
    pub payment: PaymentId,
    pub status: PaymentStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApprovedPaymentAssessmentPublished {
    pub status: PaymentStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApprovedPaymentAssessmentDenial {
    SourceChanged,
}

worth_query_structured_value_binding!(pub ApprovedPaymentAssessmentInputBinding for ApprovedPaymentAssessmentInput { identity: "worth.bank.approved-payment-assessment.input.v1" });
worth_query_structured_value_binding!(pub ApprovedPaymentAssessmentPublishedBinding for ApprovedPaymentAssessmentPublished { identity: "worth.bank.approved-payment-assessment.published.v1" });
worth_query_structured_value_binding!(pub ApprovedPaymentAssessmentDenialBinding for ApprovedPaymentAssessmentDenial { identity: "worth.bank.approved-payment-assessment.denial.v1" });

worth_query_operation!(pub PublishApprovedPaymentAssessment for BankSchema, input ApprovedPaymentAssessmentInputBinding;
    reads [PaymentIntent];
);
impl worth_query_decl::facade::application_schema::ApplicationOperationAuthorization<BankSchema>
    for PublishApprovedPaymentAssessment
{
    type Mode = worth_query_decl::facade::application_schema::PrincipalOnly;
}

pub struct ApprovedPaymentAssessmentOutputs;

/// The approved payment an assessment preserves.
pub struct ApprovedPaymentAssessmentOutput;

impl WorthQueryApplicationOutputRole for ApprovedPaymentAssessmentOutput {
    type Schema = BankSchema;
    type Contract = ApprovedPaymentAssessmentOutputs;
    type Entity = PaymentIntent;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "assessment";
}

impl ApplicationMutationOutputContract<BankSchema> for ApprovedPaymentAssessmentOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[
        <ApprovedPaymentAssessmentOutput as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
    ];
    const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] = &[];
}

pub struct ApprovedPaymentAssessmentBinding;
type AssessmentScope = ApplicationMutationFieldScope<PaymentIdentityField>;

impl ApplicationMutationBinding<BankSchema> for ApprovedPaymentAssessmentBinding {
    type Input = ApprovedPaymentAssessmentInput;
    type InputBinding = ApprovedPaymentAssessmentInputBinding;
    type Result = ApprovedPaymentAssessmentPublished;
    type ResultBinding = ApprovedPaymentAssessmentPublishedBinding;
    type IdempotencyKey = BankIdempotencyKey;
    type Operation = PublishApprovedPaymentAssessment;
    type Decision = worth_query_host::facade::primary_graph::WorthQueryInvariantMutationTarget<
        BankSchema,
        PaymentIntent,
    >;
    type Denial = ApprovedPaymentAssessmentDenial;
    type DenialBinding = ApprovedPaymentAssessmentDenialBinding;
    type Output = ApprovedPaymentAssessmentOutputs;
    type ScopeBinding = AssessmentScope;
    type PrincipalBinding = BankPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = BankPrincipalId;
    type PrincipalIdentityBinding = BankPrincipalIdBinding;
    type SourceExpectation = ApplicationQueryMutationSource<PaymentDetailQuery>;

    const IDENTITY: &'static str = "worth.bank.approved-payment-assessment.binding.v1";
    const HANDLER_IDENTITY: &'static str = "worth.bank.approved-payment-assessment.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.bank.approved-payment-assessment.command.v1";

    fn scope_field() -> PaymentIdentityField {
        select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
            PaymentRecords,
            PaymentIntent,
            PaymentIdentity,
            "PaymentIdentityField",
        )
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        BankSchema,
        BankPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        BankPrincipalId,
        BankPrincipalIdBinding,
    > {
        BankPrincipalBinding::reference()
    }
}

impl ApplicationMutationIntent<BankSchema> for ApprovedPaymentAssessmentInput {
    type Binding = ApprovedPaymentAssessmentBinding;

    fn input(&self) -> &Self {
        self
    }

    fn scope_binding(&self) -> AssessmentScope {
        AssessmentScope::new(
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
            self.payment,
        )
    }
}

pub struct ApprovedPaymentAssessmentOutputFamily;

impl WorthQueryProducerOutputFamily<BankSchema> for ApprovedPaymentAssessmentOutputFamily {
    type Source = PaymentDetailQueryBinding;
    type Entity = PaymentIntent;
    const IDENTITY: &'static str = "worth.bank.approved-payment-assessment.output.v1";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = APPLICABILITY;

    fn profile_kind(_: &PaymentSummary) -> &'static str {
        "approved-payment-assessment"
    }
}

impl WorthQueryWorkflowAssessmentOutputFamily<BankSchema>
    for ApprovedPaymentAssessmentOutputFamily
{
    fn assessment_posture(row: &PaymentSummary) -> WorthQueryWorkflowAssessmentPosture {
        if row.status() == PaymentStatus::ApprovalRequired {
            WorthQueryWorkflowAssessmentPosture::Passing
        } else {
            WorthQueryWorkflowAssessmentPosture::Failing
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovedPaymentAssessmentDemand {
    #[serde(deserialize_with = "crate::schema::payment_input_identity::payment_identity")]
    payment: PaymentId,
}

impl ApprovedPaymentAssessmentDemand {
    pub const fn new(payment: PaymentId) -> Self {
        Self { payment }
    }
}

impl WorthQueryApplicationOutputDemand<BankSchema> for ApprovedPaymentAssessmentDemand {
    type OutputFamily = ApprovedPaymentAssessmentOutputFamily;

    fn source_intent(&self) -> PaymentDetailRequest {
        PaymentDetailRequest::new(self.payment)
    }
}

#[derive(worth_query_decl::facade::WorthQueryProducer)]
#[worth_query(
    schema = BankSchema,
    identity = "worth.bank.approved-payment-assessment.producer.v1",
    operation = ApprovedPaymentAssessmentBinding,
    family = ApprovedPaymentAssessmentOutputFamily,
    provider = ApprovedPaymentAssessmentProvider,
    role = ApprovedPaymentAssessmentOutput,
    applicability = APPLICABILITY,
    reuse = "exact-source",
)]
pub struct ApprovedPaymentAssessmentProducer;
pub struct ApprovedPaymentAssessmentProvider;

impl WorthQueryApplicationProducerProvider<BankSchema, ApprovedPaymentAssessmentProducer>
    for ApprovedPaymentAssessmentProvider
{
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "worth.bank.approved-payment-assessment.provider.v1";

    fn operation_input(&self, source: &PaymentSummary) -> ApprovedPaymentAssessmentInput {
        ApprovedPaymentAssessmentInput {
            payment: source.id(),
            status: source.status(),
        }
    }

    fn idempotency_key(
        &self,
        _: &PaymentSummary,
        source_identity: &[u8; 32],
    ) -> BankIdempotencyKey {
        let mut value = "approved-payment-assessment:".to_owned();
        for byte in source_identity {
            use std::fmt::Write as _;
            write!(value, "{byte:02x}").expect("writing into a string cannot fail");
        }
        BankIdempotencyKey::new(value).expect("assessment identity fits the bank key contract")
    }
}

pub(crate) fn install_approved_payment_assessment(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation(
            PublishApprovedPaymentAssessment::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_requires_principal(PublishApprovedPaymentAssessment::reference())
        .operation_projection_work_budget(PublishApprovedPaymentAssessment::reference(), 1_024)
        .operation_read_field(
            PublishApprovedPaymentAssessment::reference(),
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
        )
        .operation_read_field(
            PublishApprovedPaymentAssessment::reference(),
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
        )
        .application_mutation_binding::<ApprovedPaymentAssessmentBinding>()
}
