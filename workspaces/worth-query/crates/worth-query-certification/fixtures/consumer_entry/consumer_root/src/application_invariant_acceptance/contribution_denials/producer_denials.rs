use std::marker::PhantomData;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_host::facade::application_installation::ApplicationBuildIdentity;

use worth_query_decl::facade::application_schema::{
    ApplicationInvariantExecutionPoint, ApplicationInvariantMarkerIdentity, ApplicationSchema,
    ApplicationSchemaComposition, ApplicationSchemaContribution,
    ApplicationSchemaContributionIdentity, ApplicationSchemaDeclaration,
    ApplicationSchemaDeclarationDenial,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationContribution, WorthQueryApplicationContributionContracts,
        WorthQueryApplicationContributionSetup, WorthQueryApplicationProducerBinding,
        WorthQueryApplicationProducerProvider, WorthQueryProducerApplicability,
        WorthQueryProducerInvariantRequirement, WorthQueryProducerLifecyclePosture,
        WorthQueryUndeclaredProducerDenial,
    },
    application_installation,
    primary_graph::{
        WorthQueryPrimaryGraphInstallationDenial, WorthQueryPrimaryGraphInstallationDenialKind,
    },
};
use worth_query_parameter_entry::{ParameterContribution, ParameterSchemaBinding};
use worth_query_topology_entry::{
    InitialPlanarProducer, InitialPlanarProvider, PlanarAnchorOutput, PlanarHandler,
    PlanarMutation, PlanarMutationBinding, PlanarOutputFamily, PlanarReadResult,
    PositivePlanarTurn, PositiveTurnRule, TopologyContribution, TopologySchemaBinding,
};

use super::{assert_contribution_denial, limits, validated_denial_program};

pub(super) fn run() {
    missing_provider_precedes_initializer();
    duplicate_provider_is_denied();
    ambiguous_applicability_precedes_callbacks();
    unbounded_denial_value::unbounded_denial_value_is_denied_before_initial_state();
}

mod unbounded_denial_value;

struct MissingProducerSchema;
impl TopologySchemaBinding for MissingProducerSchema {
    type PrincipalFragment = worth_query_topology_entry::PrincipalRecords;
}
impl ParameterSchemaBinding for MissingProducerSchema {}
impl worth_query_decl::facade::application_schema::fragment::Fragment for MissingProducerSchema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "MissingProducerSchema";
    type Bindings = worth_query_decl::facade::application_schema::fragment::NoBindings;
    type Members = (ProducerOmissionContribution, ParameterContribution);
}
impl ApplicationSchema for MissingProducerSchema {
    const OWNER: &'static str = "worth.query.certification.producer-denials";
    const NAME: &'static str = "MissingProducerSchema";
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        worth_query_decl::facade::application_schema::fragment::declare(Self)
    }
}
impl ApplicationSchemaComposition for MissingProducerSchema {
    type Contributions = (ProducerOmissionContribution, ParameterContribution);
}

struct DuplicateProducerSchema;
impl TopologySchemaBinding for DuplicateProducerSchema {
    type PrincipalFragment = worth_query_topology_entry::PrincipalRecords;
}
impl ParameterSchemaBinding for DuplicateProducerSchema {}
impl worth_query_decl::facade::application_schema::fragment::Fragment for DuplicateProducerSchema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "DuplicateProducerSchema";
    type Bindings = worth_query_decl::facade::application_schema::fragment::NoBindings;
    type Members = (DuplicateProducerContribution, ParameterContribution);
}
impl ApplicationSchema for DuplicateProducerSchema {
    const OWNER: &'static str = "worth.query.certification.producer-denials";
    const NAME: &'static str = "DuplicateProducerSchema";
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        worth_query_decl::facade::application_schema::fragment::declare(Self)
    }
}
impl ApplicationSchemaComposition for DuplicateProducerSchema {
    type Contributions = (DuplicateProducerContribution, ParameterContribution);
}

struct AmbiguousProducerSchema;
impl TopologySchemaBinding for AmbiguousProducerSchema {
    type PrincipalFragment = worth_query_topology_entry::PrincipalRecords;
}
impl ParameterSchemaBinding for AmbiguousProducerSchema {}
impl worth_query_decl::facade::application_schema::fragment::Fragment for AmbiguousProducerSchema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "AmbiguousProducerSchema";
    type Bindings = worth_query_decl::facade::application_schema::fragment::NoBindings;
    type Members = (AmbiguousProducerContribution, ParameterContribution);
}
impl ApplicationSchema for AmbiguousProducerSchema {
    const OWNER: &'static str = "worth.query.certification.producer-denials";
    const NAME: &'static str = "AmbiguousProducerSchema";
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        worth_query_decl::facade::application_schema::fragment::declare(Self)
    }
}
impl ApplicationSchemaComposition for AmbiguousProducerSchema {
    type Contributions = (AmbiguousProducerContribution, ParameterContribution);
}

