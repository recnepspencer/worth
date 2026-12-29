//! The lifecycle tables are what the home does: every operation of
//! `COMMIT_TABLE` and `HOME_TABLE`, in every state of
//! `STATE`, is refused as closed exactly where its fence
//! refuses that state; every operation that consults a principal refuses
//! an ungranted stranger and writes nothing; and every protection flag an
//! operation's table row names refuses it alone, where the same operation
//! is admitted without it. `source_read` holds the source-read column to
//! the same standard, and `close_fence` proves a refused operation is
//! refused before it does any work.

mod close_fence;
mod drive;
mod entity;
mod source_read;
mod world;

use worth_authz::{BranchOperation, BranchProtection, Error as Denied};
use worth_id::BranchId;
use worth_relational::{
    CommitLifecycle, Error, Fence, HomeLifecycle, HomeOperation, ProtectionCheck, MAIN,
};
use worth_store::Error as StoreError;

use drive::{commit_op, home_op, Reached};
use world::{World, GRANTED, STRANGER};

/// The fence table as this court states it, independently of the home.
const COMMIT_TABLE: &[CommitLifecycle] = &[
    CommitLifecycle::Act,
    CommitLifecycle::ActAsPrincipal,
    CommitLifecycle::MergeBranch,
    CommitLifecycle::PreviewMerge,
    CommitLifecycle::CherryPick,
    CommitLifecycle::RevertCommit,
    CommitLifecycle::ReapplyMerge,
    CommitLifecycle::Undo,
    CommitLifecycle::Redo,
    CommitLifecycle::AdoptGesture,
    CommitLifecycle::ProgramTransition,
    CommitLifecycle::KeyedRun,
    CommitLifecycle::FireSchedule,
    CommitLifecycle::ReconcileBranch,
];
const HOME_TABLE: &[HomeOperation] = &[
    HomeOperation::Open,
    HomeOperation::HoldSession,
    HomeOperation::PinSnapshot,
    HomeOperation::Subscribe,
    HomeOperation::StageBlob,
    HomeOperation::Fork,
    HomeOperation::ForkHistoryLine,
    HomeOperation::DeleteBranch,
    HomeOperation::SetSharing,
    HomeOperation::BeginGesture,
    HomeOperation::CancelGesture,
    HomeOperation::TagFrontier,
    HomeOperation::MemoPut,
    HomeOperation::WriteRecords,
    HomeOperation::RecordApproval,
    HomeOperation::ResumeProbe,
    HomeOperation::ReportEffect,
    HomeOperation::DriveEffects,
    HomeOperation::RetireKeyedRuns,
    HomeOperation::RetireMemos,
    HomeOperation::SetEffectPosture,
    HomeOperation::EnvironmentFork,
    HomeOperation::Checkpoint,
    HomeOperation::Close,
];
const STATE: &[HomeLifecycle] = &[
    HomeLifecycle::Open,
    HomeLifecycle::Closing,
    HomeLifecycle::Sealed,
    HomeLifecycle::Closed,
];

const fn admitted(fence: Fence, state: HomeLifecycle) -> bool {
    let (open, closing, sealed_or_closed) = match fence {
        Fence::SessionThenPublication
        | Fence::Publication
        | Fence::EntryThenPublication
        | Fence::HolderEntry => (true, false, false),
        Fence::Drain => (true, true, false),
        Fence::WriterOnly | Fence::CloseItself => (true, true, true),
    };
    match state {
        HomeLifecycle::Open => open,
        HomeLifecycle::Closing => closing,
        HomeLifecycle::Sealed | HomeLifecycle::Closed => sealed_or_closed,
    }
}

#[test]
fn the_fence_table_admits_drains_while_closing_and_maintenance_in_every_state() {
    let fences = [
        Fence::SessionThenPublication,
        Fence::Publication,
        Fence::EntryThenPublication,
        Fence::HolderEntry,
        Fence::Drain,
        Fence::WriterOnly,
        Fence::CloseItself,
    ];
    for fence in fences {
        for &state in STATE {
            assert_eq!(
                fence.admits(state),
                admitted(fence, state),
                "{fence:?} {state:?}"
            );
        }
    }
}

