//! The document's owner forks a Home of either retention program.
use super::super::retention_entry::{SetRetentionDenialBinding, DOCUMENT_IDENTITY};
use super::super::schema::{
    Document, DocumentFacts, DocumentPrincipalBinding, DocumentRetentionSchema, ExternalMapping,
    Principal, RetentionModel,
};
use super::super::workflow::operation_authorization::owner_ability;
use super::{RetentionProgramP0, RetentionProgramP1};
use worth_query_decl::facade::application_schema::{fragment::select_field, *};
use worth_query_host::facade::{
    eligibility::WorthQueryEligibilityQuestion, forks::ForkAuthorization,
};

pub struct RetentionContext;
impl ApplicationBindingContext<DocumentRetentionSchema> for RetentionContext {
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = SetRetentionDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.certification.retention-context.v1";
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

fn owner_forks() -> ForkAuthorization<DocumentRetentionSchema> {
    ForkAuthorization::forking(WorthQueryEligibilityQuestion::new(
        RetentionContext,
        owner_ability(),
        select_field::<_, _, _, String, _, _>(
            RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        ),
        DOCUMENT_IDENTITY.to_owned(),
    ))
}

impl worth_query_host::InstallableProgram for RetentionProgramP0 {
    type Schema = DocumentRetentionSchema;

    fn fork_authorization() -> Option<ForkAuthorization<DocumentRetentionSchema>> {
        Some(owner_forks())
    }
}

impl worth_query_host::InstallableProgram for RetentionProgramP1 {
    type Schema = DocumentRetentionSchema;

    fn fork_authorization() -> Option<ForkAuthorization<DocumentRetentionSchema>> {
        Some(owner_forks())
    }
}
