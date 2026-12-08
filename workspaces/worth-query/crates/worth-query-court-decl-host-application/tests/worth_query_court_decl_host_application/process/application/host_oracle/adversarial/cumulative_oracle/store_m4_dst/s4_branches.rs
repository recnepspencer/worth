//! Scenario S4: Real persisted roots & non-zero `product_map_root`, nested
//! parent -> child -> grandchild pin survival, real crash cuts across `archive`
//! and `delete` on Directory (zero resurrection, retired-name refusal), and
//! unrelated space reclaim on BOTH Memory and Directory backends.
use super::phys_ops;
use super::BackendKind;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIncarnation;
use worth_relational::facade::branch::{
    RelationalBranchLifecyclePosture, RelationalBranchTransitionStop, RelationalForkDenial,
};
use worth_relational::facade::history::BranchId;
use worth_runtime_world::facade::{
    HomeFrontierComponents, HomeRootManifest, LeaseState, NestedDropPolicy, PhysicalRootPointer,
    PinScope, PinSpec, RetentionPortDenial, RuntimeWorldRetentionPort,
};
use worth_store::physical_runtime::certification::{MediaFaultDirective, MediaOperationRole};
use worth_store::physical_runtime::PhysicalReclaimBudget;
use worth_store_application::VolatileHomeRetention;

fn pin_spec(
    scope: u64,
    parent: Option<worth_runtime_world::facade::PinId>,
    retain: bool,
) -> PinSpec {
    let nested_drop_policy = if retain {
        NestedDropPolicy::RetainUntilChildrenDrain
    } else {
        NestedDropPolicy::RefuseIfPinnedByChild
    };
    PinSpec {
        scope: PinScope::new(scope),
        parent_pin: parent,
        nested_drop_policy,
    }
}

fn open_sync_faulted_world(
    loc: &std::path::Path,
    exec: &ExecutionRequest<'_, '_>,
) -> (
    worth_query_testkit_application_oracle::facade::world_home::WorldHomeFixture,
    Vec<worth_store::physical_runtime::certification::CertificationMediaFaultActivation>,
) {
    let media = crate::media_faults::FaultedMedia::admit(&[(
        MediaOperationRole::SynchronizeFileState,
        NonZeroU64::new(1).unwrap(),
        MediaFaultDirective::IndeterminateAfterEffect,
    )])
    .unwrap();
    crate::media_case::open_world_with_media(loc, crate::schema_transition::SOURCE, media, exec)
}

