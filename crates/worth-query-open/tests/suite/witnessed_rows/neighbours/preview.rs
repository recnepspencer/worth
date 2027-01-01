use super::*;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[test]
fn merge_preview_joins_coincident_paths_from_opposite_branches() {
    let w = World::new();
    let seeded = w.edit(vec![AssembleOp::SeedPreviewRoot]);
    let (container, root, retired) = (seeded.containers[0], seeded.roots[0], seeded.steps[0]);
    let survivor = w.at(root, 30)[0];
    let deleted = w.at(root, 31)[0];
    assert_eq!(neighbours(&w.author.pin().unwrap(), survivor).0.len(), 1);
    w.runs.take();
    let branches = w.author.branches();
    let fork = branches.create("other").unwrap();
    grant(
        &w.home,
        ("on other", w.author.principal()),
        OWNER,
        GrantTarget::Branch(fork),
    );
    branches.switch(fork).unwrap();
    w.edit(vec![
        AssembleOp::DeleteStep { step: retired },
        AssembleOp::InsertStep {
            scope_raw: OWNERS[1].get(),
            container,
            offset: 10,
            run_hook: false,
        },
    ]);
    let source = w.at(root, 10)[0];
    branches.switch(MAIN).unwrap();
    w.edit(vec![
        AssembleOp::InsertStep {
            scope_raw: OWNERS[0].get(),
            container,
            offset: 50,
            run_hook: false,
        },
        AssembleOp::InsertStep {
            scope_raw: OWNERS[0].get(),
            container,
            offset: 10,
            run_hook: false,
        },
    ]);
    let distant = w.at(root, 50)[0];
    let target = w.at(root, 10)[0];
    assert_ne!(source, target);
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(!review.fast_forward());
    w.runs.take();
    review
        .with_candidate(|pin| {
            let point = SpatialBox::new([10.; 3], [10.; 3]).unwrap();
            let probe = (root, point);
            let paths = pin.settled::<ProjectedAreas>(probe)?.complete().unwrap();
            assert_eq!(paths.len(), 2);
            for end in [survivor, deleted, distant] {
                assert!(pin
                    .pairs::<FindNeighbours>(worth_query_host::PairQuery::Left(end))?
                    .complete()
                    .unwrap()
                    .is_empty());
            }
            for end in [source, target] {
                let (rows, gaps) = pin
                    .pairs::<FindNeighbours>(worth_query_host::PairQuery::Left(end))?
                    .into_parts();
                assert_eq!(gaps, []);
                assert_eq!(rows.len(), 1);
                let pair = rows[0].1.decode().unwrap();
                assert_eq!(
                    BTreeSet::from([pair.left.id(), pair.right.id()]),
                    BTreeSet::from([source.id(), target.id()])
                );
            }
            Ok(())
        })
        .unwrap();

    let reader = w.reader(&[OWNERS[0]]);
    let who = reader.principal();
    grant(
        &w.home,
        ("review", who),
        &[Ability::Merge],
        GrantTarget::Branch(MAIN),
    );
    grant(
        &w.home,
        ("enter other", who),
        &[],
        GrantTarget::Branch(fork),
    );
    w.runs.take();
    let review = reader
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    w.runs.take();
    review
        .with_candidate(|pin| {
            let point = SpatialBox::new([10.; 3], [10.; 3]).unwrap();
            let probe = (root, point);
            let paths = pin.settled::<ProjectedAreas>(probe)?.complete().unwrap();
            assert_eq!(paths.iter().map(|row| row.0).collect::<Vec<_>>(), [target]);
            for end in [source, target] {
                assert!(pin
                    .pairs::<FindNeighbours>(worth_query_host::PairQuery::Left(end))?
                    .complete()
                    .unwrap()
                    .is_empty());
            }
            Ok(())
        })
        .unwrap();
}
