//! Installation refuses an operation that deletes an owner without declaring
//! its whole cascade.
use worth_query_decl::facade::{
    application_schema::{fragment, *},
    worth_query_structured_value_binding,
};
use worth_query_host::facade::domain::{
    WorthQueryCascadeAuthority as Missing, WorthQueryInstallationAdmissionProfile,
    WorthQueryInstallationGeneration, WorthQueryInstallationRuntimeIdentity,
    WorthQueryInstalledApplicationSchemaDenial,
    WorthQueryInstalledApplicationSchemaDenialKind as Kind, WorthQueryInstalledPackageIndex,
    WorthQueryPortableDomainIdentity, WorthQueryPortableDomainPackage,
};

use super::schema::{
    Element, ElementOf, Mapping, MappingFacts, MappingOwner, Mark, MarkOf, Owner, OwnerFacts, Pins,
    Records, Sketch,
};

struct EraseSketchOp;
worth_query_structured_value_binding!(EraseInput for () {
    identity: "owned-children.dx.erase-sketch.v1"
});
impl<S: ApplicationSchema> ApplicationOperationMarkerIdentity<S> for EraseSketchOp {
    type InputBinding = EraseInput;
    const IDENTIFIER: &'static str = "EraseSketch";
}
impl OperationDeletes<EraseSketchOp> for Sketch {}
impl OperationDeletes<EraseSketchOp> for Element {}
impl OperationDeletes<EraseSketchOp> for Mark {}
impl OperationUnlinks<EraseSketchOp> for ElementOf {}
impl OperationUnlinks<EraseSketchOp> for MarkOf {}
impl OperationUnlinks<EraseSketchOp> for Pins {}

struct EraseAbility;
struct ErasePolicy;
struct ErasePrincipal;
impl OperationRequiresAbility<EraseSketchOp> for EraseAbility {}

/// What the operation declares, in this order.
const DELETE_SKETCH: u8 = 1;
const DELETE_ELEMENT: u8 = 2;
const DELETE_MARK: u8 = 4;
const UNLINK_ELEMENT: u8 = 8;
const UNLINK_MARK: u8 = 16;
const UNLINK_PINS: u8 = 32;
const COMPLETE: u8 = 63;

/// The court's records under one operation declaring exactly `ACCESS`.
struct Gate<const ACCESS: u8>;

impl<const ACCESS: u8> ApplicationSchema for Gate<ACCESS> {
    const OWNER: &'static str = "worth.owned-children.gate";
    const NAME: &'static str = "owned_children_gate";

    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        let operation = ApplicationOperationRef::<Self, EraseSketchOp, ()>::from_declaration();
        let declares = |access: u8| ACCESS & access != 0;
        let mut schema = authorize(ApplicationSchemaDeclarationBuilder::from_fragment(Records)?);
        if declares(DELETE_SKETCH) {
            schema = schema.operation_delete(operation, fragment::entity(Records, Sketch));
        }
        if declares(DELETE_ELEMENT) {
            schema = schema.operation_delete(operation, fragment::entity(Records, Element));
        }
        if declares(DELETE_MARK) {
            schema = schema.operation_delete(operation, fragment::entity(Records, Mark));
        }
        if declares(UNLINK_ELEMENT) {
            let relation = fragment::relation(Records, Element, ElementOf);
            schema = schema.operation_unlink(operation, relation);
        }
        if declares(UNLINK_MARK) {
            schema = schema.operation_unlink(operation, fragment::relation(Records, Mark, MarkOf));
        }
        if declares(UNLINK_PINS) {
            schema = schema.operation_unlink(operation, fragment::relation(Records, Mark, Pins));
        }
        schema
            .operation(
                operation
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .build()
    }
}

