//! One finite member domain serves rules, decisions, components and managed counts.
pub use super::{derived, program::GraphFeature, schema::*};
use worth_query_decl::facade::application_query::ApplicationQueryRootPath;
pub use worth_query_host::facade::{
    application_contribution::*, declaration::application_program::*, primary_graph::*,
};
#[path = "logical/authorization.rs"]
pub(crate) mod authorization;
#[path = "logical/committed.rs"]
pub mod committed;
#[path = "logical/court.rs"]
pub mod court;
#[path = "logical/handler.rs"]
pub mod handler;
#[path = "logical/locality.rs"]
pub mod locality;
#[path = "logical/observation.rs"]
pub mod observation;
#[path = "logical/operation.rs"]
pub mod operation;
#[path = "logical/reading.rs"]
pub mod reading;
#[path = "logical/rule.rs"]
pub mod rule;
pub use operation::CheckBinding;
#[path = "logical/query.rs"]
pub mod query;

#[derive(Clone, Debug)]
pub struct Logical;
impl LawPolicy for Logical {
    type Model = LogicalRecords;
    fn schema_declaration(
    ) -> Result<ApplicationSchemaDeclaration<GraphSchema<Self>>, ApplicationSchemaDeclarationDenial>
    {
        fragment::declare(GraphSchema::<Self>(PhantomData))
    }

    const INTEGRITY: ApplicationRelationIntegrity =
        ApplicationRelationIntegrity::same_context_unbounded_retain_dangling().orbit();
    const LOGICAL_RELATIONS: bool = true;

    fn observation_members(
        schema: ApplicationSchemaDeclarationBuilder<GraphSchema<Self>>,
    ) -> ApplicationSchemaDeclarationBuilder<GraphSchema<Self>> {
        query::declare(schema)
    }
}
pub struct Uses;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Debug)]
pub enum UseCase {
    Negative,
    Positive,
}

impl FiniteCase for UseCase {
    fn identifier(self) -> &'static str {
        match self {
            Self::Negative => "Negative",
            Self::Positive => "Positive",
        }
    }

    fn from_identifier(identifier: &str) -> Option<Self> {
        match identifier {
            "Negative" => Some(Self::Negative),
            "Positive" => Some(Self::Positive),
            _ => None,
        }
    }
}

impl<L: LawPolicy> ApplicationProjectedDomain<GraphSchema<L>> for Uses {
    type Carrier = GraphNode<GraphSchema<L>>;
    type Case = UseCase;

    fn reference() -> ApplicationProjectedMemberDomainRef<GraphSchema<L>, Self, Self::Carrier> {
        Uses::reference()
    }
}

