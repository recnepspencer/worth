pub(crate) use worth_query_testkit_host::facade::host::temporal_conditional_operation::contribution_installation::checkpoint_transition::*;
use worth_query_testkit_document_retention::facade::directory_home::{
    unique_directory, with_directory_bootstrap, DirectoryHomeGuard,
};

#[test]
fn changing_an_authored_signals_provider_contract_refuses_before_effects() {
    let dir = unique_directory("temporal-program-transition");
    let predecessor = DirectoryHomeGuard::wrap(open_predecessor_directory(dir.clone()), dir);
    let (definition_commit, definition, authored_signal_generation) =
        publish_runtime_definition(&predecessor);
    let dir = predecessor.checkpoint_and_close_for_reopen();

    let ordinary_refused =
        with_directory_bootstrap(|phase| successor_request(dir.clone()).open_in_advancement(phase))
            .err()
            .expect("ordinary successor open must refuse the predecessor activation");
    assert!(
        ordinary_refused.transition_required().is_some(),
        "expected TransitionRequired, got {ordinary_refused:?}"
    );
    drop(ordinary_refused);

    let mut author_invoked = false;
    let refused = with_directory_bootstrap(|phase| {
        successor_with_incompatible_predicate(dir.clone())
            .with_program_transition(
                predecessor_request(dir.clone()),
                transition_resources(),
                |_source, _target| {
                    author_invoked = true;
                    unreachable!("Signal programme transition refuses before authoring")
                },
            )
            .open_in_advancement(phase)
    })
    .err()
    .expect("an incompatible authored predicate provider must refuse");
    assert!(
        !author_invoked,
        "author closure must not execute when Signal programme migration is refused"
    );
    use worth_query_host::facade::{
        WorthQueryAuthoredSignalPreservationOutcome,
        WorthQueryHomeProgramTransitionDenial as Denial,
        WorthQueryHomeProgramTransitionOpenPhase as Phase,
    };
    let Phase::Transition {
        home,
        cause:
            Denial::AuthoredSignalPreservation {
                outcome: WorthQueryAuthoredSignalPreservationOutcome::ProvenNoEffect,
                cause,
            },
        ..
    } = refused.phase()
    else {
        panic!("the persisted definition must refuse preservation: {refused:?}");
    };
    assert!(matches!(
        cause.as_ref(),
        worth_runtime_bridge::facade::BridgeAuthoredPreservationDenial::Definition { .. }
    ));
    assert!(home.home_program_transition_intent().is_none());
    drop(refused);

    // Predecessor Directory Home remains completely intact after both refusals.
    let reopened = DirectoryHomeGuard::wrap(open_predecessor_directory(dir.clone()), dir);
    let selected = reopened
        .with_host_advancement(|phase| {
            reopened
                .on_branch(reopened.current_world())
                .select(&phase)
                .unwrap()
        })
        .expect("installed host call opens");
    assert_eq!(
        selected.product().signal_generation_for_test(),
        authored_signal_generation
    );
    let reopened_commit = selected.product().selected_commit();
    assert_eq!(reopened_commit.ordinal(), definition_commit.ordinal());
    assert_eq!(
        reopened_commit.owner_identity().durable(),
        definition_commit.owner_identity().durable()
    );

    let conditional = reopened.conditional::<TemporalConditional>().unwrap();
    let installed = conditional.as_ref().as_ref().unwrap();
    let retained = selected_definition(&selected, installed) == definition;
    assert!(
        retained,
        "cold reopen reads the original runtime-authored definition"
    );
    record_reopen(
        "incompatible",
        reopened_commit.ordinal() - definition_commit.ordinal(),
        selected.product().signal_generation_for_test() - authored_signal_generation,
        retained,
    );
}

fn selected_definition(
    selected: &primary_graph::WorthQuerySelectedProductOperation<'_, TemporalHostSchema>,
    installed: &InstalledTemporalConditional,
) -> (
    worth_runtime_bridge::facade::BridgeConditionalContract,
    worth_runtime_bridge::facade::BridgeConditionalLocation,
) {
    let lowering = selected
        .admit_application_conditional_definition(
            &installed.clock,
            std::sync::Arc::clone(&installed.definition_predicate),
        )
        .unwrap()
        .check()
        .unwrap()
        .into_parts()
        .predecessor;
    (lowering.contract().clone(), lowering.location().clone())
}

