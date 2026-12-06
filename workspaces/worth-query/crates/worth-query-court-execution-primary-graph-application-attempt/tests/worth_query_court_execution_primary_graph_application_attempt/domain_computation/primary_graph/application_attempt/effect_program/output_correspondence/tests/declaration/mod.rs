//! The test schema, the output contracts under test, and their role markers.
//! A test that needs a use its contract does not declare cannot write one:
//! it builds the erased use directly with [`stray`], the form a readmitted or
//! portable role takes.

use worth_query_execution::court_doors_for_test::equality_type_id::EqualityTypeId as TypeId;

use worth_query_declaration::facade::application_operation::ApplicationMutationOutputContract;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputPosture;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputPostureSet;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputRoleCardinality;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputRoleDescriptor;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputRoleFamilyDescriptor;
use worth_query_declaration::facade::application_operation::WorthQueryApplicationDeclaredOutputRole as Declared;
use worth_query_declaration::facade::application_operation::WorthQueryApplicationDeclaredOutputRoleFamily as DeclaredFamily;
use worth_query_declaration::facade::application_operation::WorthQueryApplicationOutputRole;
use worth_query_declaration::facade::application_operation::WorthQueryApplicationOutputRoleFamily;
use worth_query_declaration::facade::application_operation::WorthQueryAtMostOneOutput;
use worth_query_declaration::facade::application_operation::WorthQueryCreateOutput;
use worth_query_declaration::facade::application_operation::WorthQueryExactlyOneOutput;
use worth_query_declaration::facade::application_operation::WorthQueryPreserveOutput;
use worth_query_declaration::facade::application_operation::WorthQueryRetireOutput;
use worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_declaration::facade::application_schema::ApplicationSchemaDeclaration;
use worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial;

use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::effect_program::output_correspondence::role_use::OutputRoleUse;

pub struct Schema;

impl ApplicationSchema for Schema {
    const OWNER: &'static str = "worth.query.tests";
    const NAME: &'static str = "output-correspondence";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        unreachable!("the output-correspondence proof needs no schema installation")
    }
}

pub struct Entity;
pub struct WrongEntity;

impl worth_query_declaration::facade::application_schema::fragment::Entity for Entity {
    type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "entity";
    type Aspects = ();
    type Relations = ();
}

impl worth_query_declaration::facade::application_schema::fragment::Entity for WrongEntity {
    type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "wrong-entity";
    type Aspects = ();
    type Relations = ();
}

macro_rules! role {
    ($marker:ident: $contract:ty, $action:ty, $cardinality:ty, $name:literal) => {
        pub(super) struct $marker;
        impl WorthQueryApplicationOutputRole for $marker {
            type Schema = Schema;
            type Contract = $contract;
            type Entity = Entity;
            type Action = $action;
            type Cardinality = $cardinality;
            const NAME: &'static str = $name;
        }
    };
}

macro_rules! family {
    ($marker:ident: $contract:ty, $prefix:literal, $postures:expr, $minimum:literal) => {
        pub(super) struct $marker;
        impl WorthQueryApplicationOutputRoleFamily for $marker {
            type Schema = Schema;
            type Contract = $contract;
            type Entity = Entity;
            const PREFIX: &'static str = $prefix;
            const POSTURES: ApplicationMutationOutputPostureSet = $postures;
            const MINIMUM: usize = $minimum;
        }
    };
}

macro_rules! contract {
    ($contract:ident: [$($role:ty),*], [$($family:ty),*]) => {
        pub(super) struct $contract;
        impl ApplicationMutationOutputContract<Schema> for $contract {
            const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
                &[$(<$role as Declared>::DESCRIPTOR),*];
            const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] =
                &[$(<$family as DeclaredFamily>::DESCRIPTOR),*];
        }
    };
}

contract!(Outputs: [Preserved, Created, Retired], []);
role!(Preserved: Outputs, WorthQueryPreserveOutput, WorthQueryExactlyOneOutput, "preserved");
role!(Created: Outputs, WorthQueryCreateOutput, WorthQueryExactlyOneOutput, "created");
role!(Retired: Outputs, WorthQueryRetireOutput, WorthQueryExactlyOneOutput, "retired");

contract!(PreserveOutputs: [OnlyPreserved], []);
role!(OnlyPreserved: PreserveOutputs, WorthQueryPreserveOutput, WorthQueryExactlyOneOutput, "preserved");

contract!(CreateOutputs: [OnlyCreated], []);
role!(OnlyCreated: CreateOutputs, WorthQueryCreateOutput, WorthQueryExactlyOneOutput, "created");

contract!(RetireOutputs: [OnlyRetired], []);
role!(OnlyRetired: RetireOutputs, WorthQueryRetireOutput, WorthQueryExactlyOneOutput, "retired");

contract!(OptionalOutputs: [Subject, Companion], [Member]);
role!(Subject: OptionalOutputs, WorthQueryPreserveOutput, WorthQueryExactlyOneOutput, "preserved");
role!(Companion: OptionalOutputs, WorthQueryPreserveOutput, WorthQueryAtMostOneOutput, "companion");
family!(Member: OptionalOutputs, "member.", ApplicationMutationOutputPostureSet::PRESERVE, 0);

contract!(FaceOutputs: [], [Face]);
family!(Face: FaceOutputs, "face.", ApplicationMutationOutputPostureSet::CREATE, 2);

contract!(MixedOutputs: [Unrelated], [Mixed]);
role!(Unrelated: MixedOutputs, WorthQueryPreserveOutput, WorthQueryExactlyOneOutput, "unrelated");
family!(Mixed: MixedOutputs, "family.", ApplicationMutationOutputPostureSet::ALL, 0);

contract!(ForeignOutputs: [Foreign], []);
role!(Foreign: ForeignOutputs, WorthQueryPreserveOutput, WorthQueryExactlyOneOutput, "foreign");

const _: () = {
    let () = <Preserved as Declared>::DECLARED;
    let () = <Created as Declared>::DECLARED;
    let () = <Retired as Declared>::DECLARED;
    let () = <Companion as Declared>::DECLARED;
    let () = <Face as DeclaredFamily>::DECLARED;
    let () = <Mixed as DeclaredFamily>::DECLARED;
};

/// An erased use of `name` on `Contract` that no marker declares: the only
/// way such a use reaches Query is a readmitted or portable role.
pub fn stray<Contract: 'static, Target>(
    name: &str,
    posture: ApplicationMutationOutputPosture,
    cardinality: ApplicationMutationOutputRoleCardinality,
) -> OutputRoleUse
where
    Target: ApplicationEntityMarkerIdentity<Schema> + 'static,
{
    OutputRoleUse::new_for_test(
        name.to_owned(),
        posture,
        cardinality,
        Target::IDENTIFIER,
        TypeId::of_for_test::<Target>(),
        TypeId::of_for_test::<Contract>(),
    )
}
