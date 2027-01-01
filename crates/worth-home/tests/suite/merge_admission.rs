//! A merge lands only what the target may hold: the merged rows keep every
//! unique declaration, the merge gate decides each touched entity at its
//! partition, including entities the source created, and a revocation or a
//! commit on the target racing the merge refuses it.

use std::sync::atomic::Ordering;

use worth_authz::GrantTarget;
use worth_home::{BranchIntent, ForkNote, Home, MergeOptions};
use worth_id::{EntityId, ScopeKey};
use worth_relational::Stop;
use worth_relational::{ConflictReason, DurabilityPolicy, Error, MAIN};
use worth_value::GraphBreach;

use super::fixture::unbounded_work;
use super::fixture::{
    as_actor, home, labelled, on, racing_home, shared_main_with_fork, NODE, ROWS_GRANT, SCOPE,
};

fn exists(home: &Home, entity: EntityId) -> bool {
    home.begin(MAIN, None).unwrap().exists(entity).unwrap()
}

#[test]
fn branches_that_each_create_one_unique_value_do_not_merge() {
    let home = home();
    labelled(&home, "base", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let ours = on(&home, MAIN, "taken");
    let theirs = on(&home, fork, "taken");
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ),
        "{refused:?}"
    );
    assert!(exists(&home, ours) && !exists(&home, theirs));
}

#[test]
fn the_merge_gate_decides_an_entity_the_source_created_at_its_partition() {
    // Unmoved, `MAIN` fast-forwards; moved, the merge is a merge commit.
    for target_moved in [false, true] {
        let home = home();
        let fork = shared_main_with_fork(&home);
        if target_moved {
            on(&home, MAIN, "ours");
        }
        let inside = on(&home, fork, "inside");
        home.merge_branch(MAIN, fork, &as_actor(), None).unwrap();
        assert!(exists(&home, inside));
        let outside = home
            .act(fork, |tx| {
                tx.create(NODE, 0, ScopeKey::__from_raw_storage(2))
            })
            .unwrap()
            .0;
        let refused = home.merge_branch(MAIN, fork, &as_actor(), None);
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "an entity outside the actor's partitions is not merged (target moved: \
             {target_moved}): {refused:?}"
        );
        assert!(!exists(&home, outside));
    }
}

#[test]
fn a_revocation_racing_a_merge_commit_refuses_it() {
    let (home, armed) = racing_home(|home| {
        home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), ROWS_GRANT))
            .unwrap();
    });
    let fork = shared_main_with_fork(&home);
    on(&home, MAIN, "ours");
    let theirs = on(&home, fork, "theirs");
    armed.store(true, Ordering::SeqCst);
    let refused = home.merge_branch(MAIN, fork, &as_actor(), None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(
        refused,
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    );
    assert!(!exists(&home, theirs));
}

#[test]
fn a_commit_on_the_target_racing_a_merge_commit_refuses_it() {
    let (home, armed) = racing_home(|home| {
        on(home, MAIN, "raced");
    });
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    on(&home, MAIN, "ours");
    let theirs = on(&home, fork, "theirs");
    armed.store(true, Ordering::SeqCst);
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(
        refused,
        Err(Error::HeadMoved {
            branch: MAIN,
            heads: None
        })
    );
    assert!(!exists(&home, theirs));
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert!(exists(&home, theirs), "a fresh merge plans on the new head");
}

