//! A real Store Home carrying one Bridge-authored conditional definition.
use super::{definition, WorldHomeFixture, WorldHomeFixtureRefusal};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::*;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_runtime_bridge::facade::*;
use worth_runtime_world::facade::RuntimeWorldClock;
use worth_signal::facade::durability::{
    DisclosureScopeKey, InputDependencyDigest, OverlayEntryKey,
};
use worth_signal::facade::{
    Aspect, AspectVersion, NodeEvaluationResult, SignalConditionalArtifactReuse,
    SignalConditionalVersionComparator,
};
use worth_store_application::{facade::DirectorySignalOverlay, *};

mod programme;
pub use programme::{open_with_authored_programme, reference_programme_value};

const CONDITIONAL: &str = "application-home-counter";

pub fn open_with_authored_conditional(
    request: ApplicationHomeRequest,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<WorldHomeFixture, WorldHomeFixtureRefusal> {
    open_authored(request, execution, None)
}

fn open_authored(
    request: ApplicationHomeRequest,
    execution: &ExecutionRequest<'_, '_>,
    topology: Option<bool>,
) -> Result<WorldHomeFixture, WorldHomeFixtureRefusal> {
    use WorldHomeFixtureRefusal as D;
    let recovered = recover_home(request, execution).map_err(|cause| D::Home(Box::new(cause)))?;
    let admitted = admit_home(recovered, execution).map_err(|cause| D::Home(Box::new(cause)))?;
    let native =
        readmit_relational(admitted, execution).map_err(|cause| D::Readmission(Box::new(cause)))?;
    let source = prepare_query_home_source(
        native,
        ApplicationHomeWorldDefinition::new(
            definition::bridge(),
            "application-world-home",
            definition::budgets(16),
            RuntimeWorldClock::new(Arc::new(worth_execution::time::TimeSampler::new(Arc::new(
                worth_execution::time::ControlledTime::with_source_identity(
                    0,
                    worth_foundational::time::ClockSourceIdentity::new(1),
                ),
            )))),
            ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                DeterminismContract::CanonicalBitwise,
                ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, None),
            ),
            None,
        ),
        execution,
    )
    .map_err(|cause| D::World(Box::new(cause)))?;
    let (_, bridge) = source.query_source_parts();
    let builder = programme_builder(bridge, topology);
    let mut bindings = Bindings(builder.retain_fresh_authored_bindings(execution).unwrap());
    let signal = readmit_query_signal(source, builder, &mut bindings, execution)
        .map_err(|cause| D::World(Box::new(cause)))?;
    signal.consume(|admitted| {
        let authored = Some(Arc::downgrade(&admitted.authored_assembly()));
        let home = readmit_query_world(
            worth_proof::SignalReadmitted::from_owner(admitted),
            execution,
        )
        .map_err(|cause| D::World(Box::new(cause)))?
        .consume(|home| home);
        Ok(WorldHomeFixture { home, authored })
    })
}

fn programme_builder(
    bridge: RuntimeBridge,
    topology: Option<bool>,
) -> Box<BridgeConditionalRuntimeBuilder> {
    use worth_signal::facade::SignalGraph;
    let mut graph = Box::new(SignalGraph::new());
    if let Some(successor) = topology {
        programme::nodes(&mut graph, successor);
    }
    let mut builder = Box::new(
        BridgeConditionalRuntimeBuilder::new(
            bridge,
            graph,
            worth_signal::facade::runtime::SignalConditionalEvaluationBudget::development(),
        )
        .unwrap(),
    );
    let incumbent = installation(2);
    if let Some(successor) = topology {
        let secondary = counter_definition(
            "application-home-secondary-counter",
            23,
            SignalConditionalVersionComparator::Tolerance(1),
        );
        let definitions = if successor {
            [secondary, incumbent]
        } else {
            [incumbent, secondary]
        };
        for definition in definitions {
            builder.install_owned_conditional(definition).unwrap();
        }
    } else {
        builder.install_owned_conditional(incumbent).unwrap();
    }
    builder
}

