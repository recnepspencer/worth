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

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "layout.block_key", version = 1, life = owner)]
pub struct BlockKey(pub BoundedString<32>);

#[derive(WorthEntity)]
#[worth(name = "layout.block", disclosed_with = Recipe, keyed = BlockKey)]
pub struct Block {
    pub owner: EntityRef<Recipe>,
    pub area: SpatialBox<3>,
}

#[derive(WorthIndex)]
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
#[worth(name = "layout.count", question = EntityRef<Block>, output = u64, reads(Overlap::LEFT), memo = none)]
pub struct Count;

#[worth_query_host::action(name = "layout.edit", writes(Recipe, Block))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Layout, Edit>,
) -> Result<
    (
        EntityRef<Block>,
        EntityRef<Block>,
        EntityRef<Block>,
        EntityRef<Block>,
    ),
    worth_query_host::Error,
> {
    let owner = d.insert(Recipe {
        weight: 1,
        steps: 2,
    })?;
    let mut block = |key: &str, x| {
        d.insert_child(
            owner,
            &BlockKey(BoundedString::new(key).unwrap()),
            Block {
                owner,
                area: cube([x, 0.0, 0.0], 1.0),
            },
        )
    };
    let near = block("a", 0.0)?;
    let removed = block("b", 0.5)?;
    let far = block("c", 10.0)?;
    let cold = block("d", 10.5)?;
    Ok((near, removed, far, cold))
}

#[worth_query_host::action(name = "layout.program.delete_block", writes(Block))]
pub fn delete_block(
    d: &mut worth_query_host::Draft<'_, Layout, DeleteBlock>,
    row: worth_query_decl::EntityRef<Block>,
) -> Result<(), worth_query_host::Error> {
    d.delete(row)
}

worth_program! {
    pub struct Layout;
    name: "layout.program",


    declare: [Find, Areas, Recipe, Block, Overlap, Edit, Count, DeleteBlock],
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
        .act(Run::fresh(Edit {}))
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
        .act(Run::fresh(DeleteBlock { row: removed }))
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
