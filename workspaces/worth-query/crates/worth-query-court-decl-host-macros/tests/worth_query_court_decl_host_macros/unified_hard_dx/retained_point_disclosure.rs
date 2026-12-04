//! One vault point read and the owner action that changes its grant's disclosure.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_query::*,
    application_schema::{fragment::select_field, *},
    *,
};
use worth_query_host::facade::primary_graph::*;

use super::retained_basis_cursor_disclosure_query::{EmptyParamsB, ReadVault};
use super::retained_basis_cursor_disclosure_schema::*;

const APP: ApplicationIdentityNamespace = worth_query_identity_namespace!("hidden-order.point.v1");

worth_query_structured_value_binding!(pub EditGrantDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(APP, denial)
});

pub struct GrantEditor;
impl ApplicationBindingContext<HiddenSchema> for GrantEditor {
    type PrincipalBinding = HiddenPrincipal;
    type Mapping = ExtMap;
    type Principal = Prin;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = EditGrantDenial;
    const IDEMPOTENCY_IDENTITY: &'static str = worth_query_identity!(APP, idempotency);

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        HiddenSchema,
        HiddenPrincipal,
        ExtMap,
        Prin,
        u64,
        U64ApplicationValueBinding,
    > {
        HiddenPrincipal::reference()
    }
}

pub fn grant_disclosure() -> GDisc {
    select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GDisc")
}

fn author() -> PrinId {
    select_field::<_, _, _, u64, _, _>(VaultFrag, Prin, PrinFacts, "PrinId")
}

fixture_owner_authorization!(EditGrantAuthority for HiddenSchema in VaultFrag, Prin where author() => 2;
    EditGrantOperation, DisableVaultReaderOperation,
);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = HiddenSchema, context = GrantEditor, namespace = APP, member,
    input = EditGrantInput, operation = EditGrantOperation, binding = EditGrantBinding,
    delivery = EditGrantDelivered, body, program, reads(VaultGrant)
)]
pub struct EditGrant {
    #[worth_query(scope = GId)]
    pub grant: String,
    pub disclosure: u64,
    pub active: u64,
}

pub fn edit_grant() -> ApplicationOperationDefinition<HiddenSchema, EditGrantOperation, EditGrant> {
    EditGrantOperation::reference()
        .typed_body()
        .assign_input(grant_disclosure(), EditGrant::disclosure_input())
        .assign_input(
            select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GStat"),
            EditGrant::active_input(),
        )
        .finish_pure_definition()
        .expect("grant editing body admits")
}

const READER: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("hidden-order.reader.v1");

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = HiddenSchema, context = GrantEditor, namespace = READER, member,
    input = DisableVaultReaderInput, operation = DisableVaultReaderOperation,
    binding = DisableVaultReaderBinding, delivery = DisableVaultReaderDelivered,
    body, program, reads(ExtMap)
)]
pub struct DisableVaultReader {
    #[worth_query(scope = ExtIdField)]
    pub reader: authentication::WorthQueryExternalPrincipalIdentity,
}

pub fn disable_reader(
) -> ApplicationOperationDefinition<HiddenSchema, DisableVaultReaderOperation, DisableVaultReader> {
    DisableVaultReaderOperation::reference()
        .typed_body()
        .assign(
            select_field::<_, _, _, authentication::WorthQueryPrincipalMappingStatus, _, _>(
                VaultFrag,
                ExtMap,
                ExtId,
                "MapStatus",
            ),
            authentication::WorthQueryPrincipalMappingStatus::Disabled,
        )
        .finish_pure_definition()
        .expect("reader revocation body admits")
}

