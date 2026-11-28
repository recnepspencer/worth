//! Real output-demand producer used by workflow assessment certification.

use super::workflow::operation_authorization;
pub use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationOutputDemand, WorthQueryApplicationProducerBinding,
        WorthQueryApplicationProducerProvider, WorthQueryProducerApplicability,
        WorthQueryProducerInvariantRequirement, WorthQueryProducerLifecyclePosture,
        WorthQueryProducerOutputFamily, WorthQueryWorkflowAssessmentOutputFamily,
        WorthQueryWorkflowAssessmentPosture,
    },
    declaration::{
        application_operation::{
            ApplicationMutationBinding, ApplicationMutationFieldScope, ApplicationMutationIntent,
            ApplicationMutationOutputContract, ApplicationMutationOutputRoleDescriptor,
            ApplicationMutationOutputRoleFamilyDescriptor, ApplicationQueryMutationSource,
            WorthQueryApplicationDeclaredOutputRole, WorthQueryApplicationOutputRole,
            WorthQueryExactlyOneOutput, WorthQueryPreserveOutput,
        },
        application_schema::{
            ApplicationPrincipalBindingRef, ApplicationSchemaDeclarationBuilder, EqualityPredicate,
            NoApplicationUnit, ReadOnly, U64ApplicationValueBinding,
        },
    },
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerResult, OperationHandler,
        WorthQueryInvariantMutationTarget,
    },
    worth_query_operation, worth_query_operation_reads, worth_query_structured_value_binding,
};

#[path = "assessment_output/ordinary.rs"]
pub mod ordinary;
pub use ordinary::{
    OrdinaryRetentionAssessmentBinding, OrdinaryRetentionAssessmentHandler,
    OrdinaryRetentionAssessmentIntent,
};

pub use super::{
    retention_entry::{DocumentRetentionQueryBinding, DocumentRetentionRead},
    schema::{
        Document, DocumentFacts, DocumentIdentityField, DocumentPrincipalBinding,
        DocumentRetentionField, DocumentRetentionQuery, DocumentRetentionRow,
        DocumentRetentionSchema, ExternalMapping, Principal,
    },
};

pub const INITIAL: WorthQueryProducerApplicability = WorthQueryProducerApplicability::new(
    "retention-assessment",
    WorthQueryProducerLifecyclePosture::Initial,
);
pub const PRESERVE: WorthQueryProducerApplicability = WorthQueryProducerApplicability::new(
    "retention-assessment",
    WorthQueryProducerLifecyclePosture::Preserve,
);
pub const APPLICABILITY: &[WorthQueryProducerApplicability] = &[INITIAL, PRESERVE];

#[path = "assessment_output/lookalike.rs"]
pub mod lookalike;
pub use lookalike::LookalikeRetentionAssessmentDemand;

#[derive(Clone, Debug, serde::Serialize)]
pub struct RetentionAssessmentInput {
    pub identity: String,
    pub retention_days: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RetentionAssessmentPublished {
    pub retention_days: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, worth_foundational::facade::WorthValue)]
pub enum RetentionAssessmentDenial {
    SourceChanged,
    NoRetentionPeriod,
}

worth_query_structured_value_binding!(pub RetentionAssessmentInputBinding for RetentionAssessmentInput {
    identity: "worth.query.certification.retention-assessment.input.v1"
});
worth_query_structured_value_binding!(pub RetentionAssessmentPublishedBinding for RetentionAssessmentPublished {
    identity: "worth.query.certification.retention-assessment.published.v1"
});
worth_query_decl::facade::worth_query_value_binding!(pub RetentionAssessmentDenialValue for RetentionAssessmentDenial {
    identity: "worth.query.certification.retention-assessment.denial-value.v1", scalar: String,
    canonical: worth_query_decl::facade::application_schema::ValueDecodeBounds::new(64, 32, 1, 2),
});
worth_query_structured_value_binding!(pub RetentionAssessmentDenialBinding for RetentionAssessmentDenial {
    identity: "worth.query.certification.retention-assessment.denial.v1"
});
worth_query_operation!(pub PublishRetentionAssessment for DocumentRetentionSchema, input RetentionAssessmentInputBinding);
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        PublishRetentionAssessment,
    > for operation_authorization::ManageOwnedDocument
{
}
worth_query_operation_reads!(PublishRetentionAssessment => [Document]);

