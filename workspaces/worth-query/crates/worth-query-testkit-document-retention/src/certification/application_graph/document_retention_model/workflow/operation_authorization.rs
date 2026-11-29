//! Conventional writes use the committed owner or grantor of their exact scope.

use super::super::schema::{Document, DocumentRetentionSchema, Principal};
use super::{WorkflowAuthoringGrant, WorkflowDocumentOwner, WorkflowGrantGrantor};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::*;

pub(crate) struct ManageOwnedDocument;
struct DocumentOwnerPolicy;
pub(crate) struct ManageDocumentActorLifecycle;
struct DocumentActorLifecyclePolicy;
pub(super) struct ManageWorkflowGrant;
struct WorkflowGrantorPolicy;

impl OperationRequiresAbility<super::grant_status::WorkflowGrantStatusOperation>
    for ManageWorkflowGrant
{
}

pub(crate) fn owner_ability(
) -> ApplicationAbilityRef<DocumentRetentionSchema, ManageOwnedDocument, Document> {
    ApplicationAbilityRef::from_schema_identifiers("ManageOwnedDocument", "Document")
}

pub(crate) fn actor_lifecycle_ability(
) -> ApplicationAbilityRef<DocumentRetentionSchema, ManageDocumentActorLifecycle, Document> {
    ApplicationAbilityRef::from_schema_identifiers("ManageDocumentActorLifecycle", "Document")
}

pub(super) fn grantor_ability(
) -> ApplicationAbilityRef<DocumentRetentionSchema, ManageWorkflowGrant, WorkflowAuthoringGrant> {
    ApplicationAbilityRef::from_schema_identifiers("ManageWorkflowGrant", "WorkflowAuthoringGrant")
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    let owner = owner_ability();
    let owner_policy = ApplicationPolicyRef::<_, DocumentOwnerPolicy>::from_schema_identifier(
        "DocumentOwnerPolicy",
    );
    let actor_lifecycle = actor_lifecycle_ability();
    let actor_lifecycle_policy =
        ApplicationPolicyRef::<_, DocumentActorLifecyclePolicy>::from_schema_identifier(
            "DocumentActorLifecyclePolicy",
        );
    let grantor = grantor_ability();
    let grantor_policy = ApplicationPolicyRef::<_, WorkflowGrantorPolicy>::from_schema_identifier(
        "WorkflowGrantorPolicy",
    );
    let document_actor = |identity| {
        ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
            .where_equal(
                select_field::<_, _, _, u64, _, _>(
                    super::super::schema::RetentionModel,
                    Principal,
                    super::super::schema::PrincipalFacts,
                    "PrincipalIdentityField",
                ),
                ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(identity)
                    .expect("the native fixture actor identity encodes"),
            )
            .expect("the authorization path reads the native principal identity")
            .forward(WorkflowDocumentOwner::reference())
            .allow(Document::reference())
    };
    let grantor_path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .forward(WorkflowGrantGrantor::reference())
        .allow(WorkflowAuthoringGrant::reference());
    schema
        .policy(owner_policy)
        .ability(owner)
        .ability_policy(owner, owner_policy, [document_actor(1)])
        .policy(actor_lifecycle_policy)
        .ability(actor_lifecycle)
        .ability_policy(actor_lifecycle, actor_lifecycle_policy, [document_actor(2)])
        .policy(grantor_policy)
        .ability(grantor)
        .ability_policy(grantor, grantor_policy, [grantor_path])
}
