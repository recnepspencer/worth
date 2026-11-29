#![allow(dead_code)] // This fixture is compiled by several independent certification targets.

use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{primary_graph, product};

pub use super::super::adapters::block_on;
pub use super::super::schema::*;
pub use super::{admit_identity_adapter, request_scope, CourtroomWorld};

pub enum AmendmentWidth {
    #[allow(dead_code)] // Exercised through certification targets that reuse this fixture.
    GateOnly,
    Full,
}

impl CourtroomWorld {
    pub fn amend_intent(&mut self, revision: u64, lifecycle: &str, gate: &str) {
        self.supersede_intent(revision, 5, lifecycle, "payload", gate);
    }

    #[allow(dead_code)] // Shared by the certification crate's invalidation targets.
    pub fn amend_gate_only(&mut self, gate: &str) {
        self.amendment_ordinal += 1;
        let branch = self.application.current_world();
        self.commit_amendment(
            branch,
            1,
            5,
            "active",
            "payload",
            gate,
            AmendmentWidth::GateOnly,
            self.amendment_ordinal,
        );
    }

    #[allow(dead_code)] // Shared by the certification crate's invalidation targets.
    pub fn intent_record_identity(&self) -> primary_graph::RelationalBridgeRecordIdentityParts {
        self.application
            .with_host_advancement(|phase| {
                self.application
                    .on_branch(self.application.current_world())
                    .select(&phase)
                    .expect("the selected product branch remains admitted")
                    .resolve_entity(
                        &phase,
                        select_field::<_, _, _, String, _, _>(
                            TemporalModel,
                            TemporalIntent,
                            IntentFacts,
                            "IntentIdentityField",
                        ),
                        "intent-1".to_string(),
                        &request_scope(),
                        primary_graph::WorthQueryPrincipalResolutionMode::Certification,
                    )
                    .expect("the courtroom intent must remain exactly resolvable")
                    .relational_record_identity_parts()
            })
            .expect("installed host call opens")
    }

    pub fn supersede_intent(&mut self, revision: u64, due: u64, lifecycle: &str, input: &str, gate: &str) {
        self.amendment_ordinal += 1;
        let branch = self.application.current_world();
        self.commit_amendment(
            branch,
            revision,
            due,
            lifecycle,
            input,
            gate,
            AmendmentWidth::Full,
            self.amendment_ordinal,
        );
    }

    pub fn change_input_after_query_admission(&self, input: &str) {
        let branch = self.application.current_world();
        self.commit_amendment(branch, 2, 11, "active", input, "ready", AmendmentWidth::Full, 0xED);
    }

    pub fn retry_input_change_on_branch(
        &self,
        branch: product::WorthQueryProductBranch,
        input: &str,
    ) -> primary_graph::WorthQueryApplicationCommitOutcome {
        self.compare_amendment(branch, 2, 11, "active", input, "ready", AmendmentWidth::Full, 0xEC)
    }

    pub fn change_input_on_branch(
        &self,
        branch: product::WorthQueryProductBranch,
        input: &str,
    ) -> primary_graph::WorthQueryApplicationCommitOutcome {
        self.change_input_on_branch_with_ordinal(branch, input, 0xEC)
    }

    pub fn change_input_on_branch_with_ordinal(
        &self,
        branch: product::WorthQueryProductBranch,
        input: &str,
        amendment_ordinal: u8,
    ) -> primary_graph::WorthQueryApplicationCommitOutcome {
        let selected = self
            .application
            .with_host_advancement(|phase| self.application.on_branch(branch).select(&phase).unwrap())
            .expect("installed host call opens");
        self.compare_amendment_program(
            selected,
            2,
            11,
            "active",
            input,
            "ready",
            AmendmentWidth::Full,
            amendment_ordinal,
        )
    }

