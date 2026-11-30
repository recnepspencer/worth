//! Cold-residency courts for historical forks of cold naming state:
//! - A fork at the reopened checkpoint's head shares the head's rows: neither
//!   preparation nor post-durable installation reads a naming page.
//! - A fork behind the last acknowledged checkpoint shares its group state too:
//!   it reads no page, and neither it nor its first regroup ever opens a
//!   `GROUP_LOG` page, its own branch's, a sibling's or a fork ancestor's.

use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_relational::facade::aggregate_identity::AggregateMemberRole;
use worth_relational::facade::durability::{
    RelationalCheckpointArtifactPolicy, RelationalDurableColdSource,
    RelationalDurableMemberLocator, RelationalNativeCheckpoint,
};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::lineage::{
    PersistentNameIdentity, PersistentNameKey, PersistentNameSelection,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::cold_recovery::{capture_external_checkpoint, immutable_source};
use worth_testkit_relational::durable_medium::TestDurableMedium;

use super::bounded_naming_fixture::{
    create_named_entities, durable_named_runtime, observe_branch, publish_group_partition,
    reopen_named, GROUP_SCHEME,
};
use super::naming_branch_root_and_dissolve::fork_retained_at;

/// Captures `runtime` to `medium` and acknowledges it, so branches read the new
/// checkpoint and earlier commits survive only in its group log.
fn acknowledge_checkpoint(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    medium: &Arc<TestDurableMedium>,
) -> RelationalNativeCheckpoint {
    let source: Arc<dyn RelationalDurableColdSource> = medium.clone();
    let checkpoint = runtime
        .durability_authority()
        .native_checkpoint_with_policy(
            request,
            request.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &[],
                source: Some(source),
            },
        )
        .unwrap();
    medium.file_checkpoint(checkpoint.clone());
    request
        .run_native_with_checkpoint(|context| checkpoint.acknowledge_selected(request, context))
        .unwrap()
        .0
        .unwrap();
    checkpoint
}

fn group_log_pages(checkpoint: &RelationalNativeCheckpoint) -> Vec<RelationalDurableMemberLocator> {
    super::selected_directory::read_native(checkpoint)
        .naming
        .group_log
        .into_iter()
        .filter(|page| page.first.first() == Some(&14))
        .map(|page| page.member)
        .collect()
}

/// The groups holding the first three of `names` at `branch`'s head.
fn groups_on(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    names: &[PersistentNameIdentity],
) -> [Option<PersistentNameKey>; 3] {
    let observed = observe_branch(runtime, branch).observation();
    runtime
        .with_persistent_names_at_observation(request, &observed, |view| {
            [0, 1, 2].map(|at| view.group_of_member(GROUP_SCHEME, &names[at]))
        })
        .unwrap()
}

