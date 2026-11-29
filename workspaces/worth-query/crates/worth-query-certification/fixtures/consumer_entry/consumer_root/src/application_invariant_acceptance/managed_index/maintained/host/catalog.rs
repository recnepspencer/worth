//! The original maintained catalog contribution, configuration and program.
use super::*;
use crate::application_invariant_acceptance::managed_index::prefix_observation;
use worth_query_decl::facade::application_schema::fragment::select_field;
worth_query_decl::facade::worth_query_operation_reads!(mutation::RenameItem => [ItemEnabled]);

pub struct Contribution;
impl ApplicationSchemaContribution<Catalog> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("managed-catalog.maintained-contribution.v1");
    type Members = (
        CatalogRecords,
        super::super::protected::access::grants::BoxGrantRecords,
        super::super::geometry::schema::GeometryRecords,
        ContributionContracts,
        (
            correction::recorded::RegisterNote,
            correction::recorded::RegisterMover,
            correction::recorded::RegisterMotion,
        ),
    );
}
pub struct Configuration {
    pub(super) prefix: Arc<prefix_observation::Calls>,
    pub(super) rules: Arc<rule::Calls>,
    pub(super) decision_read: DecisionRead,
    pub(super) geometry: geometry::Configuration,
    pub(super) sources: source_authorization::Configuration,
}
impl WorthQueryApplicationContribution<Catalog> for Contribution {
    type Configuration = Configuration;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Catalog>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        generated::contracts(contracts)?;
        geometry::generated::contracts(contracts)
    }
    fn configure(
        configuration: Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, Catalog>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        geometry::configure(configuration.geometry, setup)?;
        source_authorization::configure(configuration.sources, setup)?;
        generated::configure(setup)?;
        geometry::generated::configure(setup)?;
        #[cfg(test)]
        let omit_refinement = configuration
            .prefix
            .omit_refinement
            .load(std::sync::atomic::Ordering::SeqCst);
        #[cfg(not(test))]
        let omit_refinement = false;
        let registration = setup
            .managed_index_provider::<prefix::PrefixIndex, _>(prefix::Provider(
                configuration.prefix,
            ))
            .with_predicate_routing();
        let registration = if omit_refinement {
            registration
        } else {
            registration.with_refinement()
        };
        registration.install()?;
        setup
            .managed_index_provider::<super::super::ordered_decision::Index, _>(prefix::Provider(
                Arc::new(prefix_observation::Calls::default()),
            ))
            .with_predicate_routing()
            .install()?;
        correction::configure(setup)?;
        let probe = setup.partitioned_computation::<Feature, super::super::probe::Computation, _>(
            super::super::probe::Owner,
        )?;
        setup.handler::<mutation::Binding, _>(Handler(configuration.decision_read, probe))?;
        setup.handler::<super::super::refinement::mutation::Binding, _>(mutation::Handler)?;
        setup.handler::<protected::expectation::Binding, _>(mutation::Handler)?;
        setup.handler::<authoring::Binding, _>(authoring::Handler)?;
        setup.handler::<protected::status::Binding, _>(protected::status::Handler)?;
        setup.invariant(
            super::super::refinement::rule::ExactName::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            super::super::refinement::rule::resolve,
        )?;
        setup.invariant(
            rule::ReservedName::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            move |resolver| rule::resolve(resolver, Arc::clone(&configuration.rules)),
        )
    }
}
pub(in super::super) struct Program;
pub(in super::super) struct Feature;
impl ApplicationFeature<Catalog> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "managed-catalog.maintained-feature.v1";
}
impl ApplicationProgramDefinition<Catalog> for Program {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<(
        generated::program::Root,
        (
            geometry::generated::program::Root,
            (
                generated::indexed::program::Root,
                (
                    generated::indexed::authorized::program::Root,
                    generated::indexed::nested_source::program::Root,
                ),
            ),
        ),
    )>;
    type Rules = ApplicationRuleList<
        ApplicationRuleAt<
            ApplicationSharedRuleRef<Catalog, rule::ReservedName>,
            ApplicationCommitBoundary,
        >,
        ApplicationRuleList<
            ApplicationRuleAt<
                ApplicationSharedRuleRef<Catalog, geometry::rule::ProbeContact>,
                ApplicationCommitBoundary,
            >,
            ApplicationRuleList<
                ApplicationRuleAt<
                    ApplicationSharedRuleRef<Catalog, super::super::refinement::rule::ExactName>,
                    ApplicationCommitBoundary,
                >,
                ApplicationRuleLeaf,
            >,
        >,
    >;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("managed-catalog.maintained-program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<Catalog, Feature>()
                .provides::<generated::indexed::program::ItemsOutput>()
                .provides::<generated::indexed::authorized::program::ItemsOutput>()
                .provides::<generated::indexed::nested_source::program::ItemsOutput>()
                .action::<generated::indexed::request::Binding, generated::indexed::program::Delivery>()
                .finish_action()
                .provides::<generated::program::DirectoryOutput>()
                .provides::<geometry::generated::program::DirectoryOutput>()
                .action::<geometry::generated::request::Binding, geometry::generated::program::Delivery>()
                .finish_action()
                .action::<generated::source::operation::Binding, generated::program::Delivery>()
                .finish_action()
                .action::<correction::note::Binding, correction::NoteDelivery>()
                .finish_action()
                .action::<correction::mover::Binding, correction::MoverDelivery>()
                .finish_action()
                .action::<correction::motion::Binding, correction::MotionDelivery>()
                .finish_action()
                .action::<generated::indexed::nested_source::motion::Binding, generated::indexed::nested_source::motion::Delivery>()
                .finish_action()
                .derived_artifact::<super::super::probe::Artifact>()
                .managed_computation::<super::super::probe::Computation>()
                .derived_artifact::<generated::operation::computation::Artifact>()
                .managed_computation::<generated::operation::computation::Computation>()
                .native_action::<mutation::Binding>()
                .finish_action()
                .native_action::<super::super::refinement::mutation::Binding>()
                .finish_action()
                .native_action::<protected::expectation::Binding>()
                .finish_action()
                .native_action::<source_authorization::expectation::NativeBinding>()
                .finish_action()
                .native_action::<source_authorization::expectation::CompletedBinding>()
                .finish_action()
                .native_action::<protected::status::Binding>()
                .finish_action()
                .operation::<protected::access::InspectBoxes>()
                .native_action::<authoring::Binding>()
                .finish_action()
                .native_action::<geometry::authoring::Binding>()
                .finish_action()
                .native_action::<geometry::refresh::Binding>()
                .finish_action()
                .finish(),
            generated::program::feature(),
            generated::indexed::authorized::program::feature(),
            generated::indexed::nested_source::program::feature(),
            generated::indexed::program::feature(),
            geometry::generated::program::feature(),
        ]
    }
}

