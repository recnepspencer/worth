//! Drives one lifecycle operation through its public entry point, one
//! exhaustive arm per operation, so a new operation is a compile error
//! here until the court can drive it.

use std::sync::Arc;

use cad_graph_court::READER;
use worth_authz::BranchProtection;
use worth_id::{BranchId, EntityId, HomeId, TableId};
use worth_relational::{
    no_note, CommitKind, CommitLifecycle, DriverOutcome, DurabilityPolicy, EffectDriver,
    EffectIntent, EffectPosture, Error, ForkGrantCeiling, ForkPlan, ForkProtection, Home,
    HomeConfig, HomeLifecycle, HomeOperation, IdempotencyKey, KeyedOutcome, KeyedRun, MergeOptions,
    ReconcileOutcome, ReplayAs, Resolutions, Sharing, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Timestamp, Value};

use super::world::{World, VALUE};

/// What driving an operation came to; `None` when the state cannot hand
/// it its input: a home's opening runs on no existing home, and no
/// transaction or read view survives a seal.
pub(super) type Reached = Option<Result<(), Error>>;

/// Completes every effect it is asked to send.
struct Completing;

impl EffectDriver for Completing {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Completed
    }
}

fn write(tx: &mut Tx, item: EntityId, value: i64) -> Result<(), Error> {
    tx.put(item, VALUE, vec![Value::Int(value)])
}

fn done<T>(result: Result<T, Error>) -> Reached {
    Some(result.map(drop))
}

/// A session of `world` to commit through: the one its closing state
/// holds, a fresh one while open, none once sealed.
fn session(world: &mut World) -> Option<Result<Tx, Error>> {
    match (world.session_as.take(), world.state) {
        (Some(tx), _) => Some(Ok(tx)),
        (None, HomeLifecycle::Open) => Some(world.home.begin(MAIN, Some(world.who))),
        (None, HomeLifecycle::Closing | HomeLifecycle::Sealed | HomeLifecycle::Closed) => None,
    }
}

fn commit_expected(home: &Home, mut tx: Tx, item: EntityId) -> Result<(), Error> {
    write(&mut tx, item, 3)?;
    let expected = home.expected_head(MAIN)?;
    home.commit(tx, Some((expected, CommitKind::User)))
        .into_result()
        .map(drop)
}

fn act_as(home: &Home, who: EntityId, item: EntityId) -> Result<(), Error> {
    let mut tx = home.begin(MAIN, Some(who))?;
    write(&mut tx, item, 2)?;
    home.commit(tx, None).into_result().map(drop)
}

fn keyed(world: &World) -> Result<(), Error> {
    let issued = world.home.clock()?;
    let run = KeyedRun::new(MAIN, world.who, [1; 32], [2; 32], issued);
    let item = world.item;
    match world.home.run_with_key(run, |tx| write(tx, item, 6))? {
        KeyedOutcome::Indeterminate(error) => Err(error),
        KeyedOutcome::Executed(..)
        | KeyedOutcome::Replayed { .. }
        | KeyedOutcome::InFlight
        | KeyedOutcome::Conflict
        | KeyedOutcome::IdempotencyUnknown => Ok(()),
    }
}

/// Fires what is due; a firing the definer's rights refused is the refusal.
fn fire(home: &Home) -> Result<(), Error> {
    let fired = home.fire_due(MAIN)?;
    fired
        .into_iter()
        .find_map(|firing| firing.refused)
        .map_or(Ok(()), Err)
}

/// The branch whose history holds what `op` reads from another line: the
/// merged feature, the picked feature commit, `MAIN`'s own reverted
/// commit, or the line that kept the merge `MAIN` undid. `None` for an
/// operation that reads no source branch.
pub(super) fn source_of(world: &World, op: CommitLifecycle) -> Option<BranchId> {
    match op {
        CommitLifecycle::MergeBranch | CommitLifecycle::CherryPick => Some(world.feature),
        CommitLifecycle::RevertCommit => Some(MAIN),
        CommitLifecycle::ReapplyMerge => Some(world.merged_line),
        CommitLifecycle::Act
        | CommitLifecycle::ActAsPrincipal
        | CommitLifecycle::CommitExpected
        | CommitLifecycle::PreviewMerge
        | CommitLifecycle::Undo
        | CommitLifecycle::Redo
        | CommitLifecycle::AdoptGesture
        | CommitLifecycle::ProgramTransition
        | CommitLifecycle::KeyedRun
        | CommitLifecycle::FireSchedule
        | CommitLifecycle::ReconcileBranch => None,
    }
}

