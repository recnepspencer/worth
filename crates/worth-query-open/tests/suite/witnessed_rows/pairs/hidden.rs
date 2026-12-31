//! A supplier's block the reader may not see changes nothing the reader is
//! told.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::PinnedSnapshotOpsExt;

/// What the reader is told of `ids` now, with its posture's movement and the
/// wakes since the last look.
struct Watcher {
    reader: Session<Floor>,
    ids: Vec<EntityRef<Block>>,
    wakes: Arc<AtomicUsize>,
    changes: worth_query_ops::Changes,
}

impl Watcher {
    fn new(shop: &Shop, ids: &[EntityRef<Block>]) -> Self {
        let reader = shop.reader("reader", &[Ability::Read], &OWNERS);
        let changes = reader.changes().unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let woken = move || {
            woken.fetch_add(1, Ordering::Relaxed);
        };
        changes.on_dirty(woken).unwrap();
        Self {
            reader,
            ids: ids.to_vec(),
            wakes,
            changes,
        }
    }

    fn told(&mut self) -> String {
        let wakes = self.wakes.swap(0, Ordering::Relaxed);
        let frame = self.changes.poll().unwrap();
        let pin = self.reader.pin().unwrap();
        let pages: Vec<_> = self.ids.iter().map(|&id| near(&pin, id)).collect();
        let refused = edit_refused(&self.reader, self.ids[0]);
        let (rows, posture) = (pin.rows_projected(), pin.disclosure_fingerprint().unwrap());
        format!("{wakes} {frame:?} {pages:?} {refused} {rows} {posture:?}")
    }
}

fn edit_refused(session: &Session<Floor>, block: EntityRef<Block>) -> String {
    let acted = session.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![FloorOp::SetLoad { block, load: 9 }]).unwrap(),
    }));
    let refused = acted.and_then(Acted::executed).map(|_| ()).unwrap_err();
    format!("{refused:?} {refused}")
}

/// Everything a reader is told while a supplier works on a block standing
/// among the reader's, or on none.
fn transcript(supplied: bool) -> Vec<String> {
    let shop = Shop::new();
    let ids = shop.insert(&[0.0, 1.0, 9.0].map(|x| (OWNERS[0], cube([x, 0.0, 0.0], 1.0))));
    let mut watcher = Watcher::new(&shop, &ids);
    let mut told = vec![watcher.told()];
    let hidden = supplied.then(|| shop.insert(&[(DENIED, cube([0.0; 3], 1.0))])[0]);
    told.push(watcher.told());
    let steps: [&dyn Fn(EntityRef<Block>); 5] = [
        &|block| shop.place(block, cube([8.0, 0.0, 0.0], 2.0)),
        &|block| {
            let _ = edit(&shop.author, vec![FloorOp::SetLoad { block, load: -1 }]);
        },
        &|block| shop.place(block, cube([0.0; 3], 3.0)),
        &|block| {
            let _ = edit(&shop.author, vec![FloorOp::SetLoad { block, load: 1 }]);
        },
        &|block| {
            let _ = edit(&shop.author, vec![FloorOp::DeleteBlock { block }]);
        },
    ];
    for step in steps {
        hidden.into_iter().for_each(step);
        told.push(watcher.told());
    }
    // The reader loses the one owner whose pairs it could see.
    let id = worth_query_host::grant_named(format!("reader in {}", OWNERS[0].get()).as_bytes());
    let target = GrantTarget::Scope(OWNERS[0]);
    shop.home.govern(|tx| tx.revoke(target, id)).unwrap();
    told.push(watcher.told());
    told
}

#[test]
fn a_hidden_block_that_comes_moves_refuses_and_goes_is_never_told_of() {
    let (with, without) = (transcript(true), transcript(false));
    assert_eq!(with, without);
    assert!(with[0].contains("Withheld"), "the reader does see a pair");
    assert!(!with.last().unwrap().contains("Withheld"));
}

/// What a reader of the block alone is told as its hidden recipe changes.
fn recipe_world(steps: i64) -> [String; 3] {
    let shop = Shop::new();
    let ids = shop.insert(&[0.0, 1.0].map(|x| (OWNERS[0], cube([x, 0.0, 0.0], 1.0))));
    let recipe = edit(
        &shop.author,
        vec![FloorOp::InsertLinkedRecipe {
            scope_raw: DENIED.get(),
            weight: 5,
            steps,
            block: ids[0],
        }],
    )
    .recipes[0];
    let mut watcher = Watcher::new(&shop, &ids);
    let first = watcher.told();
    shop.runs.take();
    edit(
        &shop.author,
        vec![FloorOp::SetRecipeSteps {
            recipe,
            steps: steps + 1,
        }],
    );
    assert_eq!(shop.runs.take(), (vec![], vec![]));
    let second = watcher.told();
    // The refused edit in what was told settled too, before it was refused.
    shop.runs.take();
    edit(
        &shop.author,
        vec![FloorOp::SetRecipeWeight { recipe, weight: 6 }],
    );
    assert_eq!(shop.runs.take().0.len(), 1);
    let load = |weight: i64| {
        let (rows, _) = near(&watcher.reader.pin().unwrap(), ids[0]);
        assert!(rows.values().all(|row| row.1 == 2 + weight) && rows.len() == 1);
    };
    load(6);
    [first, second, watcher.told()]
}

#[test]
fn a_released_weight_reaches_the_pair_and_the_rest_of_the_recipe_does_not() {
    let (one, other) = (recipe_world(11), recipe_world(9_876_543));
    assert_eq!(one, other);
    assert!(one[0] != one[2] && !other.concat().contains("987654"));
    assert!(one[1].starts_with("0 "), "a private step wakes nobody");
}

#[test]
fn a_callback_that_names_a_third_block_refuses_its_commit() {
    let shop = Shop::new();
    let ids = shop.insert(&[0.0, 50.0].map(|x| (DENIED, cube([x, 0.0, 0.0], 1.0))));
    let (third, disk) = (ids[1], RamDisk::new());
    let home = worth_query_open::HomeBuilder::<Floor>::new(RamMedia::new(&disk), config())
        .provide(FloorHooks::default())
        .bind_pair_producer::<FindNear>(
            move |reads, _, _| {
                // Catching the refusal does not let the commit through.
                let _ = reads.read_field(third, Block::LOAD);
                Ok(Some(NearOpen { load: 0 }))
            },
            Box::new(|_, _, _, _| Ok(0)),
        )
        .bind_recipe::<Found>(|c, asked| Ok(found(c, asked)?))
        .open()
        .unwrap()
        .0;
    let who = crate::suite::fixture::principal(&home, "author", OWNER);
    let session = home.session(who).unwrap();
    let insert = |x: f64| {
        let area = cube([x, 0.0, 0.0], 1.0);
        let acted = session.act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![FloorOp::InsertBlock {
                scope_raw: None,
                area,
                load: 1,
                cost: 1,
                run_hook: false,
            }])
            .unwrap(),
        }));
        acted.and_then(Acted::executed).map(|_| ())
    };
    insert(0.0).unwrap();
    assert!(
        insert(1.0).is_err(),
        "the pair names a row that is not its own"
    );
    insert(20.0).unwrap();
}
