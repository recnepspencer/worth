//! The document's owner forks a Home of either retention program, and governs its
//! branches and the workflow owner's.
use super::super::retention_entry::{SetRetentionDenialBinding, DOCUMENT_IDENTITY};
use super::super::schema::{
    Document, DocumentFacts, DocumentIdentityField, DocumentPrincipalBinding,
    DocumentRetentionSchema, ExternalMapping, Principal, RetentionModel,
};
use super::super::workflow::operation_authorization::{owner_ability, ManageOwnedDocument};
use super::{RetentionProgramP0, RetentionProgramP1, WorkflowOwnerProgram};
use worth_query_decl::facade::application_schema::{fragment::select_field, *};
use worth_query_host::facade::{
    branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
    forks::ForkAuthorization,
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

type OwnerQuestion = WorthQueryEligibilityQuestion<
    DocumentRetentionSchema,
    RetentionContext,
    ManageOwnedDocument,
    DocumentIdentityField,
>;

fn owns_the_document() -> OwnerQuestion {
    WorthQueryEligibilityQuestion::new(
        RetentionContext,
        owner_ability(),
        select_field::<_, _, _, String, _, _>(
            RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        ),
        DOCUMENT_IDENTITY.to_owned(),
    )
}

fn owner_forks() -> ForkAuthorization<DocumentRetentionSchema> {
    ForkAuthorization::forking(owns_the_document())
}

fn owner_branches() -> BranchAuthorization<DocumentRetentionSchema> {
    BranchAuthorization::reading(owns_the_document())
        .creating(owns_the_document())
        .deleting(owns_the_document())
        .tagging(owns_the_document())
        .merging(owns_the_document())
}

impl worth_query_host::InstallableProgram for WorkflowOwnerProgram {
    type Schema = DocumentRetentionSchema;

    fn branch_authorization() -> Option<BranchAuthorization<DocumentRetentionSchema>> {
        Some(owner_branches())
    }
}

impl worth_query_host::InstallableProgram for RetentionProgramP0 {
    type Schema = DocumentRetentionSchema;

    fn fork_authorization() -> Option<ForkAuthorization<DocumentRetentionSchema>> {
        Some(owner_forks())
    }

    fn branch_authorization() -> Option<BranchAuthorization<DocumentRetentionSchema>> {
        Some(owner_branches())
    }
}

impl worth_query_host::InstallableProgram for RetentionProgramP1 {
    type Schema = DocumentRetentionSchema;

    fn fork_authorization() -> Option<ForkAuthorization<DocumentRetentionSchema>> {
        Some(owner_forks())
    }

    fn branch_authorization() -> Option<BranchAuthorization<DocumentRetentionSchema>> {
        Some(owner_branches())
    }
}