pub struct Negative;
pub struct Positive;
impl Uses {
    pub fn reference<L: LawPolicy>(
    ) -> ApplicationProjectedMemberDomainRef<GraphSchema<L>, Self, GraphNode<GraphSchema<L>>> {
        ApplicationProjectedMemberDomainRef::new("Uses", node::<GraphSchema<L>>())
    }
}
impl Negative {
    pub fn reference<L: LawPolicy>() -> ApplicationProjectedMemberCaseRef<GraphSchema<L>, Uses, Self>
    {
        ApplicationProjectedMemberCaseRef::new(Uses::reference(), "Negative")
    }
}
impl Positive {
    pub fn reference<L: LawPolicy>() -> ApplicationProjectedMemberCaseRef<GraphSchema<L>, Uses, Self>
    {
        ApplicationProjectedMemberCaseRef::new(Uses::reference(), "Positive")
    }
}
pub struct RootUses;
pub struct NextUses;
pub struct UseSuccessor;
pub struct UseComponents;
impl RootUses {
    pub fn reference<L: LawPolicy>(
    ) -> ApplicationDerivedRelationRef<GraphSchema<L>, Self, GraphNode<GraphSchema<L>>, Uses> {
        ApplicationDerivedRelationRef::to_projected(
            "RootUses",
            node::<GraphSchema<L>>(),
            Uses::reference(),
        )
    }
}
impl NextUses {
    pub fn reference<L: LawPolicy>(
    ) -> ApplicationDerivedRelationRef<GraphSchema<L>, Self, GraphNode<GraphSchema<L>>, Uses> {
        ApplicationDerivedRelationRef::to_projected(
            "NextUses",
            node::<GraphSchema<L>>(),
            Uses::reference(),
        )
    }
}
impl UseSuccessor {
    pub fn reference<L: LawPolicy>(
    ) -> ApplicationDerivedRelationRef<GraphSchema<L>, Self, Uses, Uses> {
        ApplicationDerivedRelationRef::projected("UseSuccessor", Uses::reference())
    }
}
impl UseComponents {
    pub fn reference<L: LawPolicy>(
    ) -> ApplicationComponentSetRef<GraphSchema<L>, Self, Uses, Projected<Uses>> {
        ApplicationComponentSetRef::projected("UseComponents", Uses::reference())
    }
}
impl OperationReads<derived::CountTwoSteps> for NextUses {}
impl OperationReads<operation::CheckUses> for RootUses {}
impl OperationReads<operation::CheckUses> for UseSuccessor {}
impl OperationReads<operation::CheckUses> for UseComponents {}
pub fn negative<L: LawPolicy>(
) -> ApplicationDerivedRelation<GraphSchema<L>, GraphNode<GraphSchema<L>>, Uses> {
    ApplicationDerivedRelation::carrier_case(Uses::reference(), Negative::reference()).unwrap()
}
pub fn positive<L: LawPolicy>(
) -> ApplicationDerivedRelation<GraphSchema<L>, GraphNode<GraphSchema<L>>, Uses> {
    ApplicationDerivedRelation::carrier_case(Uses::reference(), Positive::reference()).unwrap()
}
pub fn successor<L: LawPolicy>() -> ApplicationDerivedRelation<GraphSchema<L>, Uses, Uses> {
    negative::<L>()
        .reversed()
        .then(precedes::<GraphSchema<L>>())
        .then(positive::<L>())
}
pub fn declare<L: LawPolicy>(
    schema: ApplicationSchemaDeclarationBuilder<GraphSchema<L>>,
) -> ApplicationSchemaDeclarationBuilder<GraphSchema<L>> {
    let schema = authorization::declare(schema)
        .projected_member_domain(
            ApplicationProjectedMemberDomainDefinition::new(Uses::reference())
                .case(Negative::reference())
                .unwrap()
                .case(Positive::reference())
                .unwrap(),
        )
        .derived_relation(
            RootUses::reference(),
            negative::<L>().union(positive::<L>()),
            ApplicationRelationGraphLaws::unbounded(),
        )
        .derived_relation(
            NextUses::reference(),
            ApplicationDerivedRelation::relation(precedes::<GraphSchema<L>>())
                .then(RootUses::reference()),
            ApplicationRelationGraphLaws::unbounded(),
        )
        // compiled-example: begin
        .derived_relation(
            UseSuccessor::reference(),
            successor::<L>().union(successor::<L>().reversed()),
            ApplicationRelationGraphLaws::unbounded().orbit(),
        )
        .derived_components(ApplicationDerivedComponentSetDefinition::new(
            UseComponents::reference(),
            UseSuccessor::reference(),
        ))
        // compiled-example: end
        .operation(
            derived::CountTwoSteps::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_read_field(
            derived::CountTwoSteps::reference(),
            node_key::<GraphSchema<L>>(),
        )
        .operation_read_derived_relation(derived::CountTwoSteps::reference(), NextUses::reference())
        .application_mutation_binding::<derived::CountBinding<L>>()
        .rule_readable_collection::<GraphFeature, derived::CountCollection, _, _, _>(
            NextUses::reference(),
        )
        .operation(
            operation::CheckUses::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_read_field(
            operation::CheckUses::reference(),
            node_key::<GraphSchema<L>>(),
        )
        .operation_read_derived_relation(operation::CheckUses::reference(), RootUses::reference())
        .operation_read_derived_relation(
            operation::CheckUses::reference(),
            UseSuccessor::reference(),
        )
        .application_mutation_binding::<CheckBinding<L>>()
        .invariant(rule::definition::<L>());
    if L::LOGICAL_COMPONENT_READ {
        schema.operation_component_read(ApplicationOperationComponentReadDefinition::projected(
            operation::CheckUses::reference(),
            UseComponents::reference(),
            Uses::reference(),
            ApplicationQueryRootPath::from(node::<GraphSchema<L>>())
                .forward_closure(precedes::<GraphSchema<L>>())
                .reverse_closure(precedes::<GraphSchema<L>>()),
        ))
    } else {
        schema
    }
}
pub fn program_rules<L: LawPolicy>() -> Vec<ApplicationProgramRuleDeclaration> {
    vec![
        ApplicationLocalRuleRef::<GraphSchema<L>, GraphFeature, rule::Safety>::new()
            .declaration(ApplicationInvariantExecutionPoint::CommitBoundary),
    ]
}
pub fn configure<L: LawPolicy>(
    setup: &mut WorthQueryApplicationContributionSetup<'_, GraphSchema<L>>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let count = setup.derived_relation_count::<GraphFeature, derived::CountCollection,
        derived::CountTwoSteps, _, _, _>(NextUses::reference())?;
    setup.handler::<derived::CountBinding<L>, _>(derived::CountHandler(count))?;
    setup.handler::<CheckBinding<L>, _>(handler::Handler)?;
    setup.simple_reading(operation::CheckUses::reference(), reading::ScopeReading)?;
    setup.invariant(
        rule::Safety::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        rule::resolve::<L>,
    )
}
