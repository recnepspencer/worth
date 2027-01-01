use super::*;
use crate::suite::fixture::{grant, OWNER};
use crate::suite::one_job::AskOnce;
use worth_query_decl::Ability;
use worth_query_host::{GrantTarget, Session, MAIN};
use worth_query_ops::{OpsReadExt, OpsSessionExt};

pub(super) fn edit(s: &Session<Assembly>, ops: Vec<AssemblyOp>) -> AssemblyOut {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}
fn poses(s: &Session<Assembly>, root: EntityRef<Root>, pose: i64) -> Vec<(EntityId, i64)> {
    let probe = (root, area(pose));
    s.pin()
        .unwrap()
        .settled::<ProjectedAreas>(probe)
        .unwrap()
        .complete()
        .unwrap()
        .into_iter()
        .map(|row| (row.0.id(), row.1.decode().unwrap().pose))
        .collect()
}

#[test]
fn shared_member_moves_once_for_each_visible_or_hidden_parent() {
    let count = Arc::new(AtomicUsize::new(0));
    let home = open(&RamDisk::new(), count.clone());
    let author = principal(&home, "builder", OWNER);
    let other = super::super::DENIED;
    grant(&home, ("other", author), OWNER, GrantTarget::Scope(other));
    let s = home.session(author).unwrap();
    let reader = home
        .session(principal(&home, "reader", &[Ability::Read]))
        .unwrap();
    let seeded = edit(&s, vec![AssemblyOp::SeedSharedMember]);
    let (root, start, shared, member) = (
        seeded.roots[0],
        seeded.containers[0],
        seeded.containers[1],
        seeded.steps[0],
    );
    let before = poses(&reader, root, 11);
    assert_eq!(before.len(), 1);
    let hidden = edit(
        &s,
        vec![AssemblyOp::InsertScopedInnerStep {
            scope_raw: other.get(),
            container: start,
            offset: 20,
            target: shared,
        }],
    )
    .steps[0];
    assert_eq!(before, poses(&reader, root, 11));
    assert!(poses(&reader, root, 21).is_empty());
    assert_eq!(poses(&s, root, 21).len(), 1);
    count.store(0, Ordering::Relaxed);
    let stats = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .path_stats::<PlacePaths>();
    edit(
        &s,
        vec![AssemblyOp::SetStepOffset {
            step: member,
            offset: 3,
        }],
    );
    assert_eq!(poses(&s, root, 13).len(), 1);
    assert_eq!(poses(&s, root, 23).len(), 1);
    assert_eq!(count.load(Ordering::Relaxed), 2);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .path_stats::<PlacePaths>()
            .executions
            - stats.executions,
        2
    );
    edit(
        &s,
        vec![AssemblyOp::SetStepOffset {
            step: hidden,
            offset: 0,
        }],
    );
    assert!(poses(&s, root, 23).is_empty());
    assert_eq!(poses(&s, root, 13).len(), 1);
}

fn chain(
    s: &Session<Assembly>,
    outer: i64,
    middle: i64,
) -> (EntityRef<Root>, EntityRef<Step>, EntityRef<Step>) {
    let seeded = edit(s, vec![AssemblyOp::SeedThreeStepChain { outer, middle }]);
    (seeded.roots[0], seeded.steps[0], seeded.steps[1])
}