fn missing_provider_precedes_initializer() {
    let setup_calls = Arc::new(AtomicUsize::new(0));
    let seed_calls = Arc::new(AtomicUsize::new(0));
    let result = application_installation::in_memory_program(
        validated_denial_program::<MissingProducerSchema>(),
        MissingProducerSchema::declaration().unwrap(),
        (Arc::clone(&setup_calls), Arc::clone(&setup_calls)),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        limits(),
        |_, _, _| {
            seed_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    );
    assert_contribution_denial(
        result,
        WorthQueryPrimaryGraphInstallationDenialKind::MissingProducerProvider,
    );
    assert_eq!(setup_calls.load(Ordering::SeqCst), 2);
    assert_eq!(seed_calls.load(Ordering::SeqCst), 0);
}

fn duplicate_provider_is_denied() {
    let setup_calls = Arc::new(AtomicUsize::new(0));
    let result = application_installation::in_memory_program(
        validated_denial_program::<DuplicateProducerSchema>(),
        DuplicateProducerSchema::declaration().unwrap(),
        (Arc::clone(&setup_calls), Arc::clone(&setup_calls)),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        limits(),
        |_, _, _| panic!("duplicate provider must deny before initial state"),
    );
    assert_contribution_denial(
        result,
        WorthQueryPrimaryGraphInstallationDenialKind::DuplicateProducerBinding,
    );
    assert_eq!(setup_calls.load(Ordering::SeqCst), 1);
}

fn ambiguous_applicability_precedes_callbacks() {
    let calls = Arc::new(AtomicUsize::new(0));
    let result = application_installation::in_memory_program(
        validated_denial_program::<AmbiguousProducerSchema>(),
        AmbiguousProducerSchema::declaration().unwrap(),
        (Arc::clone(&calls), Arc::clone(&calls)),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        limits(),
        |_, _, _| panic!("ambiguous applicability must deny before initial state"),
    );
    assert_contribution_denial(
        result,
        WorthQueryPrimaryGraphInstallationDenialKind::AmbiguousApplicableProducer,
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

struct ProducerOmissionContribution;

impl<Schema: TopologySchemaBinding> ApplicationSchemaContribution<Schema>
    for ProducerOmissionContribution
{
    const IDENTITY: ApplicationSchemaContributionIdentity =
        <TopologyContribution as ApplicationSchemaContribution<Schema>>::IDENTITY;

    type Members = <TopologyContribution as ApplicationSchemaContribution<Schema>>::Members;
}

impl<Schema: TopologySchemaBinding> WorthQueryApplicationContribution<Schema>
    for ProducerOmissionContribution
{
    type Configuration = Arc<AtomicUsize>;

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        declare_planar_producers(contracts)?;
        Ok(())
    }

    fn configure(
        calls: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        calls.fetch_add(1, Ordering::SeqCst);
        install_topology_behavior(setup)
    }
}

struct DuplicateProducerContribution;

impl<Schema: TopologySchemaBinding> ApplicationSchemaContribution<Schema>
    for DuplicateProducerContribution
{
    const IDENTITY: ApplicationSchemaContributionIdentity =
        <TopologyContribution as ApplicationSchemaContribution<Schema>>::IDENTITY;

    type Members = <TopologyContribution as ApplicationSchemaContribution<Schema>>::Members;
}

impl<Schema: TopologySchemaBinding> WorthQueryApplicationContribution<Schema>
    for DuplicateProducerContribution
{
    type Configuration = Arc<AtomicUsize>;

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        declare_planar_producers(contracts)?;
        Ok(())
    }

    fn configure(
        calls: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        calls.fetch_add(1, Ordering::SeqCst);
        install_topology_behavior(setup)?;
        setup.producer::<InitialPlanarProducer<Schema>>(InitialPlanarProvider::new(
            Arc::new(AtomicUsize::new(0)),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        ))?;
        setup.producer::<InitialPlanarProducer<Schema>>(InitialPlanarProvider::new(
            Arc::new(AtomicUsize::new(0)),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        ))
    }
}

struct AmbiguousProvider;

impl<Schema: TopologySchemaBinding>
    WorthQueryApplicationProducerProvider<Schema, AmbiguousProducer<Schema>> for AmbiguousProvider
{
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "worth.query.certification.ambiguous-provider.v1";

    fn operation_input(&self, source: &PlanarReadResult) -> PlanarMutation {
        worth_query_topology_entry::planar_producer_input(source)
    }

    fn idempotency_key(&self, _: &PlanarReadResult, source_identity: &[u8; 32]) -> u64 {
        worth_query_topology_entry::planar_source_key(source_identity)
    }
}

struct AmbiguousProducer<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> WorthQueryApplicationProducerBinding<Schema>
    for AmbiguousProducer<Schema>
{
    type Operation = PlanarMutationBinding<Schema>;
    type OutputFamily = PlanarOutputFamily;
    type Provider = AmbiguousProvider;

    const IDENTITY: &'static str = "worth.query.certification.ambiguous-producer.v1";
    type OutputRole = PlanarAnchorOutput<Schema>;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] =
        &[WorthQueryProducerApplicability::new(
            "planar",
            WorthQueryProducerLifecyclePosture::Initial,
        )];
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] =
        &[WorthQueryProducerInvariantRequirement::new(
            "PositivePlanarTurn",
            1,
            0,
            ApplicationInvariantExecutionPoint::CommitBoundary,
        )];
    const REUSE_POLICY: &'static str = "exact-source";
}