    pub fn commit_amendment(
        &self,
        branch: product::WorthQueryProductBranch,
        revision: u64,
        due: u64,
        lifecycle: &str,
        input: &str,
        gate: &str,
        width: AmendmentWidth,
        amendment_ordinal: u8,
    ) -> primary_graph::WorthQueryApplicationCommitReceipt {
        let outcome = self.compare_amendment(branch, revision, due, lifecycle, input, gate, width, amendment_ordinal);
        let primary_graph::WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
            panic!("unexpected amendment outcome: {outcome:?}")
        };
        receipt
    }

    pub fn compare_amendment(
        &self,
        branch: product::WorthQueryProductBranch,
        revision: u64,
        due: u64,
        lifecycle: &str,
        input: &str,
        gate: &str,
        width: AmendmentWidth,
        amendment_ordinal: u8,
    ) -> primary_graph::WorthQueryApplicationCommitOutcome {
        let selected = self
            .application
            .with_host_advancement(|phase| self.application.on_branch(branch).select(&phase).unwrap())
            .expect("installed host call opens");
        self.compare_amendment_program(selected, revision, due, lifecycle, input, gate, width, amendment_ordinal)
    }

    pub fn compare_amendment_program(
        &self,
        selected: primary_graph::WorthQuerySelectedProductOperation<'_, TemporalHostSchema>,
        revision: u64,
        due: u64,
        lifecycle: &str,
        input: &str,
        gate: &str,
        width: AmendmentWidth,
        amendment_ordinal: u8,
    ) -> primary_graph::WorthQueryApplicationCommitOutcome {
        let schema = self.application.installed_schema();
        let principal_binding = schema.principal_binding(TemporalPrincipalBinding::reference()).unwrap();
        let authentication = admit_identity_adapter(schema);
        let request = request_scope();
        let external = block_on(authentication.authenticate((), &request)).unwrap();
        let branch = selected.product().product_branch();
        let principal = self
            .application
            .with_host_advancement(|phase| {
                selected
                    .resolve_authenticated_principal(
                        &phase,
                        &principal_binding,
                        &external,
                        &request,
                        primary_graph::WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap()
            })
            .expect("installed host call opens");
        let intent = self
            .application
            .with_host_advancement(|phase| {
                selected
                    .resolve_entity(
                        &phase,
                        select_field::<_, _, _, String, _, _>(
                            TemporalModel,
                            TemporalIntent,
                            IntentFacts,
                            "IntentIdentityField",
                        ),
                        "intent-1".to_string(),
                        &request,
                        primary_graph::WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap()
            })
            .expect("installed host call opens");
        let operation = schema.installed_operation(AmendTemporal::reference()).unwrap();
        let admission = self
            .application
            .with_host_advancement(|phase| {
                selected
                    .authorize_operation(&phase, &principal, &intent, &operation, Default::default(), &request)
                    .unwrap()
            })
            .expect("installed host call opens");
        let (_, projection, _) = self
            .application
            .with_host_advancement(|phase| {
                self.invariant
                    .project_admitted_operation(
                        &phase,
                        &admission,
                        |reader, scope| {
                            reader
                                .decision_field(
                                    scope,
                                    select_field::<_, _, _, u64, _, _>(
                                        TemporalModel,
                                        TemporalIntent,
                                        IntentFacts,
                                        "IntentRevisionField",
                                    ),
                                )
                                .unwrap();
                            reader
                                .decision_field(
                                    scope,
                                    select_field::<_, _, _, String, _, _>(
                                        TemporalModel,
                                        TemporalIntent,
                                        IntentFacts,
                                        "IntentLifecycleField",
                                    ),
                                )
                                .unwrap();
                            reader
                                .decision_field(
                                    scope,
                                    select_field::<_, _, _, String, _, _>(
                                        TemporalModel,
                                        TemporalIntent,
                                        IntentFacts,
                                        "IntentGateField",
                                    ),
                                )
                                .unwrap();
                            reader
                                .decision_field(
                                    scope,
                                    select_field::<_, _, _, u64, _, _>(
                                        TemporalModel,
                                        TemporalIntent,
                                        IntentFacts,
                                        "IntentDueField",
                                    ),
                                )
                                .unwrap();
                            reader
                                .decision_field(
                                    scope,
                                    select_field::<_, _, _, String, _, _>(
                                        TemporalModel,
                                        TemporalIntent,
                                        IntentFacts,
                                        "IntentInputField",
                                    ),
                                )
                                .unwrap();
                        },
                        worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap()
                    .into_parts()
            })
            .expect("installed host call opens");
        let mut effects = self
            .application
            .with_host_advancement(|phase| {
                let reads = self
                    .application
                    .begin_projected_application_read_attempt(
                        &phase,
                        admission,
                        projection,
                        worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap();
                reads
                    .complete_projected_dependencies(
                        &phase,
                        worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap()
                    .begin_effect_program()
            })
            .expect("installed host call opens");
        let intent = effects.existing_entity(&intent).unwrap();
        if matches!(width, AmendmentWidth::Full) {
            effects
                .write_field(
                    &intent,
                    select_field::<_, _, _, u64, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentRevisionField",
                    ),
                    revision,
                )
                .unwrap();
            effects
                .write_field(
                    &intent,
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentLifecycleField",
                    ),
                    lifecycle.to_string(),
                )
                .unwrap();
            effects
                .write_field(
                    &intent,
                    select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
                    due,
                )
                .unwrap();
            effects
                .write_field(
                    &intent,
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentInputField",
                    ),
                    input.to_string(),
                )
                .unwrap();
        }
        effects
            .write_field(
                &intent,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentGateField"),
                gate.to_string(),
            )
            .unwrap();
        let idempotency = primary_graph::WorthQueryApplicationIdempotencyBinding::for_host_commit::<
            TemporalHostSchema,
            AmendTemporal,
            _,
            _,
        >(&("amendment", amendment_ordinal), &("amendment", amendment_ordinal))
        .unwrap();
        let admitted_change = product::WorthQueryAdmittedChange::new(effects.finish().unwrap(), idempotency);
        self.application
            .on_branch(branch)
            .transaction()
            .apply(admitted_change)
            .commit()
            .expect("the admitted change and transaction select the same product occurrence")
    }
}
