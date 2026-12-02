//! The resource court's operator can govern branches without acquiring another actor's grants.
use super::{super::schema::*, Program};
use worth_query_decl::facade::application_schema::fragment::{select_field, FieldSelection};
use worth_query_host::facade::{
    branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
    forks::ForkAuthorization,
};

struct OwnerContext;
impl ApplicationBindingContext<CapabilitySchema> for OwnerContext {
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = SetRetentionDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "resource-court.branch-governance";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        CapabilitySchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}

struct GovernBranches;
type OwnerField = FieldSelection<CapabilityModel, Principal, PrincipalFacts, u64>;

fn owner_field() -> OwnerField {
    select_field(
        CapabilityModel,
        Principal,
        PrincipalFacts,
        "PrincipalIdentityField",
    )
}

fn ability() -> ApplicationAbilityRef<CapabilitySchema, GovernBranches, Principal> {
    ApplicationAbilityRef::from_schema_identifiers("GovernResourceBranches", "Principal")
}

fn owner(
) -> WorthQueryEligibilityQuestion<CapabilitySchema, OwnerContext, GovernBranches, OwnerField> {
    WorthQueryEligibilityQuestion::new(OwnerContext, ability(), owner_field(), 1)
}

pub(in super::super) fn declare_branch_governance(
    builder: ApplicationSchemaDeclarationBuilder<CapabilitySchema>,
) -> ApplicationSchemaDeclarationBuilder<CapabilitySchema> {
    let principal: ApplicationEntityRef<CapabilitySchema, Principal> =
        worth_query_decl::facade::application_schema::fragment::entity(CapabilityModel, Principal);
    let path = ApplicationAuthorizationPathBuilder::from_principal(principal)
        .where_equal(
            owner_field(),
            ApplicationEncodedScalarValue::try_new(1_u64).unwrap(),
        )
        .unwrap();
    let policy = ApplicationPolicyRef::<CapabilitySchema, GovernBranches>::from_schema_identifier(
        "ResourceBranchOwner",
    );
    builder.policy(policy).ability(ability()).ability_policy(
        ability(),
        policy,
        [path.allow(principal)],
    )
}

impl worth_query_host::InstallableProgram for Program {
    type Schema = CapabilitySchema;

    fn branch_authorization() -> Option<BranchAuthorization<CapabilitySchema>> {
        Some(
            BranchAuthorization::reading(owner())
                .creating(owner())
                .merging(owner())
                .administering(owner()),
        )
    }

    fn fork_authorization() -> Option<ForkAuthorization<CapabilitySchema>> {
        Some(ForkAuthorization::forking(owner()))
    }
}
