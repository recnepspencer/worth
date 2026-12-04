pub(crate) use worth_query_testkit_host::facade::host::temporal_conditional_operation::contribution_installation::checkpoint_transition::*;
use worth_query_testkit_document_retention::facade::directory_home::{
    unique_directory, with_directory_bootstrap, DirectoryHomeGuard,
};

#[test]
fn refused_program_upgrade_preserves_the_runtime_authored_signal_head_across_reopen() {
    let dir = unique_directory("temporal-program-transition");
    let predecessor = DirectoryHomeGuard::wrap(open_predecessor_directory(dir.clone()), dir);
    let (definition_commit, definition, authored_signal_generation) = {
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
        let primary_graph::WorthQueryConditionalDefinitionPublicationOutcome::Performed(
            publication,
        ) = published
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
    };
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

    // D16 Directory Home program transition currently supports Relational-only
    // programme transitions; TemporalHostSchema carries a Signal conditional
    // contribution and must refuse cleanly before invoking the author closure.
    let mut author_invoked = false;
    let refused = with_directory_bootstrap(|phase| {
        successor_request(dir.clone())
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
    .expect("D16 transition must refuse Signal programme migration before authoring");
    assert!(
        !author_invoked,
        "author closure must not execute when Signal programme migration is refused"
    );
    assert!(
        format!("{refused:?}")
            .contains("authored Signal programme migration requires its later migration phase"),
        "expected explicit Signal programme migration refusal, got {refused:?}"
    );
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
    assert_eq!(selected_definition(&selected, installed), definition);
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