#[test]
fn historical_fork_behind_a_checkpoint_shares_group_state_without_opening_group_log_pages() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = durable_named_runtime(&medium, u64::MAX / 4);
    let main = producer.main_branch_identity().branch_id().clone();

    let (_, entities, names) = create_named_entities(
        request,
        &producer,
        &main,
        &["r15-g-a".into(), "r15-g-b".into(), "r15-g-c".into()],
    );
    let _ = publish_group_partition(
        request,
        &producer,
        &main,
        entities[0],
        "r15-main-g1",
        vec![vec![
            (names[0], AggregateMemberRole::Anchor),
            (names[1], AggregateMemberRole::Interior),
        ]],
    );
    let g1 = producer
        .with_persistent_names_at_observation(
            request,
            &observe_branch(&producer, &main).observation(),
            |v| v.group_of_member(GROUP_SCHEME, &names[0]).unwrap(),
        )
        .unwrap();

    let sibling = BranchId("r15-sibling".into());
    fork_retained_at(
        request,
        &producer,
        &observe_branch(&producer, &main),
        &sibling,
    )
    .unwrap();
    let _ = publish_group_partition(
        request,
        &producer,
        &sibling,
        entities[0],
        "r15-sibling-g",
        vec![vec![
            (names[0], AggregateMemberRole::Anchor),
            (names[2], AggregateMemberRole::Interior),
        ]],
    );

    // Advance main past `retained` and acknowledge a checkpoint over it, so
    // main's groups at `retained` survive only in the checkpoint's pages.
    let retained = observe_branch(&producer, &main);
    let _ = publish_group_partition(
        request,
        &producer,
        &main,
        entities[0],
        "r15-main-g2",
        vec![vec![
            (names[1], AggregateMemberRole::Anchor),
            (names[2], AggregateMemberRole::Interior),
        ]],
    );
    let checkpoint = acknowledge_checkpoint(request, &producer, &medium);
    let pages = group_log_pages(&checkpoint);
    assert_eq!(
        pages.len(),
        3,
        "expected separate single-branch GROUP_LOG pages for main, sibling and main"
    );
    let read_before = medium.members_read();
    assert!(pages.iter().all(|page| !read_before.contains(page)));

    let hist_child = BranchId("r15-hist-child".into());
    fork_retained_at(request, &producer, &retained, &hist_child)
        .expect("historical fork must share main's group state");
    assert_eq!(
        medium.members_read(),
        read_before,
        "a fork behind a checkpoint must read no checkpoint member"
    );
    let on_child = || groups_on(request, &producer, &hist_child, &names);
    assert_eq!(on_child(), [Some(g1), Some(g1), None]);

    // The fork's group state, not only its name index, is main's at `retained`:
    // a member joining g1 keeps it, and main's own later group stays main's.
    let _ = publish_group_partition(
        request,
        &producer,
        &hist_child,
        entities[0],
        "r15-child-g1",
        vec![vec![
            (names[0], AggregateMemberRole::Anchor),
            (names[1], AggregateMemberRole::Interior),
            (names[2], AggregateMemberRole::Interior),
        ]],
    );
    assert_eq!(on_child(), [Some(g1); 3]);
    let on_main = groups_on(request, &producer, &main, &names);
    assert!(on_main[1].is_some() && on_main[1] == on_main[2] && on_main[0] != on_main[1]);

    let opened = medium.members_read();
    assert!(
        pages.iter().all(|page| !opened.contains(page)),
        "neither a historical fork nor its first regroup opens a GROUP_LOG page"
    );

    // A second checkpoint writes the fork's groups out; a reopened runtime
    // reads the same ones.
    let sealed = acknowledge_checkpoint(request, &producer, &medium);
    let source = immutable_source(&sealed, &medium);
    let reopened = reopen_named(request, sealed, source, &medium, u64::MAX / 4);
    let reread = |branch| groups_on(request, &reopened, branch, &names);
    assert_eq!(
        (reread(&hist_child), reread(&main)),
        ([Some(g1); 3], on_main)
    );
}