/// `world.who` replaying from `op`'s source branch.
fn replay_as(world: &World, op: CommitLifecycle) -> ReplayAs {
    ReplayAs {
        actor: world.who,
        source: source_of(world, op).unwrap_or(MAIN),
    }
}

/// Drives `op` in `world` as `world.who` where it binds a principal.
pub(super) fn commit_op(world: &mut World, op: CommitLifecycle) -> Reached {
    let (home, item) = (world.home.clone(), world.item);
    match op {
        CommitLifecycle::Act => done(home.act(MAIN, |tx| write(tx, item, 2))),
        CommitLifecycle::ActAsPrincipal => done(act_as(&home, world.who, item)),
        CommitLifecycle::CommitExpected => {
            Some(session(world)?.and_then(|tx| commit_expected(&home, tx, item)))
        }
        CommitLifecycle::MergeBranch => {
            let options = MergeOptions {
                actor: Some(world.who),
                ..MergeOptions::default()
            };
            done(home.merge_branch(MAIN, world.feature, &options, None))
        }
        CommitLifecycle::PreviewMerge => {
            done(home.preview_merge(MAIN, world.feature, &Resolutions::new()))
        }
        CommitLifecycle::CherryPick => {
            let by = replay_as(world, op);
            done(home.cherry_pick(MAIN, world.feature_commit, Some(by), None))
        }
        CommitLifecycle::RevertCommit => {
            let by = replay_as(world, op);
            done(home.revert_commit(MAIN, world.main_commit, Some(by), None))
        }
        CommitLifecycle::ReapplyMerge => {
            let by = replay_as(world, op);
            done(home.reapply_undone_merge(MAIN, world.undone_merge, Some(by), None))
        }
        CommitLifecycle::Undo => done(home.undo(MAIN, Some(world.who))),
        CommitLifecycle::Redo => done(redo(world)),
        CommitLifecycle::AdoptGesture => done(adopt(world)),
        CommitLifecycle::ProgramTransition => {
            done(home.with_program_transition(world.who, MAIN, |tx| write(tx, item, 4)))
        }
        CommitLifecycle::KeyedRun => done(keyed(world)),
        CommitLifecycle::FireSchedule => done(fire(&home)),
        CommitLifecycle::ReconcileBranch => done(home.reconcile_branch(MAIN)),
    }
}

fn complete(home: &Home, effect: u64) -> Result<(), Error> {
    let pin = home.effect_pin(effect)?;
    home.complete_effect(pin, ReconcileOutcome::Confirmed)
        .map(drop)
}

fn environment(world: &World) -> Result<(), Error> {
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), world.clock.clone());
    world.home.environment_fork(media, config).map(drop)
}

/// Forks a history line of `MAIN`.
fn history_line(home: &Home) -> Result<BranchId, Error> {
    let plan = ForkPlan {
        durability: DurabilityPolicy::MemoryOnly,
        ceiling: ForkGrantCeiling::inherit_all(),
        protection: ForkProtection::HistoryLine,
        by: None,
    };
    home.fork(MAIN, plan, no_note)
}

/// One global record write of `record`.
fn record(home: &Home, record: EntityId) -> Result<(), Error> {
    home.edit_records(|records| {
        records.put(record, Some(vec![Value::Int(1)]));
        Ok::<_, Error>(())
    })
    .map(drop)
}