pub struct RetentionAssessmentOutputs;

/// The assessed document every retention assessment preserves.
pub struct AssessmentOutput;

impl WorthQueryApplicationOutputRole for AssessmentOutput {
    type Schema = DocumentRetentionSchema;
    type Contract = RetentionAssessmentOutputs;
    type Entity = Document;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "assessment";
}

impl ApplicationMutationOutputContract<DocumentRetentionSchema> for RetentionAssessmentOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<AssessmentOutput as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
    const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] = &[];
}

pub struct RetentionAssessmentBinding;
pub type RetentionAssessmentScope = ApplicationMutationFieldScope<DocumentIdentityField>;

impl ApplicationMutationBinding<DocumentRetentionSchema> for RetentionAssessmentBinding {
    fn workflow_execution_requirements(
    ) -> worth_query_decl::facade::application_operation::ApplicationWorkflowExecutionRequirements
    {
        worth_query_decl::facade::application_operation::ApplicationWorkflowExecutionRequirements::not_applicable()
    }

    type Input = RetentionAssessmentInput;
    type InputBinding = RetentionAssessmentInputBinding;
    type Result = RetentionAssessmentPublished;
    type ResultBinding = RetentionAssessmentPublishedBinding;
    type IdempotencyKey = u64;
    type Operation = PublishRetentionAssessment;
    type Decision = WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>;
    type Denial = RetentionAssessmentDenial;
    type DenialBinding = RetentionAssessmentDenialBinding;
    type Output = RetentionAssessmentOutputs;
    type ScopeBinding = RetentionAssessmentScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<DocumentRetentionQuery>;

    const IDENTITY: &'static str = "worth.query.certification.retention-assessment.binding.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.retention-assessment.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.retention-assessment.command.v1";

    fn scope_field() -> DocumentIdentityField {
        DocumentIdentityField::at("DocumentIdentityField")
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DocumentRetentionSchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}

impl ApplicationMutationIntent<DocumentRetentionSchema> for RetentionAssessmentInput {
    type Binding = RetentionAssessmentBinding;

    fn input(&self) -> &Self {
        self
    }

    fn scope_binding(&self) -> RetentionAssessmentScope {
        RetentionAssessmentScope::new(
            DocumentIdentityField::at("DocumentIdentityField"),
            self.identity.clone(),
        )
    }
}

pub struct RetentionAssessmentHandler;

impl OperationHandler<DocumentRetentionSchema, RetentionAssessmentBinding>
    for RetentionAssessmentHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &RetentionAssessmentInput,
        reader: &mut DecisionReader<
            '_,
            '_,
            '_,
            DocumentRetentionSchema,
            RetentionAssessmentBinding,
        >,
    ) -> HandlerResult<
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        RetentionAssessmentDenial,
    > {
        super::retention_entry::record_assessment_decision(input.retention_days);
        let document = match reader.resolve_entity(
            DocumentIdentityField::at("DocumentIdentityField"),
            input.identity.clone(),
        ) {
            Ok(document) => document,
            Err(error) => return HandlerResult::ExecutionDenied(error),
        };
        match reader.field(
            &document,
            DocumentRetentionField::at("DocumentRetentionField"),
        ) {
            // Zero is valid source data for deferred correction, but synchronous
            // required edits must refuse atomically when it cannot be assessed.
            Ok(Some(0)) if input.retention_days == 0 => {
                return HandlerResult::DomainDenied(RetentionAssessmentDenial::NoRetentionPeriod);
            }
            Ok(Some(retention_days)) if retention_days == input.retention_days => {}
            Ok(_) => return HandlerResult::DomainDenied(RetentionAssessmentDenial::SourceChanged),
            Err(error) => return HandlerResult::ExecutionDenied(error),
        }
        match reader.mutation_target(&document) {
            Ok(target) => HandlerResult::Completed(target),
            Err(error) => HandlerResult::ExecutionDenied(error),
        }
    }

    fn build_candidate(
        &self,
        input: &RetentionAssessmentInput,
        target: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, RetentionAssessmentBinding>,
    ) -> HandlerResult<RetentionAssessmentPublished, RetentionAssessmentDenial> {
        super::retention_entry::record_assessment_candidate(input.retention_days);
        let document = match writer.projected_entity(&target) {
            Ok(document) => document,
            Err(error) => {
                return HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(error))
            }
        };
        if let Err(error) = writer.preserve_output::<AssessmentOutput>(&document) {
            return HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(error));
        }
        HandlerResult::Completed(RetentionAssessmentPublished {
            retention_days: input.retention_days,
        })
    }
}

