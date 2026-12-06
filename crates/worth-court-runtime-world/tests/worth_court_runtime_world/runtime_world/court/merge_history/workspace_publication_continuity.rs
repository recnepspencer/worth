use super::*;

#[test]
fn only_settled_workspace_predecessors_carry_publications_to_the_serving_root() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile();
    let root = publish(&court, &court.bootstrap(), "5");
    let unrelated = publish(&court, &fork(&court, &request, &root, "side"), "6");
    let first = publish(&court, &gesture(&court, &request, &root, "first"), "7");
    let unadopted = publish(&court, &gesture(&court, &request, &root, "unadopted"), "8");
    let branches = court.world.branch_port();
    let observations = court.world.observation_port();
    let continues = |receiver: &ProductBranchObservation, source: &ProductBranchObservation| {
        observations
            .continues_workspace_publication(
                receiver.lifecycle_incarnation(),
                source.lifecycle_incarnation(),
                source.reference_generation().get(),
            )
            .unwrap()
    };
    assert!(!continues(&first, &root));
    branches
        .adopt_workspace_root(&request, &root, &first, Some("First"))
        .unwrap();
    assert!(continues(&first, &root));
    let late = publish(&court, &root, "9");

    let second = publish(&court, &gesture(&court, &request, &first, "second"), "10");
    branches
        .adopt_workspace_root(&request, &first, &second, Some("Second"))
        .unwrap();
    assert!(continues(&second, &root));
    assert!(continues(&second, &first));
    assert!(!continues(&second, &unrelated));
    assert!(!continues(&second, &unadopted));
    assert!(!continues(&second, &late));
    assert!(!continues(&first, &root));
    let next = fork(&court, &request, &second, "ordinary");
    branches
        .adopt_product_root(&request, &second, &next)
        .unwrap();
    assert!(!continues(&next, &root));
    assert!(!continues(&next, &second));

    close(
        &court,
        &request,
        &[&late, &first, &second, &unrelated, &unadopted],
    );
    drop((root, unrelated, first, unadopted, late, second, next));
    court.finish();
}

fn gesture(
    court: &Court,
    request: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
    name: &str,
) -> ProductBranchObservation {
    let intent = ProductBranchCreationIntent::from_source(name, plans(true, true, name))
        .unwrap()
        .for_workspace_gesture();
    match court
        .world
        .branch_port()
        .create_product_branch(
            request,
            source.clone(),
            intent,
            &RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap()
    {
        RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
        other => panic!("workspace gesture {name}: {other:?}"),
    }
}