fn publish_runtime_definition(
    predecessor: &DirectoryHomeGuard<TemporalHostSchema, LegacyTemporalProgram>,
) -> (
    worth_runtime_world::facade::CompositeCommitIdentity,
    AuthoredDefinition,
    u64,
) {
    let conditional = predecessor.conditional::<TemporalConditional>().unwrap();
    let installed = conditional.as_ref().as_ref().unwrap();
    let selected = predecessor
        .with_host_advancement(|phase| {
            predecessor
                .on_branch(predecessor.current_world())
                .select(&phase)
                .unwrap()
        })
        .unwrap();
    let initial_signal_generation = selected.product().signal_generation_for_test();
    let published = selected
        .publish_conditional_definition(
            &installed.clock,
            std::sync::Arc::clone(&installed.definition_predicate),
            &worth_query_host::facade::runtime::RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap();
    let primary_graph::WorthQueryConditionalDefinitionPublicationOutcome::Performed(publication) =
        published
    else {
        panic!("the original Home must durably publish a runtime-authored definition");
    };
    let selected = predecessor
        .with_host_advancement(|phase| {
            predecessor
                .on_branch(predecessor.current_world())
                .select(&phase)
                .unwrap()
        })
        .unwrap();
    let authored_signal_generation = selected.product().signal_generation_for_test();
    assert_eq!(authored_signal_generation, initial_signal_generation + 1);
    assert_eq!(
        selected.product().selected_commit(),
        publication.product_commit()
    );
    (
        *publication.product_commit(),
        selected_definition(&selected, installed),
        authored_signal_generation,
    )
}

type AuthoredDefinition = (
    worth_runtime_bridge::facade::BridgeConditionalContract,
    worth_runtime_bridge::facade::BridgeConditionalLocation,
);

#[test]
fn a_compatible_program_keeps_the_authored_definition_through_cold_reopen() {
    use worth_query_host::facade::{
        WorthQueryHomeProgramTransitionPlan as Plan, WorthQueryHomeProgramTransitionStep as Step,
    };
    let dir = unique_directory("compatible-temporal-program-transition");
    let predecessor = DirectoryHomeGuard::wrap(open_predecessor_directory(dir.clone()), dir);
    let (predecessor_commit, definition, signal_generation) =
        publish_runtime_definition(&predecessor);
    let dir = predecessor.checkpoint_and_close_for_reopen();

    let successor = with_directory_bootstrap(|phase| {
        successor_request(dir.clone())
            .with_program_transition(
                predecessor_request(dir.clone()),
                transition_resources(),
                |_, _| {
                    Ok(Plan {
                        target: 0,
                        schema_transition: None,
                        steps: vec![Step {
                            batches: Vec::new(),
                        }],
                    })
                },
            )
            .open_in_advancement(phase)
    })
    .unwrap();
    let successor = DirectoryHomeGuard::wrap(successor, dir);
    assert_successor_definition(&successor, &definition, signal_generation);
    let dir = successor.checkpoint_and_close_for_reopen();
    let successor =
        with_directory_bootstrap(|phase| successor_request(dir.clone()).open_in_advancement(phase))
            .unwrap();
    let successor = DirectoryHomeGuard::wrap(successor, dir);
    let (commit, signal, retained) = successor_definition(&successor, &definition);
    assert_eq!(commit, predecessor_commit.ordinal() + 1);
    assert_eq!(signal, signal_generation);
    assert!(
        retained,
        "cold reopen reads the original runtime-authored definition"
    );
    record_reopen(
        "compatible",
        commit - predecessor_commit.ordinal(),
        signal - signal_generation,
        retained,
    );
}

fn assert_successor_definition(
    home: &DirectoryHomeGuard<TemporalHostSchema, TemporalInstallationProgram>,
    definition: &AuthoredDefinition,
    signal_generation: u64,
) {
    let (_, signal, retained) = successor_definition(home, definition);
    assert_eq!(signal, signal_generation);
    assert!(retained);
}

fn successor_definition(
    home: &DirectoryHomeGuard<TemporalHostSchema, TemporalInstallationProgram>,
    definition: &AuthoredDefinition,
) -> (u64, u64, bool) {
    let selected = home
        .with_host_advancement(|phase| home.on_branch(home.current_world()).select(&phase).unwrap())
        .unwrap();
    let conditional = home.conditional::<TemporalConditional>().unwrap();
    let installed = conditional.as_ref().as_ref().unwrap();
    (
        selected.product().selected_commit().ordinal(),
        selected.product().signal_generation_for_test(),
        &selected_definition(&selected, installed) == definition,
    )
}

fn record_reopen(case: &str, world: u64, signal: u64, retained_definition: bool) {
    if let Some(directory) = std::env::var_os("WORTH_SIGNAL_PRESERVATION_ITF_DIR") {
        let path = std::path::PathBuf::from(directory).join(format!("{case}.itf.json"));
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({
                "states": [{
                    "world": world, "signal": signal, "retainedDefinition": retained_definition,
                }],
            }))
            .unwrap(),
        )
        .unwrap();
    }
}
