//! A genuinely installed application owns the component definitions and seed graph.
pub use worth_query_execution::facade::domain_computation::WorthQueryExecutionRuntimeInstaller;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationEntityKey;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationEntitySeed;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationInvariantProjectionAuthority;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationPrincipalKey;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationRelationSeed;
pub use worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphApplicationRuntime;
pub use worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphBootstrap;
pub use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test;
pub use worth_query_declaration::facade::application_schema::*;
pub use worth_query_declaration::*;
pub use worth_query_installation::facade::*;
#[path = "records.rs"]
pub mod storage_model;
use storage_model::ComponentRecords;
pub use storage_model::{Node, NodeKey};
use worth_query_declaration::facade::application_schema::fragment::select_field;

mod principal_binding;

#[derive(Debug)]
pub struct Schema;

pub struct A;
pub struct B;
pub struct Shells;
pub struct OnlyA;
impl fragment::Relation for A {
    const NAME: &'static str = "A";
    type To = Node;
}
impl A {
    pub fn reference() -> ApplicationRelationRef<Schema, Self, Node, Node> {
        fragment::relation(ComponentRecords, Node, Self)
    }
}
impl fragment::Relation for B {
    const NAME: &'static str = "B";
    type To = Node;
}
impl B {
    pub fn reference() -> ApplicationRelationRef<Schema, Self, Node, Node> {
        ApplicationRelationRef::from_schema_identifiers(
            "B",
            "Node",
            "Node",
            ApplicationRelationIntegrity::same_context_unbounded_retain_dangling(),
        )
    }
}
impl Shells {
    pub fn reference() -> ApplicationComponentSetRef<Schema, Self, Node> {
        ApplicationComponentSetRef::new("Shells", Node::reference())
    }
}
impl OnlyA {
    pub fn reference() -> ApplicationComponentSetRef<Schema, Self, Node> {
        ApplicationComponentSetRef::new("OnlyA", Node::reference())
    }
}
impl ApplicationSchema for Schema {
    const OWNER: &'static str = "worth.tests.component-reader";
    const NAME: &'static str = "Components";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        principal_binding::declare(
            ApplicationSchemaDeclarationBuilder::from_fragment(ComponentRecords)?
                .components(
                    ApplicationComponentSetDefinition::new(Shells::reference())
                        .coupled_by(B::reference())
                        .coupled_by(A::reference())
                        .coupled_by(B::reference()),
                )
                .components(
                    ApplicationComponentSetDefinition::new(OnlyA::reference())
                        .coupled_by(A::reference()),
                ),
        )
        .build()
    }
}

pub struct World {
    pub application: WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    pub invariant: WorthQueryApplicationInvariantProjectionAuthority<Schema>,
    pub other_authority: WorthQueryApplicationInvariantProjectionAuthority<Schema>,
}
pub fn install() -> World {
    with_advancement_for_test(|phase| {
        let declaration = Schema::declaration().unwrap();
        let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
            Schema::OWNER,
            1,
            0,
        ))
        .application_schema(declaration.clone())
        .validate()
        .unwrap();
        let admitted = WorthQueryInstallationAdmissionProfile::new("components", "local")
            .admit(package)
            .unwrap();
        let (runtime, authority) = WorthQueryExecutionRuntimeInstaller::new()
            .install(WorthQueryInstallationGeneration::initial(), [admitted])
            .unwrap()
            .into_parts();
        let schema = runtime
            .installed_packages()
            .bind_application_schema(declaration)
            .unwrap();
        let mut bootstrap = authority
            .prepare_primary_graph(
                &phase.bootstrap_for_test(),
                &runtime,
                &schema,
                worth_query_execution::court_doors_for_test::domain_computation::execution_runtime::product_world::resources::product_world_resources_for_test(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system()),
            )
            .unwrap();
        crate::domain_computation::primary_graph::invariant_projection::component::tests::fixture::principal_binding::seed(&mut bootstrap, &schema);
        for key in 0_u64..5 {
            bootstrap
                .bind_entity(
                    WorthQueryApplicationEntitySeed::new(Node::reference(), node_key(key)).field(
                        select_field::<_, _, _, u64, _, _>(
                            ComponentRecords,
                            Node,
                            storage_model::NodeData,
                            "NodeKey",
                        ),
                        key,
                    ),
                )
                .unwrap();
        }
        seed_edges(&mut bootstrap, A::reference(), &[(0, 1), (1, 0), (3, 3)]);
        // A/B parallel coupling is lawful; this does not duplicate a semantic A edge.
        seed_edges(&mut bootstrap, B::reference(), &[(1, 2), (0, 1)]);
        let invariant = bootstrap.retain_invariant_projection_authority();
        let other_authority = bootstrap.retain_invariant_projection_authority();
        let application = bootstrap
            .publish_application_runtime(
                &phase.bootstrap_for_test(),
                runtime,
                authority,
                schema,
                worth_signal::facade::runtime::SignalConditionalEvaluationBudget::development(),
            )
            .unwrap();
        World {
            application,
            invariant,
            other_authority,
        }
    })
}
pub fn node_key(key: u64) -> WorthQueryApplicationEntityKey<Schema, Node> {
    WorthQueryApplicationEntityKey::new(format!("node-{key}")).unwrap()
}
pub fn seed_edges<R>(
    bootstrap: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    relation: ApplicationRelationRef<Schema, R, Node, Node>,
    edges: &[(u64, u64)],
) {
    for &(from, to) in edges {
        bootstrap
            .bind_relation(WorthQueryApplicationRelationSeed::new(
                relation,
                format!("{}-{from}-{to}", relation.name()),
                node_key(from),
                node_key(to),
            ))
            .unwrap();
    }
}
