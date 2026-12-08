use super::world_branch_retirement::publish_round;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::{home_opening, world_home::VolatileSignalFixture};

#[test]
fn directory_volatile_input_updates_without_publication_and_reopens_absent() {
    let directory = tempfile::tempdir().unwrap();
    let policy = crate::workload::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let open = || {
        VolatileSignalFixture::open(
            home_opening::request(
                directory.path(),
                crate::workload::runtime_builder(crate::schema_transition::SOURCE),
            ),
            &request,
        )
        .unwrap()
    };
    let fixture = open();
    let root = fixture.world.bootstrap_root(&request);
    let main = publish_round(&fixture.world, &request, root.product_branch().clone(), 0);
    drop(root);
    assert_eq!(fixture.demand(&request, main), 2);
    let world = fixture.world.home.world();
    let main = world
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    let head = main.durable_product_reference().unwrap().unwrap();
    let source = fixture.world.home.standalone_signal_source().unwrap();
    let signal_branch = source.branches().unwrap()[0].0;
    let signal_head = source.observe(signal_branch).unwrap();
    let media = fixture.world.home.storage().media_counter_observer();
    let before = media.snapshot();
    let wake = fixture.update(&request, &main, 7);
    assert!(fixture.take_wake(&request, &main, 4).is_none());
    assert_eq!(
        fixture.take_wake(&request, &main, 5).unwrap().id(),
        wake.id()
    );
    let after = media.snapshot();
    assert_eq!(
        before, after,
        "a volatile update and wake dispatch did no Store I/O"
    );
    assert_eq!(source.observe(signal_branch).unwrap(), signal_head);
    let current = world
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    assert_eq!(current.durable_product_reference().unwrap(), Some(head));
    assert_eq!(fixture.sample(&current), Some(7));

    let program = fixture.world.admit_initial_program_source(&current);
    let overlay = fixture
        .world
        .home
        .signal_overlay(&current, &program)
        .unwrap();
    let [input, joined, steady] = fixture.overlay_keys(overlay.schema_version());
    let scope = steady.disclosure_scope_key;
    let page = directory.path().join("families/signal-overlays");
    for key in [input, joined] {
        assert!(overlay
            .persist(0, scope, &request, &[(key, b"live")])
            .is_none());
        assert!(
            !page.exists(),
            "the rejected input cone never reached physical page publication"
        );
    }
    assert!(overlay
        .persist(0, scope, &request, &[(steady, b"stable")])
        .is_some());
    assert!(overlay
        .persist(
            0,
            scope,
            &request,
            &[(joined, b"live"), (steady, b"wrong replacement")]
        )
        .is_none());
    assert_eq!(
        overlay.lookup_or_recompute(
            0,
            steady,
            &request,
            |bytes| Some(bytes.to_vec()),
            |_| Err("the rejected page displaced the existing leaf"),
        ),
        Ok(b"stable".to_vec()),
    );
    assert_eq!(fixture.demand(&request, current), 16);
    drop(main);
    super::world_occurrence_readmission::close(fixture.world.home, &request);

    let reopened = open();
    let head = reopened
        .world
        .home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    assert_eq!(reopened.sample(&head), None);
    assert!(reopened.take_wake(&request, &head, 100).is_none());
    assert_eq!(reopened.demand(&request, head), 2);
    super::world_occurrence_readmission::close(reopened.world.home, &request);
}
