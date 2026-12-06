#[path = "schema/relational_installation.rs"]
mod relational_installation;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::{self, *};
#[path = "schema/records.rs"]
mod storage_model;
use super::*;
pub use storage_model::*;
#[path = "node_profile.rs"]
pub mod node_profile;
pub use node_profile::{id, node, value, Id, Node, Value};
pub trait Scenario:
    ApplicationSchema + ApplicationSchemaComposition<Contributions = (Contribution,)>
{
    type Heterogeneous: heterogeneous::Profile;
    type Boundary: sheet_boundary::Profile;
    type NodeProfile: node_profile::NodeProfile<Self>;
    const MODE: u8;
    const COUPLED: bool = matches!(Self::MODE, 6..=12 | 14..=28 | 30 | 39 | 40 | 41 | 42 | 43 | 48 | 60 | 61 | 64 | 66 | 68 | 69 | 70 | 72);
    const TWO_BODIES: bool = matches!(
        Self::MODE,
        7 | 8 | 9 | 15..=18 | 20 | 27 | 28 | 42 | 43 | 61 | 64
    );
}
pub struct Model<
    const MODE: u8,
    H = heterogeneous::Absent,
    B = sheet_boundary::Absent,
    const CONTENT: bool = false,
>(PhantomData<(H, B)>);
impl<
        const MODE: u8,
        H: heterogeneous::Profile,
        B: sheet_boundary::Profile,
        const CONTENT: bool,
    > Scenario for Model<MODE, H, B, CONTENT>
where
    node_profile::Profile<CONTENT>: node_profile::NodeProfile<Self>,
{
    type Heterogeneous = H;
    type Boundary = B;
    type NodeProfile = node_profile::Profile<CONTENT>;
    const MODE: u8 = MODE;
}
impl<
        const MODE: u8,
        H: heterogeneous::Profile,
        B: sheet_boundary::Profile,
        const CONTENT: bool,
    > ApplicationSchemaComposition for Model<MODE, H, B, CONTENT>
where
    node_profile::Profile<CONTENT>: node_profile::NodeProfile<Self>,
{
    type Contributions = (Contribution,);
}
impl<
        const MODE: u8,
        H: heterogeneous::Profile,
        B: sheet_boundary::Profile,
        const CONTENT: bool,
    > ApplicationSchema for Model<MODE, H, B, CONTENT>
where
    node_profile::Profile<CONTENT>: node_profile::NodeProfile<Self>,
{
    const OWNER: &'static str = "authored-ownership";
    const NAME: &'static str = "Model";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        if CONTENT != (MODE == 43) {
            return Err(ApplicationSchemaDeclarationDenial::InvalidRecordMember {
                path: "scenario content profile".into(),
            });
        }
        B::declaration::<Self>()
    }
}