fn authorize<S: ApplicationSchema>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let binding = ApplicationPrincipalBindingRef::<
        S,
        ErasePrincipal,
        Mapping,
        Owner,
        u64,
        U64ApplicationValueBinding,
    >::from_requirements(
        "ErasePrincipal",
        ApplicationPrincipalBindingRequirements {
            mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_record(
                fragment::record_field(Records, Mapping, MappingFacts, "ExternalIdentity"),
            ),
            mapping_status: ApplicationPrincipalMappingStatusRequirement::from_record(
                fragment::record_field(Records, Mapping, MappingFacts, "MappingStatus"),
            ),
            target: ApplicationPrincipalTargetRequirement::from_relation(fragment::relation(
                Records,
                Mapping,
                MappingOwner,
            )),
            principal_identity: ApplicationPrincipalIdentityRequirement::from_record(
                Records,
                fragment::record_field(Records, Owner, OwnerFacts, "OwnerId"),
            ),
        },
    );
    let owner: ApplicationEntityRef<S, Owner> = fragment::entity(Records, Owner);
    let path = ApplicationAuthorizationPathBuilder::from_principal(owner).allow(owner);
    let ability = ApplicationAbilityRef::<S, EraseAbility, Owner>::from_schema_identifiers(
        "EraseSketches",
        owner.name(),
    );
    let policy = ApplicationPolicyRef::<S, ErasePolicy>::from_schema_identifier("ErasePolicy");
    let operation = ApplicationOperationRef::<S, EraseSketchOp, ()>::from_declaration();
    schema
        .principal_binding(binding)
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [path])
        .operation_requires_ability(operation, ability)
}

fn install<const ACCESS: u8>() -> Result<(), WorthQueryInstalledApplicationSchemaDenial> {
    let declaration = Gate::<ACCESS>::declaration().unwrap();
    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        Gate::<ACCESS>::OWNER,
        1,
        0,
    ))
    .application_schema(declaration.clone())
    .validate()
    .unwrap();
    let admitted = WorthQueryInstallationAdmissionProfile::new("support", "configuration")
        .admit(package)
        .unwrap();
    WorthQueryInstalledPackageIndex::build(
        WorthQueryInstallationRuntimeIdentity::fresh(),
        WorthQueryInstallationGeneration::initial(),
        [admitted],
    )
    .unwrap()
    .bind_application_schema(declaration)
    .map(drop)
}

fn assert_gap<const ACCESS: u8>(relation: &str, missing: Missing) {
    let denial = install::<ACCESS>().unwrap_err();
    assert_eq!(denial.kind(), Kind::CascadeAuthorityMissing);
    let gap = denial.cascade_authority().expect("the gap is named");
    assert_eq!(gap.operation, "EraseSketch");
    assert_eq!(gap.relation, relation);
    assert_eq!(gap.missing, missing);
}

fn deletes(entity: &str) -> Missing {
    Missing::Deletes {
        entity: entity.to_owned(),
    }
}

fn unlinks(relation: &str) -> Missing {
    Missing::Unlinks {
        relation: relation.to_owned(),
    }
}

#[test]
fn deleting_an_owner_requires_its_whole_cascades_authority() {
    assert_gap::<DELETE_SKETCH>("ElementOf", deletes("Element"));
    assert_gap::<{ COMPLETE & !UNLINK_ELEMENT }>("ElementOf", unlinks("ElementOf"));
    assert_gap::<{ COMPLETE & !UNLINK_MARK }>("MarkOf", unlinks("MarkOf"));
    // A grandchild is owned through its parent.
    assert_gap::<{ COMPLETE & !DELETE_MARK }>("MarkOf", deletes("Mark"));
    assert_gap::<DELETE_ELEMENT>("MarkOf", deletes("Mark"));
    // A restricting edge inside the closure is the cascade's to remove.
    assert_gap::<{ COMPLETE & !UNLINK_PINS }>("Pins", unlinks("Pins"));

    install::<COMPLETE>().unwrap();
    // A leaf owns nothing, so deleting it cascades nowhere.
    install::<DELETE_MARK>().unwrap();
}
