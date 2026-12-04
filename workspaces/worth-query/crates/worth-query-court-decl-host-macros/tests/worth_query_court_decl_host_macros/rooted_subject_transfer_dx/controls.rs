//! Workflow control operations (site-scoped `Publish` and dossier-scoped
//! rooted `Start`, `Propose`, `SubjectRead`, `DefinitionRead`).
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_capability::*;
use worth_query_decl::facade::application_operation::*;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{
    worth_query_capability, worth_query_operation, worth_query_structured_value_binding,
    worth_query_workflow_read_binding,
};

use super::enroll::{EnrollDossier, EnrollDossierOp};
use super::grants::{self, *};
use super::schema::*;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SiteControl {
    pub site: String,
}

worth_query_structured_value_binding!(pub SiteControlInput for SiteControl {
    identity: "rooted-subject-transfer.dx.site-control.input.v1"
});

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DossierSubject {
    pub site: String,
    pub dossier: String,
}

worth_query_structured_value_binding!(pub DossierSubjectInput for DossierSubject {
    identity: "rooted-subject-transfer.dx.dossier-subject.input.v1"
});

type ContextBinding = <Desktop as ApplicationBindingContext<TransferSchema>>::PrincipalBinding;
type ContextMapping = <Desktop as ApplicationBindingContext<TransferSchema>>::Mapping;
type ContextPrincipal = <Desktop as ApplicationBindingContext<TransferSchema>>::Principal;
type ContextIdentity = <Desktop as ApplicationBindingContext<TransferSchema>>::PrincipalIdentity;
type ContextIdentityBinding =
    <Desktop as ApplicationBindingContext<TransferSchema>>::PrincipalIdentityBinding;

worth_query_operation!(pub PublishOp for TransferSchema, input SiteControlInput);

pub struct PublishBinding;
impl ApplicationMutationBinding<TransferSchema> for PublishBinding {
    type Input = SiteControl;
    type InputBinding = SiteControlInput;
    type Result = ();
    type ResultBinding = UnitApplicationValueBinding;
    type IdempotencyKey = u64;
    type Operation = PublishOp;
    type Decision = ();
    type Denial = <BodyDenial as ApplicationStructuredValueBinding>::Value;
    type DenialBinding = BodyDenial;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<
        <SiteRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
            {
                ::worth_query_decl::facade::application_schema::fragment::column_member("site_code")
            },
        >>::Selector,
    >;
    type PrincipalBinding = ContextBinding;
    type Mapping = ContextMapping;
    type Principal = ContextPrincipal;
    type PrincipalIdentity = ContextIdentity;
    type PrincipalIdentityBinding = ContextIdentityBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "rooted-subject-transfer.dx.publish.binding.v1";
    const HANDLER_IDENTITY: &'static str = "rooted-subject-transfer.dx.publish.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "rooted-subject-transfer.dx.publish.key.v1";
    const WORKFLOW_POSTURE: WorkflowPosture<TransferSchema> = WorkflowPosture::Control;

    fn scope_field() -> <SiteRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ ::worth_query_decl::facade::application_schema::fragment::column_member("site_code") }>>::Selector{
        SiteRow::COL.site_code
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        TransferSchema,
        ContextBinding,
        ContextMapping,
        ContextPrincipal,
        ContextIdentity,
        ContextIdentityBinding,
    > {
        <Desktop as ApplicationBindingContext<TransferSchema>>::principal_binding()
    }
}
impl ApplicationMutationAdmissionBinding<TransferSchema> for PublishBinding {
    type Admission = ApplicationCapabilityAdmission<PublishCapability>;
}
impl ApplicationCapabilityMutationBinding<TransferSchema> for PublishBinding {
    type Capability = PublishCapability;
}
impl ApplicationCapabilityRequest<TransferSchema, PublishCapability> for SiteControl {
    type Scope = Site;
    type Context = SiteWorkflowContext;
    fn capability_request(
        &self,
    ) -> Result<SiteProjection, ApplicationCapabilityRequestProjectionDenial> {
        grants::site_request(&self.site, PUBLISH)
    }
}

#[derive(Clone, Debug)]
pub struct PublishIntent(pub SiteControl);
impl ApplicationMutationIntent<TransferSchema> for PublishIntent {
    type Binding = PublishBinding;
    fn input(&self) -> &SiteControl {
        &self.0
    }
    fn scope_binding(
        &self,
    ) -> ApplicationMutationFieldScope<
        <SiteRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
            {
                ::worth_query_decl::facade::application_schema::fragment::column_member("site_code")
            },
        >>::Selector,
    > {
        ApplicationMutationFieldScope::new(SiteRow::COL.site_code, self.0.site.clone())
    }
}

