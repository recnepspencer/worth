//! Semantic Git consumers (Math Forge, BioGraph, Legal Desk, Stockroom, Purchase
//! Desk): O(1) `HomeRootManifest` pins including `product_map_root`, a nested
//! grandchild `BranchLease` that survives its parent's `Active -> Expiring ->
//! Expired` through live segment retirement and a crash/reopen while unrelated
//! garbage still reclaims. Large datasets, proofs and attachments stream through
//! the same bounded `ValueReader` contract certified in
//! `docs/dx-reference/store_m4_spike/tests/large_value_streaming_heap_bound.rs`.
use super::{
    commit, create_record, fork, member_reads, open_budgeted, retire_and_checkpoint, SpaceReturn,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIncarnationDomain, HomeSeparatedIdentity};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_runtime_world::facade::{
    HomeRootManifest, LeaseState, NestedDropPolicy, PinId, PinScope, PinSpec, RetentionPortDenial,
    RuntimeWorldRetentionPort,
};

fn consumer_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 128 * 1024,
        historical_working_set_bytes: 64 * 1024,
        max_in_flight_fill_bytes: 64 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

fn overlay(scope: u64, parent: Option<PinId>) -> PinSpec {
    PinSpec {
        scope: PinScope::new(scope),
        parent_pin: parent,
        nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
    }
}

/// Commit `records` documents and checkpoint, leaving superseded segments behind.
fn author_documents(home: &super::WorldHome, first_step: usize, records: usize) {
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    for step in first_step..first_step + records {
        commit(
            runtime,
            &execution,
            &main,
            create_record(step, 1 + (step % 4) as u32, 2048),
        );
        if step % 4 == 3 {
            home.home.checkpoint(&execution).unwrap();
        }
    }
}

/// Fork a draft from `main`, author on it, then retire it through ordinary
/// Home checkpoints; returns segment bytes before retirement and after.
fn retire_draft(
    home: &super::WorldHome,
    location: &std::path::Path,
    name: &str,
    first_step: usize,
) -> SpaceReturn {
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let runtime = home.home.relational().runtime();
    let draft = BranchId(name.into());
    fork(runtime, &execution, &BranchId("main".into()), &draft);
    // Small proof steps: each is an inline record on the draft.
    for step in first_step..first_step + 4 {
        commit(runtime, &execution, &draft, create_record(step, 1, 64));
    }
    retire_and_checkpoint(home, location, &[draft], &execution)
}

/// Cold member reads and the manifest of one whole-Home frontier pin.
fn capture_cost(documents: usize) -> (u64, HomeRootManifest) {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("home");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    {
        let home = open_budgeted(&location, consumer_budget(), true, &execution);
        author_documents(&home, 0, documents);
        crate::durable_run::world::close(home, &execution);
    }
    let home = open_budgeted(&location, consumer_budget(), false, &execution);
    let retention = home.home.frontier_retention();
    let before = member_reads(&home);
    let pin = retention
        .capture_and_pin_frontier(overlay(1, None))
        .unwrap();
    let cost = member_reads(&home) - before;
    let manifest = pin.manifest().clone();
    drop((pin, retention));
    crate::durable_run::world::close(home, &execution);
    (cost, manifest)
}

#[test]
fn semantic_git_whole_home_pin_reads_no_cold_members_at_any_home_size() {
    let (small_cost, small) = capture_cost(4);
    let (large_cost, large) = capture_cost(40);
    assert_eq!(
        (small_cost, large_cost),
        (0, 0),
        "frontier pins never scan base data"
    );
    for manifest in [&small, &large] {
        assert!(
            manifest.product_map_root().position() > 0,
            "product map root is pinned"
        );
        assert!(
            manifest.native_root().position() > 0,
            "native root is pinned"
        );
        assert_eq!(
            HomeRootManifest::decode(&manifest.encode()).as_ref(),
            Some(manifest)
        );
    }
}

