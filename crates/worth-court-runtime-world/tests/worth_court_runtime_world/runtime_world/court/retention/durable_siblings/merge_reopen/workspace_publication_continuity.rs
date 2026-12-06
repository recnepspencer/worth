use super::*;
use worth_relational::facade::history::RelationalCommitReceipt;

#[test]
fn workspace_publication_continuity_reopens_after_retiring_the_replaced_roots() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let initial = root(&mut f, &request);
    let root_receipt = native_receipt(publish(&f, &request, initial, "root-edit"));
    let original = head(&f);
    let side = sibling(&f, &request, &original, "side");
    performed(publish(&f, &request, side, "side-edit"));

    let (first, first_receipt) = gesture(&f, &request, &original, "first");
    let (second, _) = gesture(&f, &request, &first, "second");
    drop(fork_gesture(&f, &request, &second, "unsettled"));
    let origins = [(&original, root_receipt), (&first, first_receipt)].map(|(branch, receipt)| {
        (
            branch.lifecycle_incarnation().ordinal(),
            branch.reference_generation().get(),
            receipt,
        )
    });
    for branch in [original, first] {
        drop(
            f.world
                .branch_port()
                .retire_product_branch_with_request(&branch, &request)
                .unwrap(),
        );
    }
    let selected = second.lifecycle_incarnation().ordinal();
    drop(second);

    let f = reopen_selected(f, &request);
    let serving = head(&f);
    assert_eq!(serving.lifecycle_incarnation().ordinal(), selected);
    let unsettled = named(&f, &request, "unsettled");
    let side = named(&f, &request, "side");
    let observations = f.world.observation_port();
    // The old roots are retired, so read back their actual occurrence data
    // through the original owner publications below.
    let authority = f.native.durability_authority();
    for (ordinal, generation, receipt) in origins {
        let subject = authority
            .discover_associated_effect(&request, &receipt)
            .unwrap()
            .unwrap();
        let effect = authority
            .readmit_associated_effect(&request, &subject)
            .unwrap();
        let original = observations
            .observe_home_original_publication(&request, effect)
            .unwrap();
        assert_eq!(original.native_receipt(), &receipt);
        assert_eq!(original.product_incarnation().ordinal(), ordinal);
        assert_eq!(original.product_generation().get(), generation);
        for receiver in [&serving, &unsettled] {
            assert!(observations
                .continues_workspace_publication(
                    receiver.lifecycle_incarnation(),
                    original.product_incarnation(),
                    generation
                )
                .unwrap());
            let selected = observations
                .observe_original_publication_ancestor(
                    &request,
                    receiver,
                    &worth_foundational::facade::RecordedProductBranchReference::Home(
                        original.after().clone(),
                    ),
                    NonZeroUsize::new(16),
                )
                .unwrap();
            assert_eq!(selected.selected_commit(), original.composite_commit());
            assert_eq!(
                selected.lifecycle_incarnation(),
                receiver.lifecycle_incarnation()
            );
        }
    }
    assert!(!observations
        .continues_workspace_publication(
            serving.lifecycle_incarnation(),
            side.lifecycle_incarnation(),
            side.reference_generation().get()
        )
        .unwrap());
    drop((serving, side, unsettled));
    f.finish(&request);
}

fn gesture(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    parent: &ProductBranchObservation,
    name: &str,
) -> (ProductBranchObservation, RelationalCommitReceipt) {
    let fork = fork_gesture(f, request, parent, name);
    let identity = fork.branch_identity().clone();
    let receipt = native_receipt(publish(f, request, fork, name));
    let candidate = f
        .world
        .observation_port()
        .observe_product_branch(&identity)
        .unwrap();
    f.world
        .branch_port()
        .adopt_workspace_root(request, parent, &candidate, Some(name))
        .unwrap();
    (candidate, receipt)
}

fn fork_gesture(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    parent: &ProductBranchObservation,
    name: &str,
) -> ProductBranchObservation {
    let plans = ProductBranchCreationPlans::new(
        RelationalBranchCreationPlan::ForkExact {
            target: BranchId(format!("{name}-native")),
        },
        SignalBranchCreationPlan::ReuseExact,
    );
    let intent = ProductBranchCreationIntent::from_source(name, plans)
        .unwrap()
        .for_workspace_gesture();
    let branches = f.world.branch_port();
    let RuntimeWorldBranchCreationOutcome::Performed(fork) = branches
        .create_home_product_branch(
            request,
            RuntimeWorldHomeBranchCreationRequest::new(
                parent.clone(),
                f.recorder.program_source(parent),
                intent,
            ),
            &RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap()
    else {
        panic!("workspace fork {name} must commit");
    };
    fork
}

fn native_receipt(outcome: WorldDurablePublicationOutcome) -> RelationalCommitReceipt {
    let WorldDurablePublicationOutcome::Performed(done) = outcome else {
        panic!("the durable publication must commit: {outcome:?}");
    };
    let receipt = done
        .component_results()
        .relational_commit_result()
        .unwrap()
        .semantic_result()
        .receipt()
        .clone();
    drop(done.consume());
    receipt
}