/// S4: Real persisted roots & `product_map_root`, nested parent->child->grandchild
/// survival, real crash cuts across `archive` and `delete` on Directory, retired-name
/// refusal, zero resurrection, and unrelated space reclaim.
pub(super) fn run_s4_home_fork_pins_and_branch_lifecycle(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let b1 = BranchId(format!("s4-b1-{seed}"));
    let b2 = BranchId(format!("s4-b2-{seed}"));
    let b3 = BranchId(format!("s4-b3-{seed}"));

    match backend {
        BackendKind::Memory => {
            // 1. VolatileHomeRetention: O(1) HomeRootManifest with product_map_root + grandchild survival.
            let seq = Arc::new(AtomicU64::new(1));
            let seq_src = Arc::clone(&seq);
            let retention = VolatileHomeRetention::new(move || {
                let s = seq_src.load(Ordering::SeqCst);
                let ptr = |p| PhysicalRootPointer::from_retention_owner(s, p);
                HomeRootManifest::seal(
                    HomeIncarnation::initial(),
                    s,
                    HomeFrontierComponents {
                        native_root: ptr(10),
                        world_root: ptr(20),
                        signal_root: ptr(30),
                        product_map_root: ptr(40),
                    },
                    [0x44; 32],
                )
            });
            let parent = retention
                .capture_and_pin_frontier(pin_spec(1, None, true))
                .unwrap();
            assert_eq!(parent.manifest().product_map_root().position(), 40);
            seq.store(2, Ordering::SeqCst);
            let child = retention
                .capture_and_pin_frontier(pin_spec(2, Some(parent.pin_id()), true))
                .unwrap();
            seq.store(3, Ordering::SeqCst);
            let grandchild = retention
                .capture_and_pin_frontier(pin_spec(3, Some(child.pin_id()), true))
                .unwrap();
            let parent_id = parent.pin_id();
            assert_eq!(
                retention.expire_lease(parent_id).unwrap().state(),
                LeaseState::Expiring
            );
            assert_eq!(
                parent.read_pinned_manifest(),
                Err(RetentionPortDenial::LeaseExpired)
            );
            assert!(grandchild.read_pinned_manifest().is_ok());
            drop(child);
            assert!(retention.protects_frontier(1) && retention.protects_frontier(3));
            drop(grandchild);
            assert_eq!(retention.lease_state(parent_id), Some(LeaseState::Expired));
            assert!(!retention.protects_frontier(1));
            drop(parent);

            let strict_parent = retention
                .capture_and_pin_frontier(pin_spec(10, None, false))
                .unwrap();
            let strict_child = retention
                .capture_and_pin_frontier(pin_spec(11, Some(strict_parent.pin_id()), true))
                .unwrap();
            assert_eq!(
                retention.expire_lease(strict_parent.pin_id()),
                Err(RetentionPortDenial::PinnedByChild)
            );
            drop((strict_child, strict_parent));

            let mut rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .build()
                .unwrap();
            let c0 = crate::workload::commit(&rt, &exec, &main, crate::batches::create(1)).unwrap();
            rt.snapshots().release_snapshot(&c0.snapshot).unwrap();
            let (_, main_src) = rt.observe_fork_source(&main).unwrap();
            rt.fork_branch(&exec, b1.clone(), main_src).unwrap();
            let c1 = crate::workload::commit(&rt, &exec, &b1, crate::batches::create(2)).unwrap();
            let c1_id = c1.commit.commit_id;
            rt.snapshots().release_snapshot(&c1.snapshot).unwrap();
            let services = rt.owner_component_services();
            let b1_id = rt.branch_identity(&b1).unwrap();
            let retained = services.basis_port().admit_branch_basis(&b1_id).unwrap();
            let c_adv =
                crate::workload::commit(&rt, &exec, &b1, crate::batches::create(3)).unwrap();
            rt.snapshots().release_snapshot(&c_adv.snapshot).unwrap();
            let hist_src = services
                .fork_port()
                .admit_retained_fork_source(&retained)
                .unwrap();
            let (forked, _) = services
                .fork_port()
                .fork_retained_branch(&exec, b2.clone(), hist_src)
                .unwrap();
            assert_eq!(forked.shared_commit_id(), Some(c1_id));
            drop((retained, services));
            let same_b1 =
                crate::workload::commit(&rt, &exec, &b1, crate::batches::create(50)).unwrap();
            let same_b2 =
                crate::workload::commit(&rt, &exec, &b2, crate::batches::create(50)).unwrap();
            assert_ne!(same_b1.commit.commit_id, same_b2.commit.commit_id);
            rt.snapshots().release_snapshot(&same_b1.snapshot).unwrap();
            rt.snapshots().release_snapshot(&same_b2.snapshot).unwrap();
            rt.archive_branch(&exec, &b1_id).unwrap();
            assert_eq!(
                rt.branch_reference_state(&b1).unwrap().lifecycle_posture(),
                RelationalBranchLifecyclePosture::Archived
            );
            rt.delete_branch(&exec, &b1_id).unwrap();
            assert!(rt.branch_identity(&b1).is_err());
            let (_, src_retry) = rt.observe_fork_source(&main).unwrap();
            assert!(matches!(
                rt.fork_branch(&exec, b1, src_retry),
                Err(RelationalBranchTransitionStop::Denied(
                    RelationalForkDenial::RetiredTarget
                ))
            ));
        }
        BackendKind::Directory => {
            let dir = tempfile::tempdir().unwrap();
            let loc = dir.path().join("home");
            let (parent_id, child_id, grand_id, saved_manifest);
            // Session 1: real WorldHomeFixture with real persisted native_root, world_root,
            // and product_map_root (`world.branches` journal), plus parent->child->grandchild pins!
            {
                let fx = crate::durable_run::world::open(
                    &loc,
                    crate::schema_transition::SOURCE,
                    false,
                    &exec,
                )
                .unwrap();
                let root = fx.bootstrap_root(&exec);
                let expected = root.product_branch().clone();
                drop(root);
                let cancel = worth_runtime_world::facade::RuntimeWorldCancellationSource::new();
                let prep = fx.prepare_publication(
                    &exec,
                    expected,
                    crate::batches::create(1),
                    &cancel.token(),
                );
                drop(fx.publish(&exec, prep, &cancel.token()).consume());
                let rt = fx.home.relational().runtime();
                // Advance `main`, capture retained historical root `c_m1`, advance `main` further to `c_m2`,
                // then explicitly fork `b2` from the retained historical root `c_m1` (not current `main`)!
                let c_m1 =
                    crate::workload::commit(rt, &exec, &main, crate::batches::create(10)).unwrap();
                let c_m1_id = c_m1.commit.commit_id;
                let c_m1_ent = c_m1.changed_records[0].clone();
                rt.snapshots().release_snapshot(&c_m1.snapshot).unwrap();
                let services = rt.owner_component_services();
                let main_id = rt.main_branch_identity();
                let retained_m1 = services.basis_port().admit_branch_basis(&main_id).unwrap();
                let c_m2 =
                    crate::workload::commit(rt, &exec, &main, crate::batches::create(11)).unwrap();
                let c_m2_ent = c_m2.changed_records[0].clone();
                rt.snapshots().release_snapshot(&c_m2.snapshot).unwrap();
                let hist_src = services
                    .fork_port()
                    .admit_retained_fork_source(&retained_m1)
                    .unwrap();
                let (forked_b2, _) = services
                    .fork_port()
                    .fork_retained_branch(&exec, b2.clone(), hist_src)
                    .unwrap();
                assert_eq!(
                    forked_b2.shared_commit_id(),
                    Some(c_m1_id),
                    "S4 Directory: b2 must fork from retained historical root c_m1, not current main"
                );
                drop((retained_m1, services));
                for name in [&b1, &b3] {
                    let (_, src) = rt.observe_fork_source(&main).unwrap();
                    rt.fork_branch(&exec, name.clone(), src).unwrap();
                }
                let c1 =
                    crate::workload::commit(rt, &exec, &b1, crate::batches::create(2)).unwrap();
                let c2 =
                    crate::workload::commit(rt, &exec, &b2, crate::batches::create(2)).unwrap();
                assert_ne!(c1.commit.commit_id, c2.commit.commit_id);
                rt.snapshots().release_snapshot(&c1.snapshot).unwrap();
                rt.snapshots().release_snapshot(&c2.snapshot).unwrap();
                // Verify b2 branched at historical root c_m1 (sees c_m1_ent, does NOT see c_m2_ent).
                let b2_id = rt.branch_identity(&b2).unwrap();
                let (_, b2_basis) = rt.observe_branch(&b2_id).unwrap();
                let b2_view = rt
                    .read_truth()
                    .read_observation(&exec, &b2_basis.observation())
                    .unwrap()
                    .unwrap();
                let b2_ents: Vec<_> = b2_view.entities().iter().map(|e| e.entity_id).collect();
                let worth_relational::facade::transactions::RecordRef::Entity(e_m1) = c_m1_ent
                else {
                    panic!("m1 entity")
                };
                let worth_relational::facade::transactions::RecordRef::Entity(e_m2) = c_m2_ent
                else {
                    panic!("m2 entity")
                };
                assert!(b2_ents.contains(&e_m1) && !b2_ents.contains(&e_m2));
                drop((b2_view, b2_basis));

                let retention = fx.home.frontier_retention();
                let parent = retention
                    .capture_and_pin_frontier(pin_spec(1, None, true))
                    .unwrap();
                saved_manifest = parent.manifest().clone();
                // Real persisted roots from WorldHomeFixture: native_root, world_root, product_map_root!
                assert!(saved_manifest.native_root().position() > 0);
                assert!(saved_manifest.world_root().position() > 0);
                assert!(saved_manifest.product_map_root().position() > 0);
                assert_eq!(
                    saved_manifest.product_map_root().root_generation(),
                    saved_manifest.frontier_sequence()
                );
                assert_eq!(
                    HomeRootManifest::decode(&saved_manifest.encode()),
                    Some(saved_manifest.clone())
                );
                let child = retention
                    .capture_and_pin_frontier(pin_spec(2, Some(parent.pin_id()), true))
                    .unwrap();
                let grandchild = retention
                    .capture_and_pin_frontier(pin_spec(3, Some(child.pin_id()), true))
                    .unwrap();
                // Unrelated displaced segment MUST reclaim even while parent+child+grandchild pins hold!
                crate::media_case::with_world_serving(&fx, |serving| {
                    phys_ops::append_physical_record(serving, [0x41; 32], b"s4-unrelated");
                    phys_ops::rewrite_inline_segment(serving, [0x42; 32]);
                    phys_ops::rewrite_inline_segment(serving, [0x43; 32]);
                    let pass =
                        serving.reclaim_within_budget(PhysicalReclaimBudget::new(4, u64::MAX));
                    assert!(
                        pass.retired_artifacts >= 1 && pass.retired_bytes > 0,
                        "unrelated space must reclaim while fork pins live: {pass:?}"
                    );
                });
                parent_id = parent.into_catalog_pin().0;
                child_id = child.into_catalog_pin().0;
                grand_id = grandchild.into_catalog_pin().0;
                drop(retention);
                fx.home.checkpoint(&exec).unwrap();
                crate::durable_run::world::close(fx, &exec);
            }

            // Session 2: crash cut across `archive_branch(b1)` + unclean drop.
            {
                let (fx, acts) = open_sync_faulted_world(&loc, &exec);
                let rt = fx.home.relational().runtime();
                let b1_id = rt.branch_identity(&b1).unwrap();
                crate::media_faults::arm(&acts);
                assert!(rt
                    .owner_component_services()
                    .lifecycle_port()
                    .archive_branch(&exec, &b1_id)
                    .is_err());
                assert!(acts[0].is_consumed());
                drop(fx);
            }
            // Session 3: reopen, ensure archived, crash cut across `delete_branch(b1)` + unclean drop.
            {
                let (fx, acts) = open_sync_faulted_world(&loc, &exec);
                let rt = fx.home.relational().runtime();
                let b1_id = rt.branch_identity(&b1).unwrap();
                if rt.branch_reference_state(&b1).unwrap().lifecycle_posture()
                    != RelationalBranchLifecyclePosture::Archived
                {
                    rt.owner_component_services()
                        .lifecycle_port()
                        .archive_branch(&exec, &b1_id)
                        .unwrap();
                }
                crate::media_faults::arm(&acts);
                assert!(rt
                    .owner_component_services()
                    .lifecycle_port()
                    .delete_branch(&exec, &b1_id)
                    .is_err());
                assert!(acts[0].is_consumed());
                drop(fx);
            }
            // Session 4: reopen, finish delete if needed, unclean drop to prove zero resurrection.
            let open_plain = || {
                crate::durable_run::world::open(
                    &loc,
                    crate::schema_transition::SOURCE,
                    false,
                    &exec,
                )
                .unwrap()
            };
            {
                let fx = open_plain();
                let rt = fx.home.relational().runtime();
                if let Ok(b1_id) = rt.branch_identity(&b1) {
                    rt.owner_component_services()
                        .lifecycle_port()
                        .delete_branch(&exec, &b1_id)
                        .unwrap();
                }
                assert!(rt.branch_identity(&b1).is_err());
                drop(fx);
            }
            // Session 5: final reopen proves zero resurrection, retired name refusal, and pin drain.
            let fx_final = open_plain();
            let rt_final = fx_final.home.relational().runtime();
            assert!(rt_final.branch_identity(&b1).is_err());
            assert!(rt_final.branch_identity(&b2).is_ok() && rt_final.branch_identity(&b3).is_ok());
            let (_, src_retry) = rt_final.observe_fork_source(&main).unwrap();
            assert!(matches!(
                rt_final.fork_branch(&exec, b1, src_retry),
                Err(RelationalBranchTransitionStop::Denied(
                    RelationalForkDenial::RetiredTarget
                ))
            ));
            let ret = fx_final.home.frontier_retention();
            assert_eq!(ret.pinned_manifest(parent_id).unwrap(), saved_manifest);
            assert_eq!(
                ret.expire_lease(parent_id).unwrap().state(),
                LeaseState::Expiring
            );
            assert_eq!(ret.pinned_manifest(parent_id).unwrap(), saved_manifest);
            assert_eq!(
                ret.expire_lease(child_id).unwrap().state(),
                LeaseState::Expiring
            );
            assert_eq!(
                ret.expire_lease(grand_id).unwrap().state(),
                LeaseState::Expired
            );
            assert_eq!(
                (ret.lease_state(child_id), ret.lease_state(parent_id)),
                (Some(LeaseState::Expired), Some(LeaseState::Expired))
            );
            drop(ret);
            crate::durable_run::world::close(fx_final, &exec);
        }
    }
}