fn disputed_rank() -> (
    Home,
    worth_id::BranchId,
    worth_relational::Reader,
    worth_relational::Resolutions,
) {
    use super::fixture::{principal, text, LABEL};
    use super::governed::{fork, grant, BOB};
    use worth_authz::Ability;
    use worth_relational::{Reader, Resolutions, Side};
    use worth_value::Value;

    let home = home();
    let node = labelled(&home, "base", 1);
    let source = fork(&home);
    let reader = Reader::new(principal(BOB));
    let rights = &[Ability::Enter, Ability::Read, Ability::Merge];
    for (branch, rank) in [(MAIN, 2), (source, 3)] {
        grant(&home, BOB, rights, GrantTarget::Branch(branch));
        home.act(branch, |tx| {
            tx.put(node, LABEL, vec![text("base"), Value::Int(rank)])
        })
        .unwrap();
    }
    grant(&home, BOB, &[Ability::Read], GrantTarget::Scope(SCOPE));
    let mut choices = Resolutions::new();
    let preview = home
        .preview_merge(MAIN, source, &choices, &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    choices.choose(&preview.conflicts[0], Side::Source);
    (home, source, reader, choices)
}

#[test]
fn a_saved_review_is_stale_when_either_head_moves() {
    for advance_source in [false, true] {
        let (home, source, reader, choices) = disputed_rank();
        let pair = worth_id::BranchMergePair {
            target: MAIN,
            source,
        };
        let intent = BranchIntent::default();
        let digest = home
            .preview_merge(MAIN, source, &choices, &unbounded_work())
            .unwrap()
            .proposal
            .digest();
        home.save_merge_review_choices(
            pair,
            reader,
            &choices,
            &intent,
            (
                [
                    home.branch(MAIN).unwrap().head(),
                    home.branch(source).unwrap().head(),
                ],
                digest,
            ),
            &unbounded_work(),
        )
        .unwrap();
        assert!(home
            .resume_merge_review(pair, reader, &intent, &unbounded_work())
            .unwrap()
            .is_some());
        let reversed = worth_id::BranchMergePair {
            target: source,
            source: MAIN,
        };
        assert!(home
            .resume_merge_review(reversed, reader, &intent, &unbounded_work())
            .unwrap()
            .is_none());
        on(&home, if advance_source { source } else { MAIN }, "new");
        assert!(matches!(
            home.resume_merge_review(pair, reader, &intent, &unbounded_work()),
            Err(Error::MergePlanChanged)
        ));
    }
}

#[test]
fn a_review_saved_during_a_merge_is_retired_without_refusing_the_merge() {
    let (home, source, reader, choices) = disputed_rank();
    let pair = worth_id::BranchMergePair {
        target: MAIN,
        source,
    };
    let before = home.branch(MAIN).unwrap().head();
    let intent = BranchIntent::default();
    let digest = home
        .preview_merge(MAIN, source, &choices, &unbounded_work())
        .unwrap()
        .proposal
        .digest();
    let options = MergeOptions {
        resolutions: choices.clone(),
        expected: Some(digest),
        ..MergeOptions::default()
    };
    // The note runs after the merge has read its inputs, before it seals.
    let mut saved = false;
    home.merge_branch(
        MAIN,
        source,
        &options,
        Some(&mut |_| {
            home.save_merge_review_choices(
                pair,
                reader,
                &choices,
                &intent,
                ([before, home.branch(source)?.head()], digest),
                &unbounded_work(),
            )?;
            saved = home
                .resume_merge_review(pair, reader, &intent, &unbounded_work())?
                .is_some();
            Ok(())
        }),
    )
    .unwrap();
    assert!(saved);
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
    assert!(home
        .resume_merge_review(pair, reader, &intent, &unbounded_work())
        .unwrap()
        .is_none());
}

#[test]
fn cancelled_up_to_date_preview_refuses() {
    let home = home();
    let source = shared_main_with_fork(&home);
    let cancel = worth_exec::CancellationSource::new();
    cancel.cancel();
    let work = worth_exec::issue_root_work(
        worth_exec::ExecutionRequestPolicy::Serial,
        worth_exec::unbounded_budget(),
        cancel.token(),
    );
    let result = home.preview_merge(MAIN, source, &Default::default(), &work);
    assert_eq!(
        result.err().unwrap().interruption(),
        Some(Stop::Execution(worth_exec::ExecutionStop::Cancelled))
    );
}