#[test]
fn equal_pose_stops_and_two_changed_ancestors_reach_the_leaf_once() {
    let count = Arc::new(AtomicUsize::new(0));
    let home = open(&RamDisk::new(), count.clone());
    let s = home.session(principal(&home, "builder", OWNER)).unwrap();
    let (root, first, second) = chain(&s, 101, 3);
    count.store(0, Ordering::Relaxed);
    edit(
        &s,
        vec![AssemblyOp::SetStepOffset {
            step: first,
            offset: 102,
        }],
    );
    assert_eq!(count.swap(0, Ordering::Relaxed), 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .path_stats::<PlacePaths>()
            .early_cutoffs,
        1
    );
    edit(
        &s,
        vec![
            AssemblyOp::SetStepOffset {
                step: first,
                offset: 10,
            },
            AssemblyOp::SetStepOffset {
                step: second,
                offset: 20,
            },
        ],
    );
    assert_eq!(count.swap(0, Ordering::Relaxed), 3);
    assert_eq!(poses(&s, root, 34).len(), 1);
    assert_eq!(count.load(Ordering::Relaxed), 0);
    let fork = s.branches().create("move").unwrap();
    s.branches().switch(fork).unwrap();
    edit(
        &s,
        vec![AssemblyOp::SetStepOffset {
            step: second,
            offset: 30,
        }],
    );
    let moved = poses(&s, root, 44);
    assert_eq!(moved.len(), 1);
    s.branches().switch(MAIN).unwrap();
    edit(
        &s,
        vec![AssemblyOp::SetStepOffset {
            step: first,
            offset: 12,
        }],
    );
    s.branches().merge_branch(fork, None, None).unwrap();
    assert_eq!(poses(&s, root, 46), [(moved[0].0, 46)]);
    assert!(poses(&s, root, 44).is_empty());
    let fresh = open(&RamDisk::new(), Arc::default());
    let rebuilt = fresh.session(principal(&fresh, "builder", OWNER)).unwrap();
    let (other, _, _) = chain(&rebuilt, 12, 30);
    for position in [12, 42, 46] {
        assert_eq!(poses(&s, root, position), poses(&rebuilt, other, position));
    }
}

