//! Missing scheduling or source-read grants refuse genuine factory installation.
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantError;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_declaration::facade::application_schema::*;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_invariant::WorthQueryEmptyInvariantRefusal;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantContext;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantFactories;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantRule;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantScopePlanner;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantVerdict;
use worth_query_execution::facade::domain_computation::WorthQueryExecutionRuntimeInstaller;
use worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphInstallationDenial;
use worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphInstallationDenialKind;
use worth_query_installation::facade::*;
pub struct BindingSchema<const PROFILE: u8>;
pub struct Node;
use worth_query_declaration::facade::application_schema::fragment;
impl fragment::Entity for Node {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Node";
    type Aspects = ();
    type Relations = (A, B);
}
pub struct A;
pub struct B;
impl fragment::Relation for A {
    const NAME: &'static str = "A";
    type To = Node;
}
impl fragment::Relation for B {
    const NAME: &'static str = "B";
    type To = Node;
}
struct ResolverRecords;
impl fragment::Fragment for ResolverRecords {
    type Truth = fragment::Branched;
    const NAME: &'static str = "resolver_records";
    type Bindings = fragment::NoBindings;
    type Members = (Node,);
}
pub struct Set;
struct Rule;
impl<const P: u8> ApplicationInvariantMarkerIdentity<BindingSchema<P>> for Rule {
    const IDENTIFIER: &'static str = "component-policy";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}
fn set<const P: u8>() -> ApplicationComponentSetRef<BindingSchema<P>, Set, Node> {
    ApplicationComponentSetRef::new("Set", ApplicationEntityRef::from_schema_identifier("Node"))
}
impl<const P: u8> ApplicationSchema for BindingSchema<P> {
    const OWNER: &'static str = "component-resolver-test";
    const NAME: &'static str = "BindingSchema";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        let a = fragment::relation(ResolverRecords, Node, A);
        let b = fragment::relation(ResolverRecords, Node, B);
        let mut reads = vec![
            ApplicationInvariantScopeTarget::Entity("Node".into()),
            ApplicationInvariantScopeTarget::Relation("A".into()),
            ApplicationInvariantScopeTarget::Relation("B".into()),
        ];
        let mut affected = reads.clone();
        match P {
            0 => {}
            1 => affected
                .retain(|target| !matches!(target, ApplicationInvariantScopeTarget::Entity(_))),
            2 => affected
                .retain(|target| target != &ApplicationInvariantScopeTarget::Relation("B".into())),
            3 => reads
                .retain(|target| target != &ApplicationInvariantScopeTarget::Relation("B".into())),
            _ => unreachable!(),
        }
        ApplicationSchemaDeclarationBuilder::from_fragment(ResolverRecords)?
            .components(
                ApplicationComponentSetDefinition::new(set())
                    .coupled_by(a)
                    .coupled_by(b),
            )
            .invariant(ApplicationInvariantDefinition::new(
                Rule::reference(),
                ApplicationInvariantExecutionPoint::CommitBoundary,
                RelationalInvariantWorkBudget::new(None),
                ApplicationInvariantOperationalContract::new(
                    ApplicationInvariantEnforcement::BlockCommit,
                    [ApplicationInvariantGroup::SchemaCompliance],
                    reads,
                    affected,
                    "primary-relational-provider",
                    ApplicationInvariantCostPosture::Global,
                ),
            ))
            .build()
    }
}
impl<const P: u8> WorthQueryApplicationInvariantRule<BindingSchema<P>> for Rule {
    type Scope = ();
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;
    fn prepare_scope(
        &self,
        _: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, BindingSchema<P>>,
    ) -> Result<(), WorthQueryApplicationInvariantError> {
        Ok(())
    }
    fn evaluate(
        &self,
        _: &WorthQueryApplicationInvariantContext<'_, '_, BindingSchema<P>>,
        _: &(),
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
pub fn lower<const P: u8>() -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let declaration = BindingSchema::<P>::declaration().unwrap();
    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        "component-resolver-test",
        1,
        0,
    ))
    .application_schema(declaration.clone())
    .validate()
    .unwrap();
    let admitted = WorthQueryInstallationAdmissionProfile::new("test", "test")
        .admit(package)
        .unwrap();
    let (runtime, _) = WorthQueryExecutionRuntimeInstaller::new()
        .install(WorthQueryInstallationGeneration::initial(), [admitted])
        .unwrap()
        .into_parts();
    let schema = runtime
        .installed_packages()
        .bind_application_schema(declaration)
        .unwrap();
    let (layout, _) = WorthQueryPrimaryGraphLayout::lower_for_test(
        schema.installed_declaration(),
        schema.native_contracts(),
        &worth_relational::facade::schema::RelationalSchemaRegistry::new(),
        schema.value_bindings(),
    )
    .unwrap();
    let invariant = schema
        .installed_invariant(
            Rule::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
        )
        .unwrap();
    let mut factories = WorthQueryApplicationInvariantFactories::for_installed_schema(&schema);
    factories
        .bind(&invariant, |resolver| {
            resolver.typed_component_set(set()).map_err(|denial| {
                format!(
                    "actual component member/source read and scheduling grants missing: {denial}"
                )
            })?;
            Ok(Rule)
        })
        .unwrap();
    let host = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    factories
        .lower_for_test(
            &worth_execution::ExecutionRequest::serial(&host),
            schema.binding_identity(),
            &layout,
        )
        .map(|_| ())
}
#[test]
fn typed_component_factory_requires_member_and_all_sources_in_reads_and_applicability() {
    lower::<0>().unwrap();
    for error in [lower::<1>(), lower::<2>(), lower::<3>()] {
        assert_eq!(
            error.unwrap_err().kind(),
            WorthQueryPrimaryGraphInstallationDenialKind::InvariantFactoryRejected
        );
    }
}
