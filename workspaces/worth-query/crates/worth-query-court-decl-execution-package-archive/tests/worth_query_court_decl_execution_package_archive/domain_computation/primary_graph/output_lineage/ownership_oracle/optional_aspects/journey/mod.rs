//! Actual Query reads and installed producer completion.
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::Application;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::ANCHOR;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::*;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::facade::application_query::ApplicationQueryParameterSet;

pub fn demand<Schema: BirthSchema>(
    runtime: &Application<Schema>,
    required: bool,
) -> Result<Arc<WorthQueryOutputDemandSettlement>, WorthQueryOutputDemandDenial> {
    demand_with_contacts(
        runtime,
        required,
        1,
        WorthQueryOutputSettlementPosture::Performed,
    )
}
pub fn demand_with_contacts<Schema: BirthSchema>(
    runtime: &Application<Schema>,
    required: bool,
    contacts: usize,
    posture: WorthQueryOutputSettlementPosture,
) -> Result<Arc<WorthQueryOutputDemandSettlement>, WorthQueryOutputDemandDenial> {
    demand_expected(runtime, required, contacts, posture, Expected::Immediate)
        .map(|settlement| settlement.expect("ordinary completed journey"))
}
pub enum Expected {
    Immediate,
    Materialized,
    RequiredAdmission,
}
pub fn materializing_demand<Schema: BirthSchema>(
    runtime: &Application<Schema>,
) -> Arc<WorthQueryOutputDemandSettlement> {
    demand_expected(
        runtime,
        true,
        if Schema::RENEW_OUTPUT { 3 } else { 2 },
        WorthQueryOutputSettlementPosture::Performed,
        Expected::Materialized,
    )
    .unwrap()
    .expect("materialization successor completed")
}
pub fn required_successor_admission(
    runtime: &Application<crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::own_effect::MaterializingSchema>,
) {
    assert!(demand_expected(
        runtime,
        true,
        1,
        WorthQueryOutputSettlementPosture::Performed,
        Expected::RequiredAdmission
    )
    .unwrap()
    .is_none());
}
pub fn demand_expected<Schema: BirthSchema>(
    runtime: &Application<Schema>,
    required: bool,
    contacts: usize,
    posture: WorthQueryOutputSettlementPosture,
    expected: Expected,
) -> Result<Option<Arc<WorthQueryOutputDemandSettlement>>, WorthQueryOutputDemandDenial> {
    let _observation = matches!(expected, Expected::Materialized | Expected::RequiredAdmission).then(
        worth_query_execution::facade::domain_computation::WorthQueryExecutionObservation::install_on_this_thread);
    let scope = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    let external = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authentication::authenticate_external(
        runtime.installed_schema(),
        "alice",
        Duration::from_secs(60),
        &scope,
    );
    let binding = runtime
        .installed_schema()
        .installed_query_binding::<PlanarReadBinding<Schema>>()
        .unwrap();
    runtime
        .with_application_advancement(&scope, |phase| {
            let execution = phase
                .checked_execution_request_for((*runtime.runtime_for_test()).product_runtime_for_test())
                .unwrap();
            let branch = runtime.current_world();
            let principal_binding = runtime
                .installed_schema()
                .principal_binding(ConsumerPrincipalBinding::reference())
                .unwrap();
            let selected = runtime.on_branch(branch).select(&phase).unwrap();
            let entity = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
                    ANCHOR.to_owned(),
                    &scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let root = entity.entity_id_for_test();
            let read_source = || {
                let selected = runtime.on_branch(branch).select(&phase).unwrap();
                let principal = selected.resolve_authenticated_principal(
                    &phase, &principal_binding, &external, &scope,
                    WorthQueryPrincipalResolutionMode::Ordinary).unwrap();
                let entity = selected.resolve_entity(&phase, select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"), ANCHOR.to_owned(), &scope,
                    WorthQueryPrincipalResolutionMode::Ordinary).unwrap();
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &entity);
                let plan = selected
                    .admit_application_query(
                        &phase,
                        binding.query(),
                        &access,
                        ApplicationQueryParameterSet::new(),
                        WorthQueryProductQueryControls::new(NonZeroUsize::new(1).unwrap(), &scope),
                    )
                    .unwrap();
                runtime
                    .execute_application_query_one_shot(&phase, plan)
                    .unwrap()
                    .into_admitted_disclosed()
                    .into_output_demand_source()
            };
            let mut demand = if required {
                runtime.admit_required_output_demand_for_test::<Family>(
                    &execution,
                    read_source(),
                    runtime.output_demand_resource_profile().limits(),
                )
            } else {
                runtime.admit_output_demand::<Family>(
                    &phase,
                    read_source(),
                    runtime.output_demand_resource_profile().limits(),
                )
            }?;
            let disclosure = read_source();
            let mut advanced = runtime.advance_program_output_demand_for_test(
                &execution,
                &phase,
                &mut demand,
                &external,
                &scope,
                branch,
                disclosure,
            )?;
            let mut original_roster = None;
            let mut original_output_revision = None;
            if matches!(expected, Expected::Materialized | Expected::RequiredAdmission) {
                assert!(matches!(advanced, WorthQueryOutputDemandAdvance::Progressed), "the original born-stale publication progressed without settling current");
                let locator = (*(*runtime.runtime_for_test().primary_provider_for_test().graph_for_test()).layout_for_test()).field_locator_for_test("Body", select_field::<_, _, _, <SourceContent as RecordSelection>::Value, _, _>(TopologyRecords, Body, SourceNotes, "SourceContent").aspect(), "SourceSelection").unwrap();
                demand.assert_born_stale_absence_for_test(runtime, &phase, &execution, root, locator, |receipt| {
                    original_roster = Some(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::court::own_effect::observe_performed_receipt(runtime, &phase, receipt, WorthQueryApplicationOutputPosture::Create));
                    if matches!(expected, Expected::Materialized) {
                        original_output_revision = Some(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::court::output_revision::created(runtime, &phase, receipt));
                    }
                }, matches!(expected, Expected::RequiredAdmission).then(|| (read_source(), &external, &scope)));
                if matches!(expected, Expected::RequiredAdmission) { return Ok(None); }
                // This is a new authenticated current disclosure on the SAME demand,
                // only after the exact original born-stale transition was proven.
                advanced = runtime.advance_program_output_demand_for_test(
                    &execution, &phase, &mut demand, &external, &scope, branch, read_source(),
                )?;
                if Schema::RENEW_OUTPUT {
                    assert!(matches!(advanced, WorthQueryOutputDemandAdvance::Progressed),
                        "P2's change to the actual query input needs fresh source disclosure before P3");
                    demand.assert_changed_successor_for_test(runtime, &phase, &execution, root, |receipt| {
                        let p2 = crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::court::output_revision::created(runtime, &phase, receipt);
                        let p1 = original_output_revision.expect("independently observed P1 creator");
                        assert_eq!(p2.0, p1.0, "same original full-GEN output");
                        assert_ne!(p2.1, p1.1, "P2 actually created a newer Native field revision");
                        let p2_roster = crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::court::own_effect::observe_performed_receipt(runtime, &phase, receipt, WorthQueryApplicationOutputPosture::Preserve);
                        assert_eq!(&p2_roster, original_roster.as_ref().unwrap());
                        original_output_revision = Some(p2);
                    });
                    advanced = runtime.advance_program_output_demand_for_test(
                        &execution, &phase, &mut demand, &external, &scope, branch, read_source(),
                    )?;
                }
            }
            let WorthQueryOutputDemandAdvance::Settled(settlement) = advanced else {
                panic!("the synchronous real MODE2 handler must settle")
            };
            if let Some(original) = original_roster {
                demand.assert_preserve_successor_for_test(runtime, root, contacts);
                assert_eq!(settlement.producer_identity(), <Preserve<Schema> as WorthQueryApplicationProducerBinding<Schema>>::IDENTITY);
                assert_eq!(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::court::own_effect::observe_performed_receipt(runtime, &phase, settlement.application_commit_receipt().expect("real successor receipt"), WorthQueryApplicationOutputPosture::Preserve), original, "all four native IDs/generations and real incidence survive the executed Preserve");
            }
            if let Some(original) = original_output_revision {
                crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::court::output_revision::preserved(runtime, &phase, &settlement, original);
            }
            assert_eq!(settlement.producer_contacts_in_this_demand(), contacts);
            assert_eq!(settlement.posture(), posture);
            assert_eq!(
                settlement.is_stably_reused(),
                matches!(
                    posture,
                    WorthQueryOutputSettlementPosture::StableReused
                        | WorthQueryOutputSettlementPosture::RecoveredStableReused
                )
            );
            Ok(Some(settlement))
        })
        .unwrap()
}