pub struct ContributionContracts;
impl worth_query_decl::facade::application_schema::fragment::Registration<Catalog>
    for ContributionContracts
{
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<Catalog>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Catalog>, ApplicationSchemaDeclarationDenial>
    {
        Ok(
            // Declare this root's typed Source, fields, index and public bindings.
            // Its fixed contribution adds the rule and original decision reads.
            correction::declare(geometry::generated::declare(generated::declare(
                super::super::schema::declare(schema),
            )))
            .operation_managed_index_read::<query::PrefixBinding, _, _>(
                mutation::RenameItem::reference(),
            )
            .operation_shared_owner_managed_index_read::<query::PrefixBinding, _, _, _, _, _>(
                mutation::RenameItem::reference(),
                protected::access::grants::GrantResource::reference(),
            )
            .operation_shared_owner_managed_index_read::<query::PrefixBinding, _, _, _, _, _>(
                mutation::RenameItem::reference(),
                Shelves::reference(),
            )
            .operation_managed_index_read::<query::PrefixBinding, _, _>(
                super::super::authoring::AuthorCatalog::reference(),
            )
            .operation_managed_index_read::<source_authorization::NativeBinding, _, _>(
                super::super::authoring::AuthorCatalog::reference(),
            )
            .operation_read_field(
                super::super::authoring::AuthorCatalog::reference(),
                select_field::<_, _, _, CatalogName, _, _>(
                    CatalogRecords,
                    Item,
                    ItemFacts,
                    "ItemName",
                ),
            )
            .operation_managed_index_read::<super::super::refinement::ExactBinding, _, _>(
                mutation::RenameItem::reference(),
            )
            .operation_read_field(
                mutation::RenameItem::reference(),
                select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"),
            )
            .invariant(rule::definition()),
        )
    }
}
