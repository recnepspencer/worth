//! The source-read column of `CommitLifecycle` is what the home does: every
//! operation whose row reads another branch whenever a principal is bound
//! refuses an actor who cannot read that branch — though it may write the
//! target directly — and lands nothing, while an actor who can read the
//! source and write the target lands it; no other row reads a source.

use worth_authz::{Ability, Error as Denied, GrantTarget};
use worth_home::{ReplayActor, ReplayAs};
use worth_id::BranchId;
use worth_relational::{CommitLifecycle, Error, HomeLifecycle, SourceRead, MAIN};

use super::drive::{commit_op, source_of, Reached};
use super::world::{World, GRANTED, UNREAD};

/// Which rows read a source branch, as this court states it.
const fn reads_a_source(op: CommitLifecycle) -> bool {
    match op {
        CommitLifecycle::MergeBranch
        | CommitLifecycle::CherryPick
        | CommitLifecycle::RevertCommit
        | CommitLifecycle::ReapplyMerge => true,
        CommitLifecycle::Act
        | CommitLifecycle::ActAsPrincipal
        | CommitLifecycle::PreviewMerge
        | CommitLifecycle::Undo
        | CommitLifecycle::Redo
        | CommitLifecycle::AdoptGesture
        | CommitLifecycle::ProgramTransition
        | CommitLifecycle::KeyedRun
        | CommitLifecycle::FireSchedule
        | CommitLifecycle::ReconcileBranch => false,
    }
}

fn head(world: &World) -> worth_id::CommitId {
    world.home.branch(MAIN).expect("MAIN exists").head()
}

/// Whether `reached` is `who` refused entry to `source` itself: an actor who
/// may not enter a branch reads nothing of it.
fn refused_read(reached: &Reached, source: BranchId) -> bool {
    matches!(
        reached,
        Some(Err(Error::Authz(Denied::MissingRight {
            principal,
            ability: Ability::Enter,
            target: GrantTarget::Branch(at),
        }))) if *principal == UNREAD && *at == source
    )
}

#[test]
fn only_merges_and_replays_name_a_source_read() {
    for &op in CommitLifecycle::ALL {
        let expected = match reads_a_source(op) {
            true => SourceRead::WhenPrincipalBound,
            false => SourceRead::NotApplicable,
        };
        assert_eq!(op.spec().source_read, expected, "{op:?}");
    }
}

#[test]
fn every_source_reading_operation_refuses_an_actor_who_cannot_read_the_source_and_lands_nothing() {
    let mut reading = 0;
    for &op in CommitLifecycle::ALL {
        match op.spec().source_read {
            SourceRead::NotApplicable => continue,
            SourceRead::WhenPrincipalBound => reading += 1,
        }
        let mut unread = World::new(HomeLifecycle::Open, UNREAD);
        let source = source_of(&unread, op).expect("a source-reading operation names a source");
        let before = head(&unread);
        let reached = commit_op(&mut unread, op);
        assert!(refused_read(&reached, source), "{op:?} came to {reached:?}");
        assert_eq!(head(&unread), before, "{op:?} landed for an unread actor");
        // The same actor may write the target directly: only the source
        // read refused it.
        let direct = commit_op(&mut unread, CommitLifecycle::ActAsPrincipal);
        assert!(matches!(direct, Some(Ok(()))), "{direct:?}");

        let mut granted = World::new(HomeLifecycle::Open, GRANTED);
        let before = head(&granted);
        let landed = commit_op(&mut granted, op);
        assert!(matches!(landed, Some(Ok(()))), "{op:?} came to {landed:?}");
        assert_ne!(head(&granted), before, "{op:?} landed nothing");
    }
    assert_eq!(reading, 4);
}

#[test]
fn a_principal_replay_of_a_commit_outside_the_named_source_history_is_refused() {
    let world = World::new(HomeLifecycle::Open, GRANTED);
    let before = head(&world);
    // `spare` was forked from `MAIN` before the feature commit was made.
    let from_spare = ReplayAs {
        actor: GRANTED.into(),
        source: world.spare,
    };
    let picked = world.home.cherry_pick(
        MAIN,
        world.feature_commit,
        ReplayActor::Principal(from_spare),
        None,
    );
    assert!(
        matches!(picked, Err(Error::UnknownCommit(commit)) if commit == world.feature_commit),
        "{picked:?}"
    );
    let from_feature = ReplayAs {
        actor: GRANTED.into(),
        source: world.feature,
    };
    let reverted = world.home.revert_commit(
        MAIN,
        world.main_commit,
        ReplayActor::Principal(from_feature),
        None,
    );
    assert!(
        matches!(reverted, Err(Error::UnknownCommit(_))),
        "{reverted:?}"
    );
    assert_eq!(head(&world), before);
}