struct AmbiguousProducerContribution;

impl<Schema: TopologySchemaBinding> ApplicationSchemaContribution<Schema>
    for AmbiguousProducerContribution
{
    const IDENTITY: ApplicationSchemaContributionIdentity =
        <TopologyContribution as ApplicationSchemaContribution<Schema>>::IDENTITY;

    type Members = <TopologyContribution as ApplicationSchemaContribution<Schema>>::Members;
}

impl<Schema: TopologySchemaBinding> WorthQueryApplicationContribution<Schema>
    for AmbiguousProducerContribution
{
    type Configuration = Arc<AtomicUsize>;

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        declare_planar_producers(contracts)?;
        contracts.producer::<AmbiguousProducer<Schema>>()?;
        Ok(())
    }

    fn configure(
        calls: Self::Configuration,
        _: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn declare_planar_producers<Schema: TopologySchemaBinding>(
    contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    contracts
        .producer::<InitialPlanarProducer<Schema>>()?
        .producer::<worth_query_topology_entry::AlternatePlanarOutputProducer<Schema>>()?
        .producer::<worth_query_topology_entry::PlanarFinalOutputProducer<Schema>>()?
        .producer::<worth_query_topology_entry::PlanarFinalPreserveProducer<Schema>>()?;
    Ok(())
}

fn install_topology_behavior<Schema: TopologySchemaBinding>(
    setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.invariant(
        PositivePlanarTurn::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        |_| -> Result<PositiveTurnRule<Schema>, String> {
            panic!("producer denial must precede invariant factory execution")
        },
    )?;
    setup.handler::<PlanarMutationBinding<Schema>, _>(PlanarHandler)?;
    setup.handler::<worth_query_topology_entry::PlanarEditBinding<Schema>, _>(PlanarHandler)?;
    setup.handler::<worth_query_topology_entry::FinalPlanarMutationBinding<Schema>, _>(
        worth_query_topology_entry::FinalPlanarMutationHandler,
    )?;
    setup.handler::<worth_query_topology_entry::FinalPlanarPreserveBinding<Schema>, _>(
        worth_query_topology_entry::FinalPlanarPreserveHandler,
    )?;
    setup.handler::<worth_query_topology_entry::AlternatePlanarOutputBinding<Schema>, _>(
        worth_query_topology_entry::AlternatePlanarOutputHandler,
    )?;
    setup.handler::<worth_query_topology_entry::PriorCycleAdjustmentBinding<Schema>, _>(
        worth_query_topology_entry::PriorCycleAdjustmentHandler,
    )?;
    setup.handler::<worth_query_topology_entry::PlanarSourceAdjustmentBinding<Schema>, _>(
        worth_query_topology_entry::PlanarSourceAdjustmentHandler,
    )?;
    setup.handler::<worth_query_topology_entry::PlanarInitialAdjustmentBinding<Schema>, _>(
        worth_query_topology_entry::PlanarInitialAdjustmentHandler,
    )?;

    setup.handler::<worth_query_topology_entry::PlanarIslandCouplingBinding<Schema>, _>(
        worth_query_topology_entry::PlanarIslandCouplingHandler,
    )?;
    setup.handler::<worth_query_topology_entry::VertexReplacementBinding<Schema>, _>(
        worth_query_topology_entry::VertexReplacementHandler,
    )?;
    setup.producer::<worth_query_topology_entry::AlternatePlanarOutputProducer<Schema>>(
        worth_query_topology_entry::AlternatePlanarOutputProvider,
    )?;
    setup.producer::<worth_query_topology_entry::PlanarFinalOutputProducer<Schema>>(
        worth_query_topology_entry::PlanarFinalOutputProvider::default(),
    )?;
    setup.producer::<worth_query_topology_entry::PlanarFinalPreserveProducer<Schema>>(
        worth_query_topology_entry::PlanarFinalOutputProvider::default(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn complete_handler_registration_leaves_only_the_intended_producer_omission() {
        super::missing_provider_precedes_initializer();
    }
}
