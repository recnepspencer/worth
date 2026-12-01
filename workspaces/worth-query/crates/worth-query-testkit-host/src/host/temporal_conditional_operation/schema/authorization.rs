//! Authorizes temporal operations against fixture-owned intents and principal mappings.
use super::*;

pub struct TemporalOperationAuthorization;
struct EditTemporalIntent;
struct ManageTemporalMapping;
struct TemporalOperationPolicy;

struct BranchContext;
impl ApplicationBindingContext<TemporalHostSchema> for BranchContext {
    type PrincipalBinding = TemporalPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding =
        crate::facade::host::temporal_conditional_operation::writeback_grant::SummaryDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "temporal.branch-court";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        TemporalHostSchema,
        TemporalPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        TemporalPrincipalBinding::reference()
    }
}

fn edit_ability() -> ApplicationAbilityRef<TemporalHostSchema, EditTemporalIntent, TemporalIntent> {
    ApplicationAbilityRef::from_schema_identifiers("EditTemporalIntent", "TemporalIntent")
}

impl worth_query_host::InstallableProgram
    for crate::facade::host::temporal_conditional_operation::contribution_installation::TemporalInstallationProgram
{
    type Schema = TemporalHostSchema;

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<TemporalHostSchema>> {
        use worth_query_decl::facade::application_schema::fragment::select_field;
        use worth_query_host::facade::{
            branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
        };
        let editor = || {
            WorthQueryEligibilityQuestion::new(
                BranchContext,
                edit_ability(),
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentIdentityField",
                ),
                "intent-1".to_owned(),
            )
        };
        Some(
            BranchAuthorization::reading(editor())
                .creating(editor())
                .merging(editor())
                .administering(editor()),
        )
    }
}

impl OperationRequiresAbility<ExecuteTemporal> for EditTemporalIntent {}
impl OperationRequiresAbility<AmendTemporal> for EditTemporalIntent {}
impl OperationRequiresAbility<AmendTemporalAndPublishDefinition> for EditTemporalIntent {}
impl OperationRequiresAbility<RevokeTemporalPrincipal> for ManageTemporalMapping {}

impl Registration<TemporalHostSchema> for TemporalOperationAuthorization {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let policy = ApplicationPolicyRef::<_, TemporalOperationPolicy>::from_schema_identifier(
            "TemporalOperationPolicy",
        );
        let edit = edit_ability();
        let editor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
            .reverse(TemporalIntentEditor::reference())
            .allow(TemporalIntent::reference());
        let manage =
            ApplicationAbilityRef::<_, ManageTemporalMapping, ExternalMapping>::from_schema_identifiers(
                "ManageTemporalMapping",
                "ExternalMapping",
            );
        let self_mapping =
            ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                .reverse(MappingTarget::reference())
                .allow(ExternalMapping::reference());

        Ok(builder
            .policy(policy)
            .ability(edit)
            .ability_policy(edit, policy, [editor])
            .operation_requires_ability(ExecuteTemporal::reference(), edit)
            .operation_requires_ability(AmendTemporal::reference(), edit)
            .operation_requires_ability(AmendTemporalAndPublishDefinition::reference(), edit)
            .ability(manage)
            .ability_policy(manage, policy, [self_mapping])
            .operation_requires_ability(RevokeTemporalPrincipal::reference(), manage))
    }
}
