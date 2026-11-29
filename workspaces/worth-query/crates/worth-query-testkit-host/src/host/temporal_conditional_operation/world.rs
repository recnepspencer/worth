pub use std::sync::Arc;
pub use std::time::{Duration, Instant};

pub use worth_query_host::facade::{
    admission, declaration::application_query::ApplicationQueryParameterSet, domain, primary_graph,
    runtime,
};

pub use super::adapters::{
    ClockController, ClockSource, ContactCounters, CourtroomClock, IdentityAdapter,
    IntentProjector, Invoker, PanicController, Predicate, PrincipalSource, ReplacementPredicate,
};
pub use super::contract::{self, TemporalReadyNode};
pub use super::schema::current_read::TemporalIntentCurrentReadBinding;
pub use super::schema::*;
use super::temporal_conditional_operation::writeback_grant::{SummaryBinding, SummaryHandler};
use worth_query_decl::facade::application_schema::fragment::select_field;

#[path = "world/amendment.rs"]
pub mod amendment;
#[path = "world/combined_amendment.rs"]
pub mod combined_amendment;
#[path = "world/program_amendment.rs"]
pub mod program_amendment;
#[path = "world/resources.rs"]
pub mod resources;
#[path = "world/scaled_amendment.rs"]
pub mod scaled_amendment;
#[path = "world/security.rs"]
pub mod security;
#[path = "world/seed.rs"]
pub mod seed;

#[allow(dead_code)] // Test targets use different subsets of the shared world fixture.
pub struct CourtroomWorld {
    pub application: primary_graph::WorthQueryPrimaryGraphApplicationRuntime<TemporalHostSchema>,
    pub clock: primary_graph::WorthQueryConditionalClockHandle<
        TemporalHostSchema,
        TemporalReadyNode,
        CourtroomClock,
    >,
    pub invariant: Arc<primary_graph::WorthQueryApplicationProjectionAuthority<TemporalHostSchema>>,
    pub clock_control: ClockController,
    pub predicate_panic: PanicController,
    pub reconstruction_panic: PanicController,
    pub preconditions_panic: PanicController,
    pub contacts: ContactCounters,
    pub installation: Arc<domain::WorthQueryInstalledPackageIndex>,
    pub amendment_ordinal: u8,
}

#[allow(dead_code)] // Test targets use different constructors from the shared world fixture.
impl CourtroomWorld {
    pub fn reinstall_conditional_runtime(
        &mut self,
    ) -> Result<
        primary_graph::WorthQueryConditionalRuntimeReinstallationReceipt,
        primary_graph::WorthQueryConditionalRuntimeInstallationDenial,
    > {
        let branch = self.application.current_world();
        {
            let host = self.application.product_runtime().clone();
            host.with_advancement(|phase| {
                self.application.reinstall_conditional_runtime(
                    &phase
                        .checked_execution_request_for(&host)
                        .expect("phase belongs to application"),
                    branch,
                )
            })
            .expect("installed host call opens")
        }
    }

    pub fn conditional_clock(
        &self,
    ) -> primary_graph::WorthQueryConditionalClockObservationPort<
        '_,
        TemporalHostSchema,
        TemporalReadyNode,
        CourtroomClock,
    > {
        self.application
            .with_host_advancement(|phase| {
                self.application
                    .on_branch(self.application.current_world())
                    .select(&phase)
                    .unwrap()
                    .conditional_clock(
                        &phase
                            .checked_execution_request_for(self.application.product_runtime())
                            .expect("phase belongs to application"),
                        &self.clock,
                    )
                    .unwrap()
            })
            .expect("installed host call opens")
    }

    pub fn publish(gate: &str) -> Self {
        Self::publish_with_unrelated_rows(gate, 0)
    }

    pub fn publish_with_unrelated_rows(gate: &str, unrelated_row_count: usize) -> Self {
        let contacts = ContactCounters::default();
        let (predicate, predicate_panic) = Predicate::controlled(contacts.clone());
        Self::publish_with_predicate(
            gate,
            unrelated_row_count,
            contacts,
            predicate,
            predicate_panic,
            None,
            None,
            None,
            1,
            true,
        )
    }