pub trait DossierAction: ApplicationCapabilityMarkerIdentity<Schema = TransferSchema> {
    const ACTION: &'static str;
}

impl<C: DossierAction> ApplicationCapabilityRequest<TransferSchema, C> for DossierSubject {
    type Scope = Dossier;
    type Context = SiteWorkflowContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<TransferSchema, Dossier, SiteWorkflowContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        let dossier = ApplicationCapabilityEntitySelector::new(
            DossierRow::COL.dossier_id,
            encoded(&self.dossier),
        )?;
        let site =
            ApplicationCapabilityEntitySelector::new(SiteRow::COL.site_code, encoded(&self.site))?;
        Ok(ApplicationCapabilityRequestProjection::new(
            dossier,
            encoded(C::ACTION),
            encoded(PURPOSE),
            ApplicationCapabilityRequestContext::new(SiteWorkflowContext::reference())
                .entity(SubjectSite::reference(), site),
        ))
    }
}

macro_rules! dossier_control {
    ($Operation:ident, $Binding:ident, $Capability:ident, $action:expr, $name:literal $(, $Intent:ident)?) => {
        worth_query_capability!(pub $Capability in TransferSchema);
        worth_query_operation!(pub $Operation for TransferSchema, input DossierSubjectInput);
        impl DossierAction for $Capability {
            const ACTION: &'static str = $action;
        }
        pub struct $Binding;
        impl ApplicationMutationBinding<TransferSchema> for $Binding {
            type Input = DossierSubject;
            type InputBinding = DossierSubjectInput;
            type Result = ();
            type ResultBinding = UnitApplicationValueBinding;
            type IdempotencyKey = u64;
            type Operation = $Operation;
            type Decision = ();
            type Denial = <BodyDenial as ApplicationStructuredValueBinding>::Value;
            type DenialBinding = BodyDenial;
            type Output = NoApplicationMutationOutputs;
            type ScopeBinding = ApplicationMutationFieldScope<<DossierRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ ::worth_query_decl::facade::application_schema::fragment::column_member("dossier_id") }>>::Selector>;
            type PrincipalBinding = ContextBinding;
            type Mapping = ContextMapping;
            type Principal = ContextPrincipal;
            type PrincipalIdentity = ContextIdentity;
            type PrincipalIdentityBinding = ContextIdentityBinding;
            type SourceExpectation = NoApplicationMutationSource;

            const IDENTITY: &'static str =
                concat!("rooted-subject-transfer.dx.", $name, ".binding.v1");
            const HANDLER_IDENTITY: &'static str =
                concat!("rooted-subject-transfer.dx.", $name, ".handler.v1");
            const IDEMPOTENCY_IDENTITY: &'static str =
                concat!("rooted-subject-transfer.dx.", $name, ".key.v1");
            const WORKFLOW_POSTURE: WorkflowPosture<TransferSchema> = WorkflowPosture::Control;

            fn scope_field() -> <DossierRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ ::worth_query_decl::facade::application_schema::fragment::column_member("dossier_id") }>>::Selector {
                DossierRow::COL.dossier_id
            }
            fn principal_binding() -> ApplicationPrincipalBindingRef<
                TransferSchema,
                ContextBinding,
                ContextMapping,
                ContextPrincipal,
                ContextIdentity,
                ContextIdentityBinding,
            > {
                <Desktop as ApplicationBindingContext<TransferSchema>>::principal_binding()
            }
        }
        impl ApplicationMutationAdmissionBinding<TransferSchema> for $Binding {
            type Admission = ApplicationCapabilityAdmission<$Capability>;
        }
        impl ApplicationCapabilityMutationBinding<TransferSchema> for $Binding {
            type Capability = $Capability;
        }
        $(
        #[derive(Clone, Debug)]
        pub struct $Intent(pub DossierSubject);
        impl ApplicationMutationIntent<TransferSchema> for $Intent {
            type Binding = $Binding;
            fn input(&self) -> &DossierSubject {
                &self.0
            }
            fn scope_binding(&self) -> ApplicationMutationFieldScope<<DossierRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ ::worth_query_decl::facade::application_schema::fragment::column_member("dossier_id") }>>::Selector> {
                ApplicationMutationFieldScope::new(
                    DossierRow::COL.dossier_id,
                    self.0.dossier.clone(),
                )
            }
        }
        )?
    };
}

