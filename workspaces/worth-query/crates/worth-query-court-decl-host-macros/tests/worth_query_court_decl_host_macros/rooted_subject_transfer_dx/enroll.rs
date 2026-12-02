//! Body-only workflow birth operation creating a `Dossier`, linking it to its
//! initial `Site` via `DossierSite`, and enrolling it in `TransferWorkflow`.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_capability::{
    ApplicationCapabilityRequest, ApplicationCapabilityRequestProjectionDenial,
};
use worth_query_decl::facade::application_operation::*;
use worth_query_decl::facade::application_program::{
    ApplicationActionDelivery, ApplicationSourceCompletion,
};
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{
    worth_query_mutation_binding, worth_query_operation, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDecision;

use super::grants::{self, EnrollCapability, SiteProjection};
use super::schema::*;
use super::workflow::TransferWorkflow;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EnrollDossier {
    pub site: String,
    pub dossier: String,
}

worth_query_structured_value_binding!(pub EnrollDossierInput for EnrollDossier {
    identity: "rooted-subject-transfer.dx.enroll.input.v1",
    capture_input: true,
    fields: [required("site", site: String), required("dossier", dossier: String)]
});

worth_query_operation!(
    pub EnrollDossierOp for TransferSchema, input EnrollDossierInput;
    access { read_fields: [SiteFacts::site_code(), SiteFacts::active()]; };
    reads [Site];
    creates [Dossier];
    links [DossierSite]
);

fn site_scope(input: &EnrollDossier) -> String {
    input.site.clone()
}

worth_query_mutation_binding!(
    pub EnrollDossierBinding for EnrollDossier, schema TransferSchema, context Desktop,
    identity "rooted-subject-transfer.dx.enroll.binding.v1",
    input EnrollDossierInput, operation EnrollDossierOp,
    result UnitApplicationValueBinding,
    decision WorthQueryOperationBodyDecision<TransferSchema, Site>,
    handler identity "rooted-subject-transfer.dx.enroll.body.v1",
    admission ApplicationCapabilityAdmission<EnrollCapability>,
    program required,
    outputs DossierOutputs,
    scope SiteCode, field SiteFacts::site_code(), value site_scope,
);

impl ApplicationCapabilityMutationBinding<TransferSchema> for EnrollDossierBinding {
    type Capability = EnrollCapability;
}

impl ApplicationCapabilityRequest<TransferSchema, EnrollCapability> for EnrollDossier {
    type Scope = Site;
    type Context = grants::SiteWorkflowContext;
    fn capability_request(
        &self,
    ) -> Result<SiteProjection, ApplicationCapabilityRequestProjectionDenial> {
        grants::site_request(&self.site, grants::ENROLL)
    }
}

pub struct DossierEnrolled;
impl ApplicationActionDelivery<TransferSchema, EnrollDossierBinding> for DossierEnrolled {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "rooted-subject-transfer.dx.enroll.completion.v1";
}

pub struct DossierOutputs;
pub struct CreatedDossier;
impl ApplicationMutationOutputContract<TransferSchema> for DossierOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[CreatedDossier::DESCRIPTOR];
}
impl WorthQueryApplicationOutputRole for CreatedDossier {
    type Schema = TransferSchema;
    type Contract = DossierOutputs;
    type Entity = Dossier;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "created-dossier";
}

fn dossier_input() -> InputMember<EnrollDossierInput, String> {
    InputMember::required("dossier", |input: &EnrollDossier| &input.dossier)
}

pub fn enroll_dossier_operation(
) -> ApplicationOperationDefinition<TransferSchema, EnrollDossierOp, EnrollDossier> {
    let creation = EnrollDossierOp::reference()
        .typed_body()
        .in_scope(Site::reference())
        .create_in_scope(Dossier::reference(), "dossier")
        .initialize_input(DossierFacts::dossier_id(), dossier_input())
        .link_to_scope(DossierSite::reference(), "site")
        .into_inner()
        .expect("dossier creation admits");
    let body = creation
        .enroll_in_workflow::<TransferWorkflow, EnrollDossierBinding, CreatedDossier>()
        .expect("birth enrollment admits")
        .finish()
        .expect("birth body admits");
    EnrollDossierOp::reference()
        .pure_body_definition(body)
        .expect("birth definition admits")
}