#[test]
fn only_the_overridden_root_requires_the_substitute() {
    let home = open(&RamDisk::new(), Arc::default());
    let who = principal(&home, "author", EDITOR);
    let s = home.session(who).unwrap();
    let private = super::super::DENIED;
    grant(
        &home,
        ("substitute", who),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let reader = home
        .session(principal(&home, "reader", &[Ability::Read]))
        .unwrap();
    let seeded = edit(
        &s,
        vec![AssemblyOp::SeedOverrideRoots {
            private_raw: private.get(),
            public_raw: crate::suite::fixture::SCOPE.get(),
        }],
    );
    let (left, right, replacement, first) = (
        seeded.roots[0],
        seeded.roots[1],
        seeded.containers[0],
        seeded.steps[0],
    );
    let unchanged = poses(&reader, right, 7);
    assert_eq!(unchanged.len(), 1);
    assert_eq!(poses(&reader, left, 7).len(), 1);
    let change = edit(
        &s,
        vec![AssemblyOp::InsertOverride {
            root: left,
            member: first,
            substitute: None,
        }],
    )
    .overrides[0];
    assert!(poses(&s, left, 2).is_empty());
    assert!(poses(&s, left, 7).is_empty());
    assert_eq!(poses(&reader, right, 7), unchanged);
    edit(
        &s,
        vec![AssemblyOp::SetOverrideSubstitute {
            change,
            substitute: Some(replacement),
        }],
    );
    assert_eq!(poses(&reader, right, 7), unchanged);
    assert!(poses(&reader, left, 7).is_empty());
    assert_eq!(poses(&s, left, 10).len(), 1);
    assert!(poses(&reader, left, 10).is_empty());
    assert_eq!(poses(&reader, left, 2).len(), 1);
}

#[test]
fn private_supplier_edits_are_quiet_and_the_released_extent_moves_the_path() {
    use worth_query_host::{Frame, Pace};
    let home = open(&RamDisk::new(), Arc::default());
    let who = principal(&home, "author", EDITOR);
    let s = home.session(who).unwrap();
    let private = super::super::DENIED;
    grant(
        &home,
        ("supplier", who),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let reader = home
        .session(principal(&home, "reader", &[Ability::Read]))
        .unwrap();
    let seeded = edit(
        &s,
        vec![AssemblyOp::SeedSuppliedRoot {
            private_raw: private.get(),
        }],
    );
    let (root, supplier) = (seeded.roots[0], seeded.steps[0]);
    let before = poses(&reader, root, 7);
    assert_eq!(before.len(), 1);
    let mut live = reader
        .live_settled::<ProjectedAreas>((root, area(7)), Pace::immediate())
        .unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
    let wakes = Arc::new(AtomicUsize::new(0));
    let delivered = wakes.clone();
    live.notifications()
        .on_dirty(move || {
            delivered.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    edit(
        &s,
        vec![AssemblyOp::SetStepCost {
            step: supplier,
            cost: 987654,
        }],
    );
    assert_eq!(poses(&reader, root, 7), before);
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    edit(
        &s,
        vec![AssemblyOp::SetStepOffset {
            step: supplier,
            offset: 6,
        }],
    );
    assert_eq!(poses(&reader, root, 8).len(), 1);
    assert!(wakes.load(Ordering::Relaxed) > 0);
    assert!(matches!(live.poll().unwrap(),Frame::Delta(delta) if delta.removed.len()==1));
}

#[test]
fn every_lean_coverage_case_is_disclosed_even_without_hits() {
    use crate::suite::lean_vectors::{definition, numbers};
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean"
    );
    let home = open(&RamDisk::new(), Arc::default());
    let s = home.session(principal(&home, "builder", EDITOR)).unwrap();
    let data = numbers(definition(lean, "pathVector"));
    let (cases, remainder) = data.as_chunks::<4>();
    assert!(remainder.is_empty() && !cases.is_empty());
    for &[hit, blocked, refused, gaps] in cases {
        let root = edit(
            &s,
            vec![AssemblyOp::SeedLeanCoverage {
                hit,
                blocked,
                refused,
            }],
        )
        .roots[0];
        let probe = (root, area(42));
        let (hits, coverage) = s
            .pin()
            .unwrap()
            .settled::<ProjectedAreas>(probe)
            .unwrap()
            .into_parts();
        assert_eq!(hits.len(), usize::try_from(hit).unwrap());
        assert_eq!(coverage.len(), usize::try_from(blocked + gaps).unwrap());
        assert_eq!(
            coverage
                .iter()
                .any(|g| g.reason == UndecidedReason::Ancestor),
            blocked == 1
        );
    }
}

#[test]
fn preview_and_memo_agree_on_coverage_only_after_publication() {
    use worth_query_host::Proposal;
    let home = open(&RamDisk::new(), Arc::default());
    let s = home.session(principal(&home, "builder", EDITOR)).unwrap();
    let seeded = edit(
        &s,
        vec![AssemblyOp::SeedRootWithSteps {
            size: 1,
            offsets: vec![1],
        }],
    );
    let (root, member) = (seeded.roots[0], seeded.steps[0]);
    let probe = (root, area(42));
    let missing = || {
        let asked = super::tiles::Unresolved::of(root);
        s.pin()
            .unwrap()
            .once::<super::tiles::Missing>(asked)
            .unwrap()
    };
    assert_eq!(missing(), 0);
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let sample = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .path_settlement::<PlacePaths>()
            .unwrap()
    };
    let initial = sample();
    let (preview, staged) = s
        .with((
            &s.plan(Edit {
                ops: worth_query_decl::BoundedVec::new(vec![AssemblyOp::SetStepOffset {
                    step: member,
                    offset: -1,
                }])
                .unwrap(),
            })
            .unwrap(),
            None,
        ))
        .and_then(|proposal| {
            proposal
                .inspect(|_, pin| Ok(pin.settled::<ProjectedAreas>(probe)?.into_parts().1.len()))
        })
        .and_then(Proposal::settled)
        .unwrap();
    let work = sample().since(initial).unwrap();
    assert_eq!(work.settlement.attempts.commit_preview.executions, 1);
    assert_eq!(work.settlement.attempts.canonical.executions, 0);
    assert_eq!(preview, 1);
    assert_eq!(missing(), 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .compared,
        before.compared
    );
    staged.publish().unwrap();
    assert_eq!(missing(), 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .compared,
        before.compared + 1
    );
}
