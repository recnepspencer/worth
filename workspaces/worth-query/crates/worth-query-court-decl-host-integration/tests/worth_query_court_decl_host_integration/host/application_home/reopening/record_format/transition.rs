//! A completed programme transition can leave an older checkpoint selected.
use super::*;
use worth_query_decl::facade::{
    application_program::*, application_schema::fragment::RecordSelection,
};
use worth_query_host::facade::{
    application_contribution::{
        with_bootstrap_advancement_from_request, WorthQueryApplicationContributionTuple,
        WorthQueryBootstrapAdvancementPhase,
    },
    application_installation::{WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster},
    domain::WorthQueryInstalledApplicationSchema,
    home_program_transition::*,
    primary_graph::{
        SignalConditionalEvaluationBudget, WorthQueryPrimaryGraphBootstrap,
        WorthQueryPrimaryGraphInstallationDenial,
    },
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
    WorthQueryHomeProgramTransitionOpenPhase, WorthQueryHomeProgramTransitionPlan,
    WorthQueryHomeProgramTransitionStep,
};
use worth_query_testkit_host::facade::host::{
    application_runtime_surface as identity, program_transition_successor,
};

#[test]
fn reopen_omits_checkpoint_format_after_an_uncovered_program_transition() {
    let directory = fixture::location();
    let build = ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap();
    let lease = checkpoint_capture::lease(256 << 20);
    let request = worth_execution::ExecutionRequest::leased(&lease);
    let writer = transition_request::<original::Schema, original::Program>(
        directory.clone(),
        build,
        (original::Runtime::new(),),
        seed_original,
    );
    let original_home = with_bootstrap_advancement_from_request(request, |phase| {
        writer.open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| opening_failed("seed the original Home", &refused));
    let checkpoint = original_home.checkpoint(&request).unwrap();
    original_home.close(&request).unwrap().reclaim();

    let predecessor = transition_request::<original::Schema, original::Program>(
        directory.clone(),
        build,
        (original::Runtime::new(),),
        |_, _, _| panic!("existing predecessor cannot initialize"),
    );
    let successor = transition_request::<required::Schema, required::Program>(
        directory.clone(),
        build,
        (required::Runtime::new(),),
        |_, _, _| panic!("existing successor cannot initialize"),
    );
    let transition = successor.with_program_transition(
        predecessor,
        program_transition_successor::resources(),
        plan_format_upgrade,
    );
    let transitioned = with_bootstrap_advancement_from_request(request, |phase| {
        transition.open_in_advancement(&phase)
    })
    .unwrap();
    match transitioned {
        Ok(home) => {
            let retained = home.inspect_checkpoint(&request).unwrap();
            assert_eq!(retained.journals[0].covered, checkpoint.covered().0);
            assert!(retained.journals[0].head > retained.journals[0].covered);
        }
        Err(refused)
            if matches!(
                refused.phase(),
                WorthQueryHomeProgramTransitionOpenPhase::Successor(_)
            ) =>
        {
            // The durable binding can finish before successor service attaches.
            // The next open independently checks that the successor was recorded.
            drop(refused);
        }
        Err(refused) => opening_failed("commit the format transition", &refused),
    }

    let reopen = transition_request::<later::Schema, later::Program>(
        directory.clone(),
        build,
        (later::Runtime::new(),),
        |_, _, _| panic!("existing Home cannot initialize"),
    );
    let refused = with_bootstrap_advancement_from_request(request, |phase| {
        reopen.open_in_advancement(&phase)
    })
    .unwrap()
    .err()
    .expect("format three requires a transition");
    let phase = refused.phase();
    let binding = refused.transition_required().unwrap_or_else(|| {
        panic!(
            "expected a Home transition refusal, got {:?}",
            phase.physical_denial()
        )
    });
    assert_eq!(
        binding.recorded().selected().identity(),
        required::Program::IDENTITY.as_str()
    );
    assert_eq!(
        binding.requested().selected().identity(),
        later::Program::IDENTITY.as_str()
    );
    if let Some(stale) = phase.checkpoint_recovery_denial() {
        panic!(
            "the original checkpoint cannot describe the post-transition document format: {:?}",
            stale.native_recovery_cause()
        );
    }
    drop(refused);
    std::fs::remove_dir_all(directory).unwrap();
}

fn transition_request<Schema, Program>(
    directory: std::path::PathBuf,
    build: ApplicationBuildIdentity,
    configuration: <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    initial_state: impl FnOnce(
            &WorthQueryBootstrapAdvancementPhase<'_>,
            &mut WorthQueryPrimaryGraphBootstrap<Schema>,
            &WorthQueryInstalledApplicationSchema<Schema>,
        ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
        + 'static,
) -> WorthQueryApplicationHomeRequest<'static, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    let declaration = ApplicationSchemaDeclaration::from_schema_owner().unwrap();
    let program = ApplicationProgramAuthoring::<Schema, Program>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    WorthQueryApplicationHomeRequest::new(
        WorthQueryApplicationHomeLocation::Directory(directory),
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        configuration,
        build,
        WorthQueryApplicationLimits::new(
            identity::world_resources(),
            Default::default(),
            SignalConditionalEvaluationBudget::development(),
        ),
        initial_state,
    )
}

fn plan_format_upgrade(
    source: &WorthQueryHomeProgramTransitionReadSource<'_, '_>,
    target: &WorthQueryHomeProgramTransitionTarget<'_>,
) -> Result<WorthQueryHomeProgramTransitionPlan, WorthQueryPrimaryGraphInstallationDenial> {
    let (source_schema_id, source_schema_version_id) = source
        .schema_registry()
        .authoritative_schema_basis()
        .unwrap()
        .unwrap();
    let (target_schema_id, target_schema_version_id) = target
        .schema_registry()
        .authoritative_schema_basis()
        .unwrap()
        .unwrap();
    let kind = target.entity_kind("Entry").unwrap();
    let rows = source.entities("Entry", 4)?;
    let [row] = rows.records() else {
        panic!("one committed document");
    };
    let field = target
        .planned_field(
            "Entry",
            required::Row::COL.document.aspect(),
            required::Row::COL.document.field(),
        )
        .unwrap();
    let batch = WorkerIntentBatch::new("upgrade-document").push(MutationIntent::Entity(
        EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
            entity_id: row.entity_id,
            fields: AspectFieldPatch::from_locator(
                field,
                AspectValue::String(r#"{"format":2,"text":"committed record"}"#.into()),
            )
            .into(),
        }),
    ));
    Ok(WorthQueryHomeProgramTransitionPlan {
        target: 0,
        schema_transition: Some((
            ProposedSchemaTransition {
                source_schema_id,
                source_schema_version_id,
                target_schema_id: target_schema_id.clone(),
                target_schema_version_id,
                diff_atoms: vec![SchemaDiffAtom::new(
                    SchemaElementRef::new(
                        SchemaElementKind::Field,
                        target_schema_id,
                        target_schema_version_id,
                        Some(kind),
                        "document",
                    ),
                    vec![SchemaStratum::PublicationContract],
                    SchemaPublicationImpact::ObservableSurfaceChanged,
                    SchemaSubscriberImpact::None,
                    HistoricalInterpretationSensitivity::NotSensitive,
                    SchemaDiffDetail::FreeText {
                        detail: "publish the rewritten canonical document".into(),
                        declared_intent: FreeFormSchemaDiffIntent::Additive,
                    },
                )],
            },
            None,
        )),
        steps: vec![WorthQueryHomeProgramTransitionStep {
            batches: vec![batch],
        }],
    })
}
