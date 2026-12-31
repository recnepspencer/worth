//! Each block inherits disclosure from its recipe. Removing the block also
//! removes its deciding edge, even though other blocks retain their owners.
use super::{cube, Recipe};
use crate::suite::fixture::{config, principal, EDITOR};
use crate::suite::one_job::{runs, SaveOnce};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::*;
use worth_query_host::{Home, Run};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "layout.block", disclosed_with = Recipe)]
pub struct Block {
    pub owner: EntityRef<Recipe>,
    pub area: SpatialBox<3>,
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "layout.areas", on = Block, spatial(area))]
pub struct Areas;

#[derive(WorthSettledRow)]
#[worth(name = "layout.overlap", key(left, right), witnessed_by(left, right))]
pub struct Overlap {
    pub left: EntityRef<Block>,
    pub right: EntityRef<Block>,
    pub weight: u64,
}

#[derive(WorthPairProducer)]
#[worth(name = "layout.find", left = Areas, right = Areas, row = Overlap, pad = 0.0, reads(Block::AREA))]
pub struct Find;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "layout.count", question = EntityRef<Block>, output = u64, reads(Overlap::LEFT))]
pub struct Count;

#[derive(WorthAction)]
#[worth(name = "layout.edit", writes(Recipe, Block))]
pub struct Edit {}

worth_program! {
    pub struct Layout;
    name: "layout.program", entities: [Recipe, Block], indexes: [Areas],
    settled: [Overlap], pair_producers: [Find], recipes: [Count], actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn removing_a_class_member_reruns_only_its_overlapping_group() {
    let disk = RamDisk::new();
    let pairs = Arc::new(AtomicUsize::new(0));
    let open = || {
        let calls = pairs.clone();
        worth_query_open::HomeBuilder::<Layout>::new(RamMedia::new(&disk), config())
            .bind_pair_producer::<Find>(
                move |_, _, _| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(Some(OverlapOpen { weight: 1 }))
                },
                (),
            )
            .bind_recipe::<Count>(|r, end| {
                Ok(r.pairs::<Find>(worth_query_ops::PairQuery::Left(*end))?
                    .complete()
                    .unwrap()
                    .len() as u64)
            })
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let who = principal(&home, "writer", EDITOR);
    let writer = home.session(who).unwrap();
    let (near, removed, far, cold) = writer
        .act(Run::fresh(who, Edit {}), |d, _| {
            let owner = d.insert(Recipe {
                weight: 1,
                steps: 2,
            })?;
            let mut block = |key: &[u8], x| {
                d.insert_child(
                    owner,
                    key,
                    Block {
                        owner,
                        area: cube([x, 0.0, 0.0], 1.0),
                    },
                )
            };
            let near = block(b"a", 0.0)?;
            let removed = block(b"b", 0.5)?;
            let far = block(b"c", 10.0)?;
            let cold = block(b"d", 10.5)?;
            Ok((near, removed, far, cold))
        })
        .unwrap()
        .executed()
        .unwrap()
        .0;
    let count = |home: &Home<Layout>, end: EntityRef<Block>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        runs::<_, Count, _>(home, &pin, || home.save::<Count>(&pin, end).unwrap())
    };
    assert_eq!(count(&home, near), (1, 1));
    assert_eq!(count(&home, far), (1, 1));
    assert_eq!(count(&home, cold), (1, 1));
    assert!(pairs.swap(0, Ordering::Relaxed) > 0);
    writer
        .act(Run::fresh(who, Edit {}), |d, _| d.delete(removed))
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(count(&home, near), (0, 1));
    assert_eq!(count(&home, far), (1, 0));
    drop(writer);
    home.close().unwrap();
    drop(home);
    let reopened = open();
    assert_eq!(count(&reopened, near), (0, 0));
    assert_eq!(count(&reopened, far), (1, 0));
    assert_eq!(count(&reopened, cold), (1, 0));
    assert_eq!(pairs.load(Ordering::Relaxed), 0);
}