    pub fn publish_with_active_snapshot_limit(gate: &str, maximum: usize) -> Self {
        let contacts = ContactCounters::default();
        let (predicate, predicate_panic) = Predicate::controlled(contacts.clone());
        Self::publish_with_predicate(
            gate,
            0,
            contacts,
            predicate,
            predicate_panic,
            Some(maximum),
            None,
            None,
            1,
            true,
        )
    }

    pub fn publish_with_world_history_limit(gate: &str, maximum: u64) -> Self {
        let contacts = ContactCounters::default();
        let (predicate, predicate_panic) = Predicate::controlled(contacts.clone());
        Self::publish_with_predicate(
            gate,
            0,
            contacts,
            predicate,
            predicate_panic,
            None,
            Some(maximum),
            None,
            1,
            true,
        )
    }

    #[allow(dead_code)] // Shared by the certification crate's cost targets.
    pub fn publish_with_graph_work_limit(gate: &str, maximum: usize) -> Self {
        let contacts = ContactCounters::default();
        let (predicate, predicate_panic) = Predicate::controlled(contacts.clone());
        Self::publish_with_predicate(
            gate,
            0,
            contacts,
            predicate,
            predicate_panic,
            None,
            None,
            Some(maximum),
            1,
            true,
        )
    }

    #[allow(dead_code)] // Shared by the certification crate's cost targets.
    pub fn publish_with_intent_population(gate: &str, intent_row_count: usize) -> Self {
        let contacts = ContactCounters::default();
        let (predicate, predicate_panic) = Predicate::controlled(contacts.clone());
        Self::publish_with_predicate(
            gate,
            0,
            contacts,
            predicate,
            predicate_panic,
            None,
            None,
            None,
            intent_row_count,
            false,
        )
    }

    pub fn publish_replacement(gate: &str) -> Self {
        let contacts = ContactCounters::default();
        let (predicate, predicate_panic) = ReplacementPredicate::controlled(contacts.clone());
        Self::publish_with_predicate(
            gate,
            0,
            contacts,
            predicate,
            predicate_panic,
            None,
            None,
            None,
            1,
            true,
        )
    }