impl WorldHomeFixture {
    pub(super) fn authored_assembly(&self) -> Arc<BridgeReadmittedAuthoredAssembly> {
        self.authored
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .expect("the fixture owns the installed Bridge assembly")
    }

    pub fn pause_before_authored_signal_write(
        &self,
    ) -> worth_signal::facade::branch::SignalOwnerOperationPauseForTest {
        let assembly = self.authored_assembly();
        crate::host_interruption::signal_write::pause_before_signal_durable_write(
            &assembly.signal_owner().signal_operation_control_for_test(),
        )
    }

    pub fn authored_signal_generation(&self) -> u64 {
        let assembly = self.authored_assembly();
        assembly
            .signal_owner()
            .source_port()
            .observe(root(&assembly))
            .unwrap()
            .generation()
            .ordinal()
    }

    pub fn authored_conditional_overlay<'home>(
        &'home self,
        source: &'home worth_runtime_world::facade::ProductBranchObservation,
    ) -> (DirectorySignalOverlay<'home>, OverlayEntryKey) {
        let programme = self.admit_initial_program_source(source);
        let overlay = self.home.signal_overlay(source, &programme).unwrap();
        let assembly = self.authored_assembly();
        let key = OverlayEntryKey {
            node_id: installed(&assembly).signal_node(),
            input_dependency_digest: InputDependencyDigest::from_inputs(&[]).unwrap(),
            disclosure_scope_key: DisclosureScopeKey(CanonicalDigestId::new([1; 32])),
            schema_version_digest: overlay.schema_version(),
        };
        (overlay, key)
    }

    pub fn evaluate_authored_conditional(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        source: &worth_runtime_world::facade::ProductBranchObservation,
    ) -> u64 {
        let assembly = self.authored_assembly();
        let lowered = installed(&assembly);
        let conditional = assembly.conditional_execution(root(&assembly)).unwrap();
        let basis = conditional
            .admit_conditional_signal_basis(&lowered, source.basis().signal_basis())
            .unwrap();
        conditional
            .execute(
                *execution,
                &basis,
                BridgeConditionalExecutionRequest {
                    lowering: &lowered,
                    query_binding_identity: CONDITIONAL,
                    query_capability_identity: 1,
                    snapshot_identity: "selected-world-head",
                    truth_branch_identity: None,
                    bridge_snapshot_identity: None,
                    execution_identity: "demand",
                    attempt: 1,
                },
                &mut (),
            )
            .unwrap()
            .signal()
            .output_version()
    }

    pub fn prepare_authored_conditional_change(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        value: u64,
    ) -> BridgePreparedAuthoredDefinitionPublication {
        let assembly = self.authored_assembly();
        assembly
            .prepare_conditional_definition_publication(
                execution,
                root(&assembly),
                &installed(&assembly),
                installation(value),
            )
            .unwrap()
    }
}

fn root(assembly: &BridgeReadmittedAuthoredAssembly) -> DurableSignalBranchIdentity {
    let branches = assembly.signal_owner().source_port().branches().unwrap();
    assert_eq!(branches.len(), 1);
    branches[0].0
}

fn installed(
    assembly: &BridgeReadmittedAuthoredAssembly,
) -> Arc<BridgeInstalledConditionalLowering> {
    assembly
        .with_authored_branch(root(assembly), |view| {
            view.with_conditional_definitions(|items| {
                std::iter::from_fn(|| items.next())
                    .find(|lowering| lowering.contract().identity() == CONDITIONAL)
                    .unwrap()
            })
        })
        .unwrap()
}

fn installation(value: u64) -> BridgeOwnedConditionalInstallationRequest {
    counter_definition(
        CONDITIONAL,
        value,
        SignalConditionalVersionComparator::Exact,
    )
}

fn counter_definition(
    identity: &str,
    value: u64,
    output_comparator: SignalConditionalVersionComparator,
) -> BridgeOwnedConditionalInstallationRequest {
    BridgeOwnedConditionalInstallationRequest {
        contract: BridgeConditionalContract::new(BridgeConditionalContractParts {
            identity: Arc::from(identity),
            dependency_count: 0,
            condition_dependency_ordinals: Vec::new(),
            condition: BridgeConditionalCondition::OnDemand,
            dependency_comparator: SignalConditionalVersionComparator::Exact,
            output_comparator,
            artifact_reuse: SignalConditionalArtifactReuse::NotReusable,
        }),
        location: BridgeConditionalLocation::operation(identity),
        dependencies: Vec::new(),
        providers: BridgeConditionalProviderSet::new()
            .authored_trigger(Requested)
            .authored_compute(DerivedValue(value)),
    }
}