/// Asserts `reached` is refused as closed exactly where `fence` refuses
/// `state`, and is unreached exactly where `unreached` says. A sealed home's
/// failed final checkpoint fused its store, so staging a blob, which takes
/// its lease from the store before the fence is checked, is refused by the
/// store first.
fn judge(op: &str, fence: Fence, state: HomeLifecycle, reached: Reached, unreached: bool) {
    match reached {
        None => assert!(unreached, "{op} was not driven in {state:?}"),
        Some(result) => {
            assert!(
                !unreached,
                "{op} was driven in {state:?}, which cannot hand it its input"
            );
            let fused_first = op == "StageBlob"
                && state == HomeLifecycle::Sealed
                && matches!(result, Err(Error::Store(StoreError::Poisoned)));
            let closed = fused_first || matches!(result, Err(Error::HomeClosed));
            assert_eq!(
                closed,
                !fence.admits(state),
                "{op} behind {fence:?} in {state:?} came to {result:?}"
            );
        }
    }
}

#[test]
fn every_operation_is_refused_as_closed_exactly_where_its_fence_refuses_the_state() {
    for &state in STATE {
        for &op in COMMIT_TABLE {
            let mut world = World::new(state, GRANTED);
            let reached = commit_op(&mut world, op);
            judge(&format!("{op:?}"), op.spec().fence, state, reached, false);
        }
        for &op in HOME_TABLE {
            let mut world = World::new(state, GRANTED);
            let reached = home_op(&mut world, op);
            let unreached = op == HomeOperation::Open;
            judge(
                &format!("{op:?}"),
                op.spec().fence,
                state,
                reached,
                unreached,
            );
        }
    }
    // Every world opened a home: its opening ran in the one state it meets.
    let opened = World::new(HomeLifecycle::Open, GRANTED);
    assert_eq!(opened.home.lifecycle(), HomeLifecycle::Open);
    assert!(HomeOperation::Open.spec().fence.admits(HomeLifecycle::Open));
}

/// The failed final checkpoint fused the store: the sealed home publishes
/// nothing and refuses to finish closing until it reopens, and the reopened
/// home is open on the head it had.
#[test]
fn a_close_left_sealed_by_a_failed_checkpoint_refuses_until_the_home_reopens() {
    let world = World::new(HomeLifecycle::Sealed, GRANTED);
    let head = world.home.branch(MAIN).unwrap().head();
    assert!(matches!(
        world
            .home
            .undo(&world.home.expected_head(MAIN).unwrap(), None),
        Err(Error::HomeClosed)
    ));
    assert!(world.home.is_closing());
    assert!(matches!(
        world.home.close(),
        Err(Error::Store(StoreError::Poisoned))
    ));
    assert_eq!(world.home.lifecycle(), HomeLifecycle::Sealed);
    assert_eq!(world.home.branch(MAIN).unwrap().head(), head);
    let home = world.reopened();
    assert_eq!(home.lifecycle(), HomeLifecycle::Open);
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    home.close().unwrap();
    assert_eq!(home.lifecycle(), HomeLifecycle::Closed);
}

#[test]
fn every_operation_that_consults_a_principal_refuses_an_ungranted_stranger_and_writes_nothing() {
    let mut consulted = 0;
    for &op in COMMIT_TABLE {
        let trusted = matches!(
            op,
            CommitLifecycle::Act | CommitLifecycle::PreviewMerge | CommitLifecycle::ReconcileBranch
        );
        let mut world = World::new(HomeLifecycle::Open, STRANGER);
        // Shared, so a merge into it consults the gate.
        world.protect(MAIN, BranchProtection::open());
        let before = world.value();
        let reached = commit_op(&mut world, op);
        let denied = matches!(reached, Some(Err(Error::Authz(_))));
        if trusted {
            assert!(
                !denied,
                "the trusted {op:?} consulted a principal: {reached:?}"
            );
            continue;
        }
        consulted += 1;
        assert!(denied, "{op:?} admitted a stranger: {reached:?}");
        assert_eq!(world.value(), before, "{op:?} wrote for a stranger");
    }
    assert!(consulted > 0);
    for &op in HOME_TABLE {
        if op == HomeOperation::RecordApproval {
            let mut world = World::new(HomeLifecycle::Open, STRANGER);
            let reached = home_op(&mut world, op);
            let denied = matches!(reached, Some(Err(Error::Authz(_))));
            assert!(denied, "{op:?} admitted a stranger: {reached:?}");
        }
    }
}