/// `world`'s principal adopting the gesture. Under a protection of `MAIN`
/// the gesture is reopened over `MAIN` itself, which no branch may be
/// shared while a gesture is open over it, so adopting lands under it.
fn adopt(world: &mut World) -> Result<(), Error> {
    if world.home.protection(MAIN)? != BranchProtection::open() {
        world.home.cancel_gesture(world.gesture)?;
        world.gesture = world.home.begin_gesture(MAIN)?;
        let item = world.item;
        world.home.act(world.gesture, |tx| write(tx, item, 9))?;
    }
    let adopted = world
        .home
        .adopt_gesture(world.gesture, Some(world.who), None);
    adopted.map(drop)
}

/// `world`'s principal redoing a group a trusted undo of `MAIN` just
/// undid; a refused redo is redone trusted, so a refusal leaves `MAIN` as
/// it found it.
fn redo(world: &World) -> Result<(), Error> {
    world.home.undo(MAIN, None)?;
    let redone = world.home.redo(MAIN, Some(world.who));
    if redone.is_err() {
        world.home.redo(MAIN, None)?;
    }
    redone.map(drop)
}

/// `world`'s principal approving the merge of the feature into `MAIN` by
/// its current plan.
fn approve(world: &World) -> Result<(), Error> {
    let none = Resolutions::new();
    let digest = world.home.preview_merge(MAIN, world.feature, &none)?.digest;
    world
        .home
        .record_approval((MAIN, world.feature), world.who, (&none, digest))
        .map(drop)
}

/// Drives the home-scoped `op` in `world`.
pub(super) fn home_op(world: &mut World, op: HomeOperation) -> Reached {
    let home = world.home.clone();
    let tag = EntityId::new(TableId::new(84), 1, 0);
    match op {
        HomeOperation::Open => None,
        HomeOperation::HoldSession => done(home.hold_session()),
        HomeOperation::PinSnapshot => done(home.view(MAIN, READER, None)),
        HomeOperation::Subscribe => done(home.subscribe(MAIN, READER)),
        HomeOperation::StageBlob => done(
            home.stage_blob()
                .and_then(|lease| lease.abort().map_err(Error::from)),
        ),
        HomeOperation::Fork => done(home.fork(MAIN, DurabilityPolicy::MemoryOnly, no_note)),
        HomeOperation::ForkHistoryLine => done(history_line(&home)),
        HomeOperation::DeleteBranch => {
            done(home.delete_branch(world.spare, None, |_| Ok::<_, worth_relational::Error>(())))
        }
        HomeOperation::SetSharing => done(home.set_sharing(MAIN, Sharing::Private, None)),
        HomeOperation::BeginGesture => done(home.begin_gesture(world.feature)),
        HomeOperation::CancelGesture => done(home.cancel_gesture(world.gesture)),
        HomeOperation::TagFrontier => {
            done(home.tag_frontier_expected(tag, None, world.main_commit))
        }
        HomeOperation::MemoPut => done(home.memo_put(tag, VALUE, Some(vec![Value::Int(1)]))),
        HomeOperation::WriteRecords => done(record(&home, tag)),
        HomeOperation::ClaimEffect => done(home.claim_effect(world.pending)),
        HomeOperation::SettleEffect => {
            done(home.settle_effect(world.claim, DriverOutcome::Completed))
        }
        HomeOperation::ReconcileEffect => {
            done(home.reconcile_effect(world.claimed, DriverOutcome::Uncertain))
        }
        HomeOperation::CompleteEffect => done(complete(&home, world.claimed)),
        HomeOperation::DriveEffects => done(home.drive_effects(&Completing, 4)),
        HomeOperation::RetireKeyedRuns => {
            done(home.retire_keyed_runs(Timestamp::from_unix_micros(1)))
        }
        HomeOperation::SetEffectPosture => done(home.set_effect_posture(EffectPosture::Live)),
        HomeOperation::EnvironmentFork => done(environment(world)),
        HomeOperation::RecordApproval => done(approve(world)),
        HomeOperation::Checkpoint => done(home.checkpoint()),
        HomeOperation::Close => done(home.close(worth_relational::no_record)),
    }
}