pub struct MapsTo;
pub struct Peer;
impl MapsTo {
    pub fn reference<S: Scenario>() -> ApplicationRelationRef<S, Self, Mapping, Node<S>> {
        ApplicationRelationRef::from_schema_identifiers(
            "MapsTo",
            "Mapping",
            "Node",
            ApplicationRelationIntegrity::same_context_unbounded_retain_dangling(),
        )
    }
}
impl Peer {
    pub fn reference<S: Scenario>() -> ApplicationRelationRef<S, Self, Node<S>, Node<S>> {
        ApplicationRelationRef::from_schema_identifiers(
            "Peer",
            "Node",
            "Node",
            ApplicationRelationIntegrity::same_context_unbounded_retain_dangling(),
        )
    }
}
pub struct Actor;
pub fn actor<S: Scenario>(
) -> ApplicationPrincipalBindingRef<S, Actor, Mapping, Node<S>, u64, U64ApplicationValueBinding> {
    ApplicationPrincipalBindingRef::from_requirements(
        "Actor",
        ApplicationPrincipalBindingRequirements {
            mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                select_field::<OwnershipModel, _, _, <ExternalId as RecordSelection>::Value, _, _>(
                    OwnershipModel,
                    Mapping,
                    MappingFacts,
                    "ExternalId",
                ),
            ),
            mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                select_field::<OwnershipModel, _, _, <Status as RecordSelection>::Value, _, _>(
                    OwnershipModel,
                    Mapping,
                    MappingFacts,
                    "Status",
                ),
            ),
            target: ApplicationPrincipalTargetRequirement::from_relation(MapsTo::reference()),
            principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                schema::id::<S>(),
            ),
        },
    )
}
pub struct Components;
impl Components {
    pub fn reference<S: Scenario>() -> ApplicationComponentSetRef<S, Self, Node<S>> {
        ApplicationComponentSetRef::new("OwnedComponents", schema::node::<S>())
    }
}
pub struct Contribution<const CONTENT: bool = true>;
impl<S: Scenario, const CONTENT: bool> ApplicationSchemaContribution<S> for Contribution<CONTENT> {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("authored-ownership.contribution.v1");
    type Members = (
        OwnershipModel<CONTENT>,
        super::native_boundary::BoundaryModel<S::Boundary>,
        Contracts,
    );
}
pub struct Contracts;
impl<S: Scenario> Registration<S> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<S>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<S>, ApplicationSchemaDeclarationDenial> {
        Ok({
            let schema = lifecycle::declare(producer::declare(
                schema
                    .principal_binding(actor())
                    .application_query(query::definition())
                    .application_query_binding::<query::Binding<S>>(),
            ))
            .declared_operation(
                lifecycle::CreateOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<lifecycle::CreateBinding<S>>();
            let schema = if S::MODE == 71 {
                query_feature::Manual::<S, false>::declare_members(schema)
            } else {
                schema
            };
            let schema = if matches!(S::MODE, 13 | 14) {
                schema.components(
                    ApplicationComponentSetDefinition::new(Components::reference())
                        .coupled_by(Peer::reference()),
                )
            } else {
                schema
            };
            let schema = sheet_boundary::declare(heterogeneous::declare(content::declare(
                coupled::creation_inverse::wire::declare(stage_schema::declare(schema)),
            )));
            let schema = currentness_guards::declare(parameter_inverse::declare(
                relation_splice::declare(schema),
            ));
            let schema = projected_memberships::schema::declare(schema);
            let schema = if S::COUPLED {
                coupled::producer::declare(schema)
            } else {
                schema
            };
            let schema = schema.declared_operation(
                lifecycle::RetireOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            );
            if S::MODE == 64 {
                schema.application_mutation_binding::<lifecycle::RetireBinding<S>>()
            } else {
                schema
            }
        })
    }
}
impl<S: Scenario> WorthQueryApplicationContribution<S> for Contribution {
    type Configuration = ();
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<S>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.producer::<producer::Producer<S>>()?;
        if S::COUPLED {
            contracts.producer::<coupled::producer::Producer<S>>()?;
            contracts.conditional::<coupled::producer::readiness::Readiness>()?;
        }
        contracts.conditional::<readiness::Readiness>()?;
        Ok(())
    }
    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, S>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        relational_installation::configure::<S>(setup)?;
        setup.producer::<producer::Producer<S>>(producer::Provider)?;
        if S::COUPLED {
            setup.producer::<coupled::producer::Producer<S>>(coupled::producer::Provider)?;
            setup.conditional::<coupled::producer::readiness::Readiness>(())?;
        }
        setup.conditional::<readiness::Readiness>(())
    }
}

impl fragment::Relation for MapsTo {
    const NAME: &'static str = "MapsTo";
    type To = NativeNode<true>;
}
impl fragment::Relation for Peer {
    const NAME: &'static str = "Peer";
    type To = NativeNode<true>;
}

pub struct OwnershipRoot<S, const CONTENT: bool = true>(pub PhantomData<fn() -> S>);
impl<S: Scenario, const CONTENT: bool> Fragment for OwnershipRoot<S, CONTENT> {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "Model";
    type Bindings = NoBindings;
    type Members = (Contribution<CONTENT>,);
}