pub fn materialize_source_in_phase<Schema: BirthSchema>(
    runtime: &Application<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
) {
    use worth_relational::facade::transactions::*;
    let scope = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    let execution = phase
        .checked_execution_request_for((*runtime.runtime_for_test()).product_runtime_for_test())
        .unwrap();
    let source = runtime
        .on_branch(runtime.current_world())
        .select(phase)
        .unwrap()
        .resolve_entity(
            phase,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            ANCHOR.to_owned(),
            &scope,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let field = select_field::<_, _, _, <SourceContent as RecordSelection>::Value, _, _>(
        TopologyRecords,
        Body,
        SourceNotes,
        "SourceContent",
    );
    let native = runtime
        .installed_schema()
        .native_contracts()
        .aspect(field.entity(), field.aspect())
        .unwrap();
    let contract = native.contract();
    let patch = worth_foundational::facade::PortableRecordAspectPatch::new([
        worth_foundational::facade::PortableAspectPatchOperation::SetWhole {
            basis: worth_foundational::facade::PortableAspectContractBasis::from_contract(contract),
            value: worth_foundational::facade::ContractValidationInput::Struct(
                worth_foundational::facade::StructAspectValue::new([(
                    worth_foundational::facade::FieldKey::new(field.field()).unwrap(),
                    StringApplicationValueBinding::encode(&"complete-required-content".to_owned())
                        .unwrap(),
                )])
                .unwrap(),
            ),
        },
    ]);
    let batch =
        WorkerIntentBatch::new("materialize-optional-source-aspect").push(MutationIntent::Entity(
            EntityMutationIntent::ApplyAspectPatch(ApplyEntityAspectPatchIntent {
                mode: Default::default(),
                entity_id: source.entity_id_for_test(),
                aspect_patch: patch,
            }),
        ));
    worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation_on_application(
        &execution, runtime, batch,
    );
}