dossier_control!(
    StartOp,
    StartBinding,
    StartCapability,
    START,
    "start",
    StartIntent
);
dossier_control!(
    ProposeOp,
    ProposeBinding,
    ProposeCapability,
    PROPOSE,
    "propose"
);
dossier_control!(
    AdvanceOp,
    AdvanceBinding,
    AdvanceCapability,
    ADVANCE,
    "advance"
);
worth_query_capability!(pub SubjectReadCapability in TransferSchema);
worth_query_capability!(pub DefinitionReadCapability in TransferSchema);
worth_query_operation!(pub SubjectReadOp for TransferSchema, input DossierSubjectInput);
worth_query_operation!(pub DefinitionReadOp for TransferSchema, input SiteControlInput);

impl DossierAction for SubjectReadCapability {
    const ACTION: &'static str = READ_SUBJECT;
}
impl ApplicationCapabilityRequest<TransferSchema, DefinitionReadCapability> for SiteControl {
    type Scope = Site;
    type Context = SiteWorkflowContext;
    fn capability_request(
        &self,
    ) -> Result<SiteProjection, ApplicationCapabilityRequestProjectionDenial> {
        grants::site_request(&self.site, READ_DEFINITION)
    }
}

worth_query_workflow_read_binding!(pub SubjectRead in TransferSchema {
    identity: "rooted-subject-transfer.dx.subject-read.v1",
    capability: SubjectReadCapability,
    operation: SubjectReadOp,
    binding_context: Desktop,
});
worth_query_workflow_read_binding!(pub DefinitionRead in TransferSchema {
    identity: "rooted-subject-transfer.dx.definition-read.v1",
    capability: DefinitionReadCapability,
    operation: DefinitionReadOp,
    binding_context: Desktop,
});

fn dossier_op<Op, Binding>(
    schema: ApplicationSchemaDeclarationBuilder<TransferSchema>,
    op: ApplicationOperationRef<TransferSchema, Op, DossierSubject>,
) -> ApplicationSchemaDeclarationBuilder<TransferSchema>
where
    Op: ApplicationOperationMarkerIdentity<TransferSchema, InputBinding = DossierSubjectInput>
        + 'static,
    Binding: ApplicationMutationBinding<TransferSchema>,
{
    schema
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 128)
        .operation_read_field(op, SiteRow::COL.site_code)
        .operation_read_field(op, SiteRow::COL.active)
        .operation_read_field(op, DossierRow::COL.dossier_id)
        .application_mutation_binding::<Binding>()
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<TransferSchema>,
) -> ApplicationSchemaDeclarationBuilder<TransferSchema> {
    let publish = PublishOp::reference();
    let start = StartOp::reference();
    let propose = ProposeOp::reference();
    let advance = AdvanceOp::reference();
    let subject_read = SubjectReadOp::reference();
    let def_read = DefinitionReadOp::reference();
    let schema = schema
        .capability_context(SiteWorkflowContext::reference())
        .capability_context_entity_slot(SubjectSite::reference())
        .capability_provenance(SiteWorkflowProvenance::reference())
        .operation(
            publish
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(publish, 64)
        .operation_read_field(publish, SiteRow::COL.site_code)
        .operation_read_field(publish, SiteRow::COL.active)
        .application_mutation_binding::<PublishBinding>();
    let schema = dossier_op::<_, StartBinding>(schema, start);
    let schema = dossier_op::<_, ProposeBinding>(schema, propose);
    let schema = dossier_op::<_, AdvanceBinding>(schema, advance);
    schema
        .operation(
            subject_read
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(subject_read, 128)
        .operation_read_field(subject_read, SiteRow::COL.site_code)
        .operation_read_field(subject_read, SiteRow::COL.active)
        .operation_read_field(subject_read, DossierRow::COL.dossier_id)
        .operation(
            def_read
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(def_read, 64)
        .operation_read_field(def_read, SiteRow::COL.site_code)
        .operation_read_field(def_read, SiteRow::COL.active)
        .capability(site_contract::<_, _, SiteControl>(
            PublishCapability::reference(),
            publish,
            PUBLISH,
        ))
        .capability(site_contract::<_, _, EnrollDossier>(
            EnrollCapability::reference(),
            EnrollDossierOp::reference(),
            ENROLL,
        ))
        .capability(dossier_contract(StartCapability::reference(), start, START))
        .capability(dossier_contract(
            ProposeCapability::reference(),
            propose,
            PROPOSE,
        ))
        .capability(dossier_contract(
            AdvanceCapability::reference(),
            advance,
            ADVANCE,
        ))
        .capability(dossier_contract(
            SubjectReadCapability::reference(),
            subject_read,
            READ_SUBJECT,
        ))
        .capability(site_contract::<_, _, SiteControl>(
            DefinitionReadCapability::reference(),
            def_read,
            READ_DEFINITION,
        ))
}
