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
    assert!(continues(&first, &root));
    assert!(!continues(&first, &unrelated));
    branches
        .adopt_workspace_root(&request, &root, &first, Some("First"))
        .unwrap();
    assert!(continues(&first, &root));
    let late = publish(&court, &root, "9");
    assert!(continues(&unadopted, &root));
    assert!(!continues(&unadopted, &late));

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
    let outstanding = gesture(&court, &request, &second, "outstanding");
    let next = fork(&court, &request, &second, "ordinary");
    branches
        .adopt_product_root(&request, &second, &next)
        .unwrap();
    assert!(!continues(&next, &root));
    assert!(!continues(&next, &second));
    let next_gesture = gesture(&court, &request, &next, "next-gesture");
    assert!(!continues(&next_gesture, &root));
    assert!(!continues(&next_gesture, &second));
    assert!(continues(&outstanding, &root));
    assert!(continues(&outstanding, &first));
    assert!(continues(&outstanding, &second));
    assert!(!continues(&outstanding, &next));

    close(
        &court,
        &request,
        &[
            &outstanding,
            &next_gesture,
            &late,
            &first,
            &second,
            &unrelated,
            &unadopted,
        ],
    );
    drop((
        root,
        unrelated,
        first,
        unadopted,
        late,
        second,
        next,
        outstanding,
        next_gesture,
    ));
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
