//! Reclaim optional Signal pages using the Home's admitted World retirement.
use super::world_branch_retirement::{create_branch, publish_round};
use std::path::{Path, PathBuf};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableProductBranchReference;
use worth_store_application::facade::PhysicalReclaimBudget;
use worth_store_testkit_application_oracle::{home_opening, world_home};

#[test]
fn retired_signal_overlay_tree_reclaims_after_reopen_and_keeps_the_live_sibling() {
    let directory = tempfile::tempdir().unwrap();
    let policy = crate::workload::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let open = || {
        world_home::open_with_derived_signal(
            home_opening::request(
                directory.path(),
                crate::workload::runtime_builder(crate::schema_transition::SOURCE),
            ),
            &request,
        )
        .unwrap()
    };
    let fixture = open();
    let bootstrap = fixture.bootstrap_root(&request);
    let main = publish_round(&fixture, &request, bootstrap.product_branch().clone(), 0);
    drop(bootstrap);

    let discarded = create_branch(&fixture, &request, &main, "discarded-overlay", true, true);
    let live = create_branch(&fixture, &request, &main, "live-overlay", true, true);
    let archived = create_branch(&fixture, &request, &main, "archived-overlay", true, true);
    let expected = world_home::reference_signal_value(&request);
    let (discarded_reference, discarded_key) = fixture
        .persist_derived_signal_overlay_for(&discarded, &request, expected)
        .unwrap();
    let (live_reference, live_key) = fixture
        .persist_derived_signal_overlay_for(&live, &request, expected)
        .unwrap();
    let (archived_reference, archived_key) = fixture
        .persist_derived_signal_overlay_for(&archived, &request, expected)
        .unwrap();
    let discarded_path = overlay_root(directory.path(), discarded_reference);
    let live_path = overlay_root(directory.path(), live_reference);
    let archived_path = overlay_root(directory.path(), archived_reference);
    assert!(discarded_path.is_dir());
    assert!(live_path.is_dir());
    assert!(archived_path.is_dir());

    fixture
        .home
        .world()
        .branch_port()
        .archive_branch(&request, archived.lifecycle_incarnation())
        .unwrap();
    let archived_cache = fixture
        .home
        .signal_overlay(&archived, &fixture.admit_initial_program_source(&archived))
        .unwrap();
    assert_eq!(
        archived_cache.lookup_or_recompute(
            0,
            archived_key,
            &request,
            |bytes| Some(u64::from_be_bytes(bytes.try_into().ok()?)),
            |_| Err("archive lost its retained page"),
        ),
        Ok(expected)
    );

    drop(
        fixture
            .home
            .world()
            .branch_port()
            .retire_product_branch_with_request(&discarded, &request)
            .unwrap(),
    );
    assert!(
        fixture
            .persist_derived_signal_overlay_for(&discarded, &request, expected)
            .is_none(),
        "the old admitted observation cannot restore a retired overlay root",
    );
    let retired_cache = fixture
        .home
        .signal_overlay(
            &discarded,
            &fixture.admit_initial_program_source(&discarded),
        )
        .unwrap();
    assert_eq!(
        retired_cache.lookup_or_recompute(
            0,
            discarded_key,
            &request,
            |_| Some(0),
            |_| Ok::<_, ()>(expected),
        ),
        Ok(expected),
        "retirement disconnects the old cache even while its bytes are present",
    );
    let too_small = PhysicalReclaimBudget::new(8, 1);
    fixture
        .home
        .storage()
        .reclaim_within_budget(&request, too_small)
        .unwrap();
    assert!(
        discarded_path.is_dir(),
        "a one-byte budget cannot delete a page"
    );
    drop((discarded, live, archived, main));
    crate::process::application::world_occurrence_readmission::close(fixture.home, &request);

    let reopened = open();
    assert!(
        discarded_path.is_dir(),
        "the retired pages survived the process boundary"
    );
    let reclaimed = reopened
        .home
        .storage()
        .reclaim_within_budget(&request, PhysicalReclaimBudget::new(64, 16 << 20))
        .unwrap();
    assert!(reclaimed.retired_bytes > 1);
    assert!(
        reclaimed.retired_artifacts >= 3,
        "page, head, and branch directory"
    );
    assert!(!discarded_path.exists());
    assert!(live_path.is_dir());
    assert!(archived_path.is_dir());
    let live = reopened
        .home
        .world()
        .observation_port()
        .observe_installed_product_branches(&request)
        .unwrap();
    let sibling = live
        .branches()
        .iter()
        .find(|branch| branch.branch_identity().name().as_str() == "live-overlay")
        .unwrap();
    let cache = reopened
        .home
        .signal_overlay(sibling, &reopened.admit_initial_program_source(sibling))
        .unwrap();
    let value = cache
        .lookup_or_recompute(
            0,
            live_key,
            &request,
            |bytes| Some(u64::from_be_bytes(bytes.try_into().ok()?)),
            |_| Err("live sibling page was removed"),
        )
        .unwrap();
    assert_eq!(value, expected);
}

fn overlay_root(home: &Path, reference: DurableProductBranchReference) -> PathBuf {
    let branch = reference.incarnation();
    home.join("families/signal-overlays").join(format!(
        "{:016x}-{:016x}",
        branch.owner().slot().get(),
        branch.ordinal()
    ))
}
