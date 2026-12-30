//! A witnessed pin behind the head cannot publish the answers it computes.
//! Every question still has one answer during the current settlement.
use super::*;
use std::sync::{Arc, Mutex};
use worth_query_decl::{Answer::Answered, WorthBinaryValue, WorthQuestion, WorthRecipe};
use worth_query_host::RecipeContext;

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(namespace = "yard.clash.band")]
pub struct Band {
    right: EntityId,
    depth: u32,
    shared: bool,
}

impl WorthQuestion for Band {}
impl WorthRecipe for Report {
    type Question = Band;
    type Rejection = u64;
}

type Runs = Arc<Mutex<Vec<u32>>>;

fn open_reports(disk: &RamDisk, runs: &Runs) -> Home<Yard> {
    let runs = runs.clone();
    builder(disk, false)
        .recipe::<Report>(async move |mut ctx: RecipeContext<'_, Yard>, q: Band| {
            runs.lock().unwrap().push(q.depth);
            if q.depth == 0 {
                let page = ctx.pairs_of_right::<Meet>(EntityRef::new(q.right)?)?;
                return Ok(Answered(
                    shown(page).first().map_or(0, |row| 1 + row.1 / 10),
                ));
            }
            let answer = ctx
                .ask::<Report>(Band {
                    depth: q.depth - 1,
                    ..q
                })
                .await?;
            if q.shared && q.depth >= 2 {
                // The earlier child's first child is also a direct dependency.
                let shared = ctx
                    .ask::<Report>(Band {
                        depth: q.depth - 2,
                        ..q
                    })
                    .await?;
                assert_eq!(answer, shared);
            }
            Ok(answer)
        })
        .open()
        .unwrap()
        .0
}

fn reports(disk: &RamDisk, runs: &Runs) -> World {
    let world = enroll(
        open_reports(disk, runs),
        &[OWNERS[0], OWNERS[1], OWNERS[2], APART],
    );
    edit(&world.author, |d| meet(d, world.parts));
    world
}

fn take(runs: &Runs) -> Vec<u32> {
    std::mem::take(&mut *runs.lock().unwrap())
}

#[test]
fn a_changed_child_is_recalled_during_parent_rerun_on_a_pin_behind_head() {
    let runs = Runs::default();
    let world = reports(&RamDisk::new(), &runs);
    let q = Band {
        right: world.parts[2].id(),
        depth: 2,
        shared: false,
    };
    assert_eq!(world.pin().ask::<Report>(q).unwrap(), Answered(1));
    assert_eq!(take(&runs), [2, 1, 0]);
    edit(&world.author, |d| d.set(world.parts[2], Part::GAP, 17));
    let pin = world.pin();
    edit(&world.author, |d| d.set(world.parts[2], Part::GAP, 37));
    let before = world.home.diagnostics().reading_stats();
    for _ in 0..2 {
        assert_eq!(
            world.home.ask_persisted::<Report>(&pin, q).unwrap(),
            Answered(2)
        );
        assert_eq!(take(&runs), [0, 1, 2]);
        let after = world.home.diagnostics().reading_stats();
        assert_eq!(after.admitted, before.admitted);
        assert_eq!(after.staged, 0);
    }
}

#[test]
fn shared_children_run_once_per_settlement_and_never_survive_reopen_behind_head() {
    let disk = RamDisk::new();
    let runs = Runs::default();
    let world = reports(&disk, &runs);
    let q = Band {
        right: world.parts[2].id(),
        depth: 10,
        shared: true,
    };
    let at = world.pin().commit();
    let reader = world.reader.principal();
    edit(&world.author, |d| d.set(world.parts[2], Part::GAP, 37));
    let check = |home: &Home<Yard>| {
        let pin = home.session(reader).unwrap().pin_at(at).unwrap();
        assert_eq!(home.ask_persisted::<Report>(&pin, q).unwrap(), Answered(1));
        let seen = take(&runs);
        assert_eq!(seen.len(), 11);
        assert_eq!(seen, (0..=10).rev().collect::<Vec<_>>());
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        assert_eq!(home.diagnostics().reading_stats().answer_bytes, 0);
    };
    check(&world.home);
    check(&world.home);
    drop(world);
    check(&open_reports(&disk, &runs));
}

#[test]
fn an_equal_child_replaces_the_parent_witness_before_release() {
    let runs = Runs::default();
    let world = reports(&RamDisk::new(), &runs);
    let [first, second, right] = world.parts;
    let q = Band {
        right: right.id(),
        depth: 1,
        shared: false,
    };
    assert_eq!(world.pin().ask::<Report>(q).unwrap(), Answered(1));
    assert_eq!(take(&runs), [1, 0]);
    let replacement = edit(&world.author, |d| {
        part_from(d, second)?;
        let replacement = d.in_scope(APART).insert(Part {
            gap: 7,
            spot: None,
            against: None,
        })?;
        meet(d, [first, replacement, right])?;
        Ok(replacement)
    });
    let pin = world.pin();
    assert_eq!(pin.ask::<Report>(q).unwrap(), Answered(1));
    assert_eq!(take(&runs), [0]);
    let posture = world.posture();
    edit(&world.author, |d| d.move_scope(replacement, DENIED));
    assert_eq!(world.posture(), posture);
    assert_eq!(pin.ask::<Report>(q).unwrap(), Answered(0));
    // The parent must notice the new witness at its own disclosure check.
    // Discovering the loss later via a crossed child would run the leaf first.
    assert_eq!(take(&runs), [1, 0]);
}