    pub fn publish_with_predicate<Provider>(
        gate: &str,
        unrelated_row_count: usize,
        contacts: ContactCounters,
        predicate: Provider,
        predicate_panic: PanicController,
        maximum_active_snapshots: Option<usize>,
        maximum_world_history: Option<u64>,
        maximum_concurrent_graph_work: Option<usize>,
        intent_row_count: usize,
        include_live_relations: bool,
    ) -> Self
    where
        Provider: domain::WorthQueryHostConditionalPredicateProvider<TemporalReadyNode> + 'static,
    {
        worth_query_host::facade::application_contribution::with_bootstrap_advancement(
            resources::bootstrap_execution_policy(unrelated_row_count),
            |phase| {

        let declaration = TemporalHostSchema::declaration().unwrap();
        let conditional_binding = contract::conditional_binding();
        let package = domain::WorthQueryPortableDomainPackage::new(
            domain::WorthQueryPortableDomainIdentity::new("temporal_host_courtroom", 1, 0),
        )
        .application_schema(declaration.clone())
        .domain_operation(contract::operation_definition().into_portable())
        .conditional_application_operation(conditional_binding.clone())
        .validate()
        .unwrap();
        let admitted = domain::WorthQueryInstallationAdmissionProfile::new("host", "courtroom")
            .admit(package)
            .unwrap();
        let query_resources = runtime::WorthQueryApplicationQueryResourceProfile::new(std::num::NonZeroUsize::new(maximum_concurrent_graph_work.unwrap_or(128)).expect("concurrent graph work is non-zero"));
        let installation = runtime::WorthQueryExecutionRuntimeInstaller::new()
            .application_query_resources(query_resources)
            .install(
                domain::WorthQueryInstallationGeneration::initial(),
                [admitted],
            )
            .unwrap();
        let (runtime, authority) = installation.into_parts();
        let installed_packages = runtime.retain_installed_packages();
        let schema = runtime
            .installed_packages()
            .bind_application_schema(declaration)
            .unwrap();
        let principal_binding = schema
            .principal_binding(TemporalPrincipalBinding::reference())
            .unwrap();
        let authentication = admit_identity_adapter(&schema);
        let operation = schema
            .installed_operation(ExecuteTemporal::reference())
            .unwrap();
        let query = schema
            .installed_query_binding::<TemporalIntentCurrentReadBinding>()
            .unwrap();
        let (clock_source, clock_control) = ClockSource::due();
        let conditional = runtime
            .installed_packages()
            .bind_conditional_application_operation(operation, &conditional_binding)
            .unwrap()
            .bind_node(TemporalReadyNode::reference())
            .unwrap()
            .bind_host_predicate_provider(predicate)
            .unwrap()
            .bind_named_clock::<CourtroomClock, _>(clock_source)
            .unwrap()
            .bind_temporal_intent_projection(
                query.into_query(),
                ApplicationQueryParameterSet::new(),
                IntentProjector::default(),
                domain::WorthQueryTemporalIntentBounds::new(8, 13, 8).unwrap(),
            )
            .unwrap();

        let mut graph = match (maximum_active_snapshots, maximum_world_history) {
            (Some(maximum_active_snapshots), None) => {
                worth_query_execution::facade::integration::prepare_primary_graph_with_active_snapshot_limit_for_test(
                    &phase,
                    &authority,
                    &runtime,
                    &schema,
                    maximum_active_snapshots,
                    resources::product_world_resources(1_024),
                )
                .unwrap()
            }
            (None, Some(maximum_world_history)) => {
                authority
                    .prepare_primary_graph(
                    &phase,
                        &runtime,
                        &schema,
                        resources::product_world_resources(maximum_world_history),
                    )
                    .unwrap()
            }
            (None, None) => authority
                .prepare_primary_graph(
                    &phase,
                    &runtime,
                    &schema,
                    resources::product_world_resources(1_024),
                )
                .unwrap(),
            (Some(_), Some(_)) => panic!("one installation capacity boundary per courtroom"),
        };
        let summary_binding = schema
            .installed_mutation_binding::<SummaryBinding>()
            .unwrap();
        graph
            .install_handler(&summary_binding, SummaryHandler)
            .unwrap();
        seed::seed_graph(
            &mut graph,
            &principal_binding,
            gate,
            unrelated_row_count,
            intent_row_count,
            include_live_relations,
        );
        let invariant = Arc::new(graph.retain_invariant_projection_authority());
        let (invoker, preconditions_panic) = Invoker::controlled(contacts.clone());
        let execution = primary_graph::WorthQueryTemporalOperationExecution::with_authorization(
            Arc::clone(&invariant),
            invoker,
            select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentIdentityField"),
            select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentLifecycleField"),
            "active".to_string(),
            "completed".to_string(),
            primary_graph::WorthQueryPublicTemporalOperationAuthorization,
        )
        .unwrap();
        let (principal_source, reconstruction_panic) = PrincipalSource::controlled(authentication);
        let reconstruction = primary_graph::WorthQueryTemporalReconstructionAccess::new(
            principal_binding,
            principal_source,
            select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentIdentityField"),
            "intent-1".to_string(),
        )
        .unwrap();
        let mut conditional_installation = graph
            .conditional_application_runtime_installation(
                &phase,
                runtime,
                authority,
                schema,
                primary_graph::SignalConditionalEvaluationBudget::development(),
            )
            .unwrap();
        let clock = conditional_installation
            .bind_temporal_operation(conditional, execution, reconstruction)
            .unwrap();
        let application = conditional_installation.publish(&phase).unwrap();
        Self {
            application,
            clock,
            invariant,
            clock_control,
            predicate_panic,
            reconstruction_panic,
            preconditions_panic,
            contacts,
            installation: installed_packages,
            amendment_ordinal: 0,
        }

            },
        ).expect("the declared courtroom policy admits installation")
    }
}

#[path = "world/admit_identity_adapter.rs"]
pub mod admit_identity_adapter;
pub use admit_identity_adapter::admit_identity_adapter;

#[path = "world/request_scope.rs"]
pub mod request_scope;
pub use request_scope::request_scope;