#[test]
fn historical_fork_at_a_cold_checkpoint_head_reads_no_naming_page() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = durable_named_runtime(&medium, u64::MAX / 4);
    let main = producer.main_branch_identity().branch_id().clone();

    // Create enough named entities across batches to span multiple cold naming
    // index pages on `main`, plus a live group partition.
    let mut all_entities = Vec::new();
    let mut all_names = Vec::new();
    for b in 0..24usize {
        let keys: Vec<String> = (0..16).map(|i| format!("r15-e-{b:02}-{i:02}")).collect();
        let (_, e, n) = create_named_entities(request, &producer, &main, &keys);
        all_entities.extend(e);
        all_names.extend(n);
    }
    let _ = publish_group_partition(
        request,
        &producer,
        &main,
        all_entities[0],
        "r15-tight-g1",
        vec![vec![
            (all_names[0], AggregateMemberRole::Anchor),
            (all_names[1], AggregateMemberRole::Interior),
        ]],
    );
    let g1 = producer
        .with_persistent_names_at_observation(
            request,
            &observe_branch(&producer, &main).observation(),
            |v| v.group_of_member(GROUP_SCHEME, &all_names[0]).unwrap(),
        )
        .unwrap();

    let (ck, _) = capture_external_checkpoint(request, &producer);
    let dir = super::selected_directory::read_native(&ck);
    let index_name_pages: Vec<_> = dir
        .naming
        .branches
        .iter()
        .flat_map(|b| &b.pages)
        .filter(|p| p.first.first() == Some(&6) && p.last.first() == Some(&6))
        .map(|p| p.member)
        .collect();
    assert!(
        !index_name_pages.is_empty() && !group_log_pages(&ck).is_empty(),
        "fixture must emit pure cold INDEX_NAME and GROUP_LOG pages"
    );

    // Reopen with a tight historical working-set budget (~1 full naming page), so
    // a page read would be evicted and read again.
    let source = immutable_source(&ck, &medium);
    let reopened = reopen_named(request, ck, source.clone(), &medium, 64 * 1024);
    let basis_c1 = observe_branch(&reopened, &main);

    // Advance main with a new named entity and group change so forking at
    // `basis_c1` hides them from the fork's index, naming basis, and groups.
    let (_, _, post_names) = create_named_entities(request, &reopened, &main, &["r15-post".into()]);
    let _ = publish_group_partition(
        request,
        &reopened,
        &main,
        all_entities[0],
        "r15-tight-g2",
        vec![vec![
            (all_names[1], AggregateMemberRole::Anchor),
            (all_names[2], AggregateMemberRole::Interior),
        ]],
    );

    let reads_before = source.naming_page_reads.lock().unwrap().len();
    let hist_child = BranchId("r15-tight-child".into());
    fork_retained_at(request, &reopened, &basis_c1, &hist_child)
        .expect("historical fork under tight cache must succeed");

    // This cutoff equals the cold base's head. Group undo and naming filters
    // use resident overlays, so every cold page has a read count of zero here.
    assert_eq!(
        source.naming_page_reads.lock().unwrap().len(),
        reads_before,
        "neither preparation nor installation of a fork at the checkpoint's head reads a page"
    );

    // Verify child installed intact historical naming, index, and group state
    // and can continue committing named entities cleanly.
    let child_obs = observe_branch(&reopened, &hist_child).observation();
    reopened
        .with_persistent_names_at_observation(request, &child_obs, |v| {
            assert!(v
                .resolve(
                    PersistentNameKey::Entity(all_names[0]),
                    &PersistentNameSelection::Exact,
                )
                .result
                .is_ok());
            assert!(v
                .resolve(
                    PersistentNameKey::Entity(post_names[0]),
                    &PersistentNameSelection::Exact,
                )
                .result
                .is_err());
            assert_eq!(v.group_of_member(GROUP_SCHEME, &all_names[0]), Some(g1));
        })
        .unwrap();
    let (_, _, child_new) =
        create_named_entities(request, &reopened, &hist_child, &["r15-child-new".into()]);
    let child_after = observe_branch(&reopened, &hist_child).observation();
    reopened
        .with_persistent_names_at_observation(request, &child_after, |v| {
            assert!(v
                .resolve(
                    PersistentNameKey::Entity(child_new[0]),
                    &PersistentNameSelection::Exact,
                )
                .result
                .is_ok());
        })
        .unwrap();
}

#[test]
fn fork_behind_a_checkpoint_of_a_deep_fork_chain_keeps_the_chains_groups() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = durable_named_runtime(&medium, u64::MAX / 4);
    let mut current = producer.main_branch_identity().branch_id().clone();

    let (_, entities, names) = create_named_entities(
        request,
        &producer,
        &current,
        &["r16-a".into(), "r16-b".into(), "r16-c".into()],
    );
    // Build a 10-ancestor chain where each branch publishes one group partition
    // (producing 10 distinct single-branch primary GROUP_LOG pages).
    for level in 0..10usize {
        let pair = if level % 2 == 0 {
            vec![
                (names[0], AggregateMemberRole::Anchor),
                (names[1], AggregateMemberRole::Interior),
            ]
        } else {
            vec![
                (names[0], AggregateMemberRole::Anchor),
                (names[2], AggregateMemberRole::Interior),
            ]
        };
        let _ = publish_group_partition(
            request,
            &producer,
            &current,
            entities[0],
            &format!("r16-lvl-{level}"),
            vec![pair],
        );
        if level + 1 < 10 {
            let next = BranchId(format!("r16-chain-{}", level + 1));
            fork_retained_at(
                request,
                &producer,
                &observe_branch(&producer, &current),
                &next,
            )
            .unwrap();
            current = next;
        }
    }
    let expected = groups_on(request, &producer, &current, &names);
    assert!(expected[0].is_some() && expected[0] == expected[2]);

    let retained = observe_branch(&producer, &current);
    let _ = publish_group_partition(
        request,
        &producer,
        &current,
        entities[0],
        "r16-post",
        vec![vec![
            (names[1], AggregateMemberRole::Anchor),
            (names[2], AggregateMemberRole::Interior),
        ]],
    );
    let checkpoint = acknowledge_checkpoint(request, &producer, &medium);
    assert!(group_log_pages(&checkpoint).len() >= 10);

    let child = BranchId("r16-deep-hist-child".into());
    fork_retained_at(request, &producer, &retained, &child).unwrap();
    assert_eq!(groups_on(request, &producer, &child, &names), expected);
}