/// The protection with only `flag` set.
fn only(flag: BranchOperation) -> BranchProtection {
    let open = BranchProtection::open();
    match flag {
        BranchOperation::DirectWrite => open.forbid_direct_writes(),
        BranchOperation::Delete => open.forbid_delete(),
        BranchOperation::MergeAsSource => open.forbid_merge_as_source(),
        BranchOperation::MergeInto => open.forbid_merge_into(),
        BranchOperation::BranchFrom => open.forbid_branch_from(),
    }
}

/// Every protection flag at once.
fn all_flags() -> BranchProtection {
    BranchProtection::open()
        .forbid_direct_writes()
        .forbid_delete()
        .forbid_merge_as_source()
        .forbid_merge_into()
        .forbid_branch_from()
}

/// The branch whose protection `flag` is read on.
fn guarded(world: &World, flag: BranchOperation) -> BranchId {
    match flag {
        BranchOperation::MergeAsSource => world.feature,
        BranchOperation::Delete => world.spare,
        BranchOperation::DirectWrite | BranchOperation::MergeInto | BranchOperation::BranchFrom => {
            MAIN
        }
    }
}

/// Whether `reached` is the refusal `flag` names on `branch`.
fn refused_by(reached: &Reached, flag: BranchOperation, branch: BranchId) -> bool {
    let Some(Err(Error::Authz(denied))) = reached else {
        return false;
    };
    match (flag, denied) {
        (BranchOperation::DirectWrite, Denied::DirectWriteForbidden { branch: at })
        | (BranchOperation::Delete, Denied::DeleteForbidden { branch: at })
        | (BranchOperation::MergeAsSource, Denied::MergeAsSourceForbidden { branch: at })
        | (BranchOperation::MergeInto, Denied::MergeIntoForbidden { branch: at })
        | (BranchOperation::BranchFrom, Denied::BranchFromForbidden { branch: at }) => {
            *at == branch
        }
        _ => false,
    }
}

/// Whether `reached` is a refusal by any protection flag.
fn refused_by_protection(reached: &Reached) -> bool {
    let Some(Err(Error::Authz(denied))) = reached else {
        return false;
    };
    matches!(
        denied,
        Denied::DirectWriteForbidden { .. }
            | Denied::DeleteForbidden { .. }
            | Denied::MergeAsSourceForbidden { .. }
            | Denied::MergeIntoForbidden { .. }
            | Denied::BranchFromForbidden { .. }
    )
}

/// Each flag of `check` alone refuses `drive`, which is admitted without
/// it; an operation that names no check is refused by no flag at all.
fn each_flag_alone(op: &str, check: ProtectionCheck, drive: impl Fn(&mut World) -> Reached) {
    if check == ProtectionCheck::None {
        let mut world = World::new(HomeLifecycle::Open, GRANTED);
        let every = [world.feature, world.spare, MAIN];
        let all = all_flags();
        every
            .into_iter()
            .for_each(|branch| world.protect(branch, all));
        let reached = drive(&mut world);
        assert!(!refused_by_protection(&reached), "{op} came to {reached:?}");
    }
    for &flag in check.operations() {
        let mut world = World::new(HomeLifecycle::Open, GRANTED);
        let branch = guarded(&world, flag);
        world.protect(branch, only(flag));
        let reached = drive(&mut world);
        assert!(
            refused_by(&reached, flag, branch),
            "{op} under {flag:?} came to {reached:?}"
        );
        let mut unprotected = World::new(HomeLifecycle::Open, GRANTED);
        let admitted = drive(&mut unprotected);
        assert!(
            matches!(admitted, Some(Ok(()))),
            "{op} came to {admitted:?}"
        );
    }
}

#[test]
fn every_protection_flag_an_operation_names_refuses_it_alone() {
    let mut guarded_ops = 0;
    for &op in COMMIT_TABLE {
        let check = op.spec().protection;
        guarded_ops += usize::from(check != ProtectionCheck::None);
        each_flag_alone(&format!("{op:?}"), check, |world| commit_op(world, op));
    }
    for &op in HOME_TABLE {
        let check = op.spec().protection;
        guarded_ops += usize::from(check != ProtectionCheck::None);
        each_flag_alone(&format!("{op:?}"), check, |world| home_op(world, op));
    }
    assert!(guarded_ops > 0);
}