impl worth_query_host::InstallableProgram
    for super::retained_basis_cursor_disclosure_query::HiddenOrderProgram
{
    type Schema = HiddenSchema;

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<HiddenSchema>> {
        use worth_query_host::facade::{
            branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
        };
        let manage = || {
            WorthQueryEligibilityQuestion::new(
            GrantEditor,
            ApplicationAbilityRef::<HiddenSchema, EditGrantAuthority, Prin>::from_schema_identifiers(
                "RunFixtureOperations", "Prin",
            ),
            author(),
            2,
        )
        };
        Some(BranchAuthorization::reading(manage()).merging(manage()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VaultPointRow(pub WorthQueryApplicationDisclosed<String>);

impl KnownProjectedHeapBytes for VaultPointRow {
    fn known_heap_bytes(&self) -> usize {
        self.0.known_heap_bytes()
    }
}

worth_query_structured_value_binding!(pub VaultPointRowBinding for VaultPointRow {
    identity: worth_query_identity!(APP, result)
});
worth_query_application_query!(
    pub VaultPointQuery for HiddenSchema,
    identity "hidden-order.point.query.v1",
    parameters EmptyParamsB,
    result VaultPointRowBinding,
    scope Vault => "Vault",
    name "vault_point"
);

pub struct Secret;
worth_query_portable_type!(Secret => "hidden-order.point.secret.v1");

fn secret() -> ApplicationQueryResultFieldRef<VaultPointQuery, Secret, HiddenSchema, SecretRank> {
    ApplicationQueryResultFieldRef::new(
        "secret_rank",
        select_field::<_, _, _, String, _, _>(VaultFrag, Item, ItemFacts, "SecretRank"),
    )
}

impl WorthQueryApplicationProjection<HiddenSchema, VaultPointQuery> for VaultPointRow {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, HiddenSchema, VaultPointQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self(row.disclosed_field(secret())?))
    }
}

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct VaultPointRead {
    pub vault: String,
}
worth_query_structured_value_binding!(pub VaultPointInput for VaultPointRead {
    identity: worth_query_identity!(APP, input)
});
fn vault_scope(request: VaultPointRead) -> String {
    request.vault
}

worth_query_query_binding!(
    pub VaultPointBinding for VaultPointRead,
    schema HiddenSchema,
    identity "hidden-order.point.binding.v1",
    input VaultPointInput,
    query VaultPointQuery,
    parameters EmptyParamsB => |_: &VaultPointRead| ApplicationQueryParameterSet::new(),
    result VaultPointRowBinding,
    principal HiddenPrincipal,
    mapping ExtMap,
    principal_entity Prin,
    principal_identity u64,
    identity_binding U64ApplicationValueBinding,
    scope VaultKey,
    field select_field::<_, _, _, String, _, _>(VaultFrag, Vault, VaultFacts, "VaultKey"),
    value vault_scope,
    limits results 1
);

pub struct PointDisclosureReg;
impl fragment::Registration<HiddenSchema> for PointDisclosureReg {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<HiddenSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<HiddenSchema>, ApplicationSchemaDeclarationDenial>
    {
        let shape = ApplicationQueryResultShapeBuilder::<
            HiddenSchema,
            VaultPointQuery,
            Item,
            VaultPointRow,
            VaultPointRowBinding,
        >::new(Item::reference())
        .field(secret())
        .build();
        let disclosure = ApplicationQueryDisclosureContract::governed_by(
            HiddenRankDisclosure,
            ReadVault::reference(),
        )
        .disclose_field_by(
            secret(),
            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(2).unwrap(),
            ApplicationQueryInfluenceContract::forbid_all(),
        );
        let definition = ApplicationQueryDefinitionBuilder::declare(VaultPointQuery::reference())
            .root(Item::reference())
            .scope(Vault::reference())
            .result_shape(shape)
            .cardinality(ApplicationQueryCardinality::ExactlyOne)
            .disclosure(disclosure)
            .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
            .lanes(ApplicationQueryLaneEligibility::one_shot())
            .public()
            .root_path(
                ApplicationQueryRootPath::from(Vault::reference()).forward(Holds::reference()),
            );
        Ok(builder
            .application_query(definition)
            .application_query_binding::<VaultPointBinding>())
    }
}