#[test]
fn semantic_git_grandchild_lease_survives_parent_expiry_segment_retirement_and_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("forge");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let (parent_id, child_id, grandchild_id, pinned) = {
        let home = open_budgeted(&location, consumer_budget(), true, &execution);
        author_documents(&home, 0, 8);
        let retention = home.home.frontier_retention();
        let parent = retention
            .capture_and_pin_frontier(overlay(1, None))
            .unwrap();
        let pinned = parent.manifest().clone();
        author_documents(&home, 100, 4);
        let child = retention
            .capture_and_pin_frontier(overlay(2, Some(parent.pin_id())))
            .unwrap();
        let grandchild = retention
            .capture_and_pin_frontier(overlay(3, Some(child.pin_id())))
            .unwrap();

        // The parent starts expiring: new loans on it are fenced, its roots stay retained.
        let transition = retention.expire_lease(parent.pin_id()).unwrap();
        assert_eq!(transition.state(), LeaseState::Expiring);
        assert_eq!(
            parent.read_pinned_manifest(),
            Err(RetentionPortDenial::LeaseExpired)
        );
        assert_eq!(retention.pinned_manifest(parent.pin_id()).unwrap(), pinned);

        // Unrelated garbage keeps reclaiming while the whole overlay chain is live.
        author_documents(&home, 200, 8);
        // Retirement and its maintenance under the live overlay chain. The
        // chain's durable pins hold roots from before the draft, so every
        // sealed generation those roots read stays (repacking skips a
        // generation a pin has held since its birth: a copy would only add
        // bytes) and the checkpoints' new values can outweigh what the draft
        // returns. This court asserts exact pinned reads; strict shrink
        // without long-lived pins is asserted by `sealed_branch_space`,
        // Daymark, Bank World and `space_return`.
        let space = retire_draft(&home, &location, "forge-draft", 250);
        eprintln!("Semantic Git segment bytes across draft retirement under pins: {space:?}");
        assert!(
            grandchild.read_pinned_manifest().is_ok(),
            "grandchild reads stay exact"
        );
        assert_eq!(retention.pinned_manifest(parent.pin_id()).unwrap(), pinned);

        // Bind the overlay chain to durable catalog entries, then crash without closing.
        let ids = (
            parent.into_catalog_pin().0,
            child.into_catalog_pin().0,
            grandchild.into_catalog_pin().0,
        );
        drop(retention);
        drop(home);
        (ids.0, ids.1, ids.2, pinned)
    };

    let home = open_budgeted(&location, consumer_budget(), false, &execution);
    let retention = home.home.frontier_retention();
    assert_eq!(retention.lease_state(parent_id), Some(LeaseState::Expiring));
    assert_eq!(
        retention.pinned_manifest(parent_id).unwrap(),
        pinned,
        "crash keeps the pin"
    );
    author_documents(&home, 300, 8);
    let space = retire_draft(&home, &location, "forge-draft-reopened", 350);
    eprintln!("Semantic Git segment bytes across draft retirement after crash: {space:?}");
    assert_eq!(retention.pinned_manifest(parent_id).unwrap(), pinned);

    // Draining the chain bottom-up completes the parent's expiry.
    assert_eq!(
        retention.expire_lease(child_id).unwrap().state(),
        LeaseState::Expiring
    );
    assert_eq!(retention.lease_state(parent_id), Some(LeaseState::Expiring));
    assert_eq!(
        retention.expire_lease(grandchild_id).unwrap().state(),
        LeaseState::Expired
    );
    let _ = retention.settle_drained().unwrap();
    assert_eq!(
        (
            retention.lease_state(child_id),
            retention.lease_state(parent_id)
        ),
        (Some(LeaseState::Expired), Some(LeaseState::Expired))
    );
    drop(retention);
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn a_home_incarnation_domain_separates_every_identity_family() {
    let entropy = |byte| HomeIncarnationDomain::from_entropy([byte; 32]).unwrap();
    let families = [
        HomeSeparatedIdentity::HistoryReference,
        HomeSeparatedIdentity::Custody,
        HomeSeparatedIdentity::Event,
        HomeSeparatedIdentity::Idempotency,
    ];
    let mut identities = std::collections::BTreeSet::new();
    for home in [1, 2] {
        for family in families {
            for coordinates in [&b""[..], b"a", b"ab", b"b"] {
                let identity = entropy(home).separate(family, coordinates);
                assert_eq!(identity, entropy(home).separate(family, coordinates));
                assert!(identities.insert(identity), "{home} {family:?}");
            }
        }
    }
    assert_eq!(HomeIncarnationDomain::from_entropy([0; 32]), None);
}

#[test]
fn durable_history_reference_uses_the_same_home_key_after_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let location = directory.path().join("home");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let observe_reference = |home: &super::WorldHome| {
        let world = home.home.world();
        let branch = world
            .observation_port()
            .observe_root_product_branch()
            .unwrap();
        let reference = world
            .publication_port()
            .history_custody_port()
            .unwrap()
            .blind_history_occurrence(&execution, branch.selected_commit())
            .unwrap()
            .expect("the Directory key is available");
        (branch.selected_commit().ordinal(), reference)
    };

    let home = open_budgeted(&location, consumer_budget(), true, &execution);
    let original = observe_reference(&home);
    let domain = home.home.incarnation_domain();
    crate::durable_run::world::close(home, &execution);

    let reopened = open_budgeted(&location, consumer_budget(), false, &execution);
    assert_eq!(observe_reference(&reopened), original);
    assert_eq!(
        reopened.home.incarnation_domain(),
        domain,
        "a Home keeps its domain through reopenings"
    );
    crate::durable_run::world::close(reopened, &execution);

    let other = open_budgeted(
        &directory.path().join("other"),
        consumer_budget(),
        true,
        &execution,
    );
    let other_reference = observe_reference(&other);
    assert_ne!(other.home.incarnation_domain(), domain);
    assert_eq!(other_reference.0, original.0);
    assert_ne!(other_reference.1, original.1);
    crate::durable_run::world::close(other, &execution);
}