struct Bindings(BridgeFreshAuthoredBindings);

impl BridgeAuthoredInstallationBindings for Bindings {
    fn dependency(
        &mut self,
        _: DurableSignalBranchIdentity,
        _: BridgeSemanticClaimReference,
        description: &BridgeAuthoredDependencyDescription,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<BridgeSemanticDependencyCandidate, BridgeAuthoredReadmissionDenial> {
        self.0.dependency(description, execution)
    }

    fn providers(
        &mut self,
        _: DurableSignalBranchIdentity,
        contract: &BridgeConditionalContract,
        location: &BridgeConditionalLocation,
        descriptions: &BridgeAuthoredProviderDescriptions,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<BridgeConditionalProviderSet, BridgeAuthoredReadmissionDenial> {
        self.0
            .providers(contract, location, descriptions, execution)
    }
}

struct Requested;
struct DerivedValue(u64);

impl BridgeConditionalProviderSemantics for Requested {
    type SemanticContract = &'static str;

    fn semantic_contract(&self) -> Self::SemanticContract {
        "application-home-requested-v1"
    }

    fn retained_heap_bytes(
        &self,
        _: &Self::SemanticContract,
    ) -> Result<BridgeConditionalProviderHeapRetention, BridgeConditionalProviderRetentionOverflow>
    {
        Ok(BridgeConditionalProviderHeapRetention::none())
    }
}

impl BridgeConditionalProviderSemantics for DerivedValue {
    type SemanticContract = u64;

    fn semantic_contract(&self) -> Self::SemanticContract {
        self.0
    }

    fn retained_heap_bytes(
        &self,
        _: &Self::SemanticContract,
    ) -> Result<BridgeConditionalProviderHeapRetention, BridgeConditionalProviderRetentionOverflow>
    {
        Ok(BridgeConditionalProviderHeapRetention::none())
    }
}

impl BridgeConditionalTriggerProvider for Requested {
    fn requested(&self) -> bool {
        true
    }
}

impl BridgeConditionalComputeProvider for DerivedValue {
    fn compute(&self, _: &mut dyn std::any::Any) -> Result<NodeEvaluationResult, String> {
        Ok(NodeEvaluationResult::from_version(
            AspectVersion::from_updates([(Aspect::new(0), self.0)]),
        ))
    }
}

impl BridgeAuthoredConditionalProvider for Requested {
    fn authored_description(&self) -> BridgeAuthoredProviderDescription {
        BridgeAuthoredProviderDescription::new(
            BoundaryProtocolIdentity::new("worth.court.application-home-requested"),
            BoundaryProtocolVersion::new(1),
            Vec::<u8>::new(),
        )
    }

    fn readmit_authored_provider(
        &self,
        description: &BridgeAuthoredProviderDescription,
        _: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, BridgeAuthoredProviderDenial> {
        self.admit_authored_source_version(description)?;
        Ok(Self)
    }
}

impl BridgeAuthoredConditionalProvider for DerivedValue {
    fn authored_description(&self) -> BridgeAuthoredProviderDescription {
        BridgeAuthoredProviderDescription::new(
            BoundaryProtocolIdentity::new("worth.court.application-home-derived-value"),
            BoundaryProtocolVersion::new(1),
            self.0.to_be_bytes().to_vec(),
        )
    }

    fn readmit_authored_provider(
        &self,
        description: &BridgeAuthoredProviderDescription,
        _: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, BridgeAuthoredProviderDenial> {
        self.admit_authored_source_version(description)?;
        let payload = description
            .payload()
            .try_into()
            .map_err(|_| BridgeAuthoredProviderDenial::InvalidPayload)?;
        Ok(Self(u64::from_be_bytes(payload)))
    }
}