pub struct RetentionAssessmentOutputFamily;

impl WorthQueryProducerOutputFamily<DocumentRetentionSchema> for RetentionAssessmentOutputFamily {
    type Source = DocumentRetentionQueryBinding;
    type Entity = Document;
    const IDENTITY: &'static str = "worth.query.certification.retention-assessment.output.v1";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = APPLICABILITY;

    fn profile_kind(_: &DocumentRetentionRow) -> &'static str {
        "retention-assessment"
    }
}

impl WorthQueryWorkflowAssessmentOutputFamily<DocumentRetentionSchema>
    for RetentionAssessmentOutputFamily
{
    fn assessment_posture(row: &DocumentRetentionRow) -> WorthQueryWorkflowAssessmentPosture {
        if row.retention_days == 6 {
            WorthQueryWorkflowAssessmentPosture::Failing
        } else {
            WorthQueryWorkflowAssessmentPosture::Passing
        }
    }
}

#[derive(Clone)]
pub struct RetentionAssessmentDemand {
    pub identity: String,
}

impl RetentionAssessmentDemand {
    pub fn new(identity: impl Into<String>) -> Self {
        Self {
            identity: identity.into(),
        }
    }
}

impl WorthQueryApplicationOutputDemand<DocumentRetentionSchema> for RetentionAssessmentDemand {
    type OutputFamily = RetentionAssessmentOutputFamily;

    fn source_intent(&self) -> DocumentRetentionRead {
        DocumentRetentionRead {
            identity: self.identity.clone(),
        }
    }
}

pub struct RetentionAssessmentProducer;
pub struct RetentionAssessmentProvider;

impl WorthQueryApplicationProducerBinding<DocumentRetentionSchema> for RetentionAssessmentProducer {
    type Operation = RetentionAssessmentBinding;
    type OutputFamily = RetentionAssessmentOutputFamily;
    type Provider = RetentionAssessmentProvider;
    const IDENTITY: &'static str = "worth.query.certification.retention-assessment.producer.v1";
    type OutputRole = AssessmentOutput;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
}

impl WorthQueryApplicationProducerProvider<DocumentRetentionSchema, RetentionAssessmentProducer>
    for RetentionAssessmentProvider
{
    type DenialValue = RetentionAssessmentDenialValue;
    const SEMANTIC_IDENTITY: &'static str =
        "worth.query.certification.retention-assessment.provider.v1";

    fn operation_input(&self, source: &DocumentRetentionRow) -> RetentionAssessmentInput {
        RetentionAssessmentInput {
            identity: source.identity.clone(),
            retention_days: source.retention_days,
        }
    }

    fn domain_denial_reason(&self, denial: &RetentionAssessmentDenial) -> Option<&'static str> {
        Some(match denial {
            RetentionAssessmentDenial::SourceChanged => "The source retention changed.",
            RetentionAssessmentDenial::NoRetentionPeriod => {
                "A zero-day source has no assessable retention period."
            }
        })
    }

    fn idempotency_key(&self, _: &DocumentRetentionRow, source_identity: &[u8; 32]) -> u64 {
        source_identity
            .as_chunks::<8>()
            .0
            .iter()
            .map(|chunk| u64::from_le_bytes(*chunk))
            .fold(0, u64::wrapping_add)
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    let schema = schema
        .operation(
            PublishRetentionAssessment::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(PublishRetentionAssessment::reference(), 8)
        .operation_read_field(
            PublishRetentionAssessment::reference(),
            DocumentIdentityField::at("DocumentIdentityField"),
        )
        .operation_read_field(
            PublishRetentionAssessment::reference(),
            DocumentRetentionField::at("DocumentRetentionField"),
        )
        .operation_requires_ability(
            PublishRetentionAssessment::reference(),
            operation_authorization::owner_ability(),
        )
        .application_mutation_binding::<RetentionAssessmentBinding>();
    ordinary::declare(schema)
}
