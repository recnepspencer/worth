//! Two homes hold the same rows through the same edits; in one of them the
//! rows also move between scopes their reader reads alike. Every read the
//! front door answers is the same bytes in both: pages and cursors under
//! several keys, index probes, ranked search, graph reads, old pins,
//! merges and a reopened home. Rows moving among scopes the reader cannot
//! see are the second twin.

use worth_query_ops::{OpsLiveExt, OpsQueryPageExt};
mod reads;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    WorthAction, WorthEntity, WorthManagedIndex, WorthMultikeyIndex, WorthProjection, WorthQuery,
};
use worth_query_host::{
    Acted, Draft, Error, GrantTarget, Home, Pace, Run, Session, Side, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::QueryPlan;

use self::reads::{rows, told};
use super::fixture::{config, grant, principal, text, Held, OWNER, SCOPE, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "twin.item")]
pub struct Item {
    pub code: i64,
    pub rank: i64,
    pub weight: i64,
    pub body: BoundedString<64>,
    #[worth(sensitive)]
    pub risk: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "twin.links", from = Item, to = Item, cross_context)]
pub struct Links;

#[derive(WorthProjection)]
#[worth(of = Item)]
pub struct Ranked {
    pub rank: i64,
}

#[derive(WorthAction)]
#[worth(name = "twin.edit", writes(Item, Links))]
pub struct Edit {}

#[derive(WorthManagedIndex)]
#[worth(name = "twin.codes", on = Item, ordered(code))]
pub struct Codes;

#[derive(WorthMultikeyIndex)]
#[worth(name = "twin.text", on = Item, bm25(body))]
pub struct Text;

#[derive(WorthQuery)]
#[worth(name = "twin.in_codes", from = Item, public, order_by(rank = desc, weight), limit = 3)]
pub struct InCodes {
    #[worth(on = code, cmp = "in")]
    pub codes: Vec<i64>,
}

#[derive(WorthQuery)]
#[worth(name = "twin.from_code", from = Item, public, order_by(weight = desc), limit = 2)]
pub struct FromCode {
    #[worth(on = code, cmp = ">=")]
    pub least: i64,
}

#[derive(WorthQuery)]
#[worth(name = "twin.everything", from = Item, public, order_by(risk = desc, rank), limit = 3)]
pub struct Everything;

worth_program! {
    pub struct Twin;
    name: "twin.core",
    entities: [Item],
    relations: [Links],
    queries: [InCodes, FromCode, Everything],
    indexes: [Codes, Text],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const SEEN: [ScopeKey; 3] = [
    SCOPE,
    ScopeKey::__from_raw_storage(1),
    ScopeKey::__from_raw_storage(u64::MAX - 64),
];
const HIDDEN: [ScopeKey; 3] = [
    ScopeKey::__from_raw_storage(7),
    ScopeKey::__from_raw_storage(3),
    ScopeKey::__from_raw_storage(u64::MAX - 70),
];

struct World {
    disk: RamDisk,
    home: Home<Twin>,
    editor: Session<Twin>,
    reader: Session<Twin>,
    rows: Vec<EntityRef<Item>>,
    hidden: Vec<EntityRef<Item>>,
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

fn act<R>(
    who: &Session<Twin>,
    mut edit: impl FnMut(&mut Draft<'_, Twin, Edit>) -> Result<R, Error>,
) -> Result<R, Error> {
    (who.act(Run::fresh(who.principal(), Edit {}), |draft, _| edit(draft)))
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

const WORDS: [&str; 4] = [
    "alpha",
    "beta gamma",
    "alpha beta",
    "alpha alpha gamma delta",
];

fn world() -> World {
    let disk = RamDisk::new();
    let home = worth_query_open::HomeBuilder::<Twin>::new(RamMedia::new(&disk), config())
        .open()
        .unwrap()
        .0;
    let editor = principal(&home, "editor", OWNER);
    let reader = principal(&home, "reader", VIEWER);
    for scope in SEEN.into_iter().skip(1).chain(HIDDEN) {
        let at = GrantTarget::Scope(scope);
        grant(&home, (&format!("edit{scope:?}"), editor), OWNER, at);
        if SEEN.contains(&scope) {
            grant(&home, (&format!("read{scope:?}"), reader), VIEWER, at);
        }
    }
    let (editor, reader) = (home.session(editor).unwrap(), home.session(reader).unwrap());
    let insert = |scope| {
        act(&editor, |w| {
            w.in_scope(scope);
            let rows = (0..14_i64)
                .map(|i| {
                    w.insert(Item {
                        code: i % 3,
                        rank: i % 2,
                        weight: i % 4 / 3,
                        body: text(WORDS[i as usize % 4]),
                        risk: i,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            for (at, &row) in rows.iter().enumerate() {
                for step in [1, 4, 5] {
                    w.relate::<Links>(row, rows[(at + step) % rows.len()])?;
                }
            }
            Ok(rows)
        })
        .unwrap()
    };
    let (rows, hidden) = (insert(SCOPE), insert(HIDDEN[0]));
    World {
        disk,
        home,
        editor,
        reader,
        rows,
        hidden,
    }
}

impl World {
    fn told(&self) -> Vec<String> {
        told(&self.reader.pin().unwrap(), &self.rows)
    }

    fn place(&self, rows: &[EntityRef<Item>], rng: &mut Rng, among: &[ScopeKey]) {
        act(&self.editor, |w| {
            for &row in rows {
                if rng.below(2) == 0 {
                    w.move_scope(row, among[rng.below(among.len())])?;
                }
            }
            Ok(())
        })
        .unwrap();
    }

    fn set(&self, row: usize, field: usize, value: i64) {
        act(&self.editor, |w| {
            let at = self.rows[row];
            match field {
                0 => w.set(at, Item::CODE, value),
                1 => w.set(at, Item::RANK, value),
                2 => w.set(at, Item::WEIGHT, value),
                _ => w.set(at, Item::BODY, text(WORDS[value as usize])),
            }
        })
        .unwrap();
    }
}

#[test]
fn rows_moved_among_visible_scopes_read_as_rows_that_never_moved() {
    for seed in 1..=4_u64 {
        let (moved, still) = (world(), world());
        assert_eq!(moved.rows, still.rows);
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut pins = Vec::new();
        for step in 0..14 {
            moved.place(&moved.rows, &mut rng, &SEEN);
            let context = format!("seed {seed} step {step}");
            assert_eq!(moved.told(), still.told(), "{context}");
            let (row, field, value) = (rng.below(14), rng.below(4), rng.below(3) as i64);
            moved.set(row, field, value);
            still.set(row, field, value);
            assert_eq!(moved.told(), still.told(), "{context} edited");
            pins.push((moved.reader.pin().unwrap(), still.told()));
        }
        for (pin, then) in &pins {
            assert_eq!(&told(pin, &moved.rows), then, "an old pin, seed {seed}");
        }
        let then = still.told();
        worth_query_ops::OpsHome::new(&moved.home)
            .checkpoint()
            .unwrap();
        moved.place(&moved.rows, &mut rng, &SEEN);
        let World {
            disk,
            home,
            editor,
            reader,
            rows,
            ..
        } = moved;
        let who = reader.principal();
        drop((pins, editor, reader, home));
        let home = worth_query_open::HomeBuilder::<Twin>::new(RamMedia::new(&disk), config())
            .open()
            .unwrap()
            .0;
        let reader = home.session(who).unwrap();
        assert_eq!(
            told(&reader.pin().unwrap(), &rows),
            then,
            "reopened, seed {seed}"
        );
    }
}

/// Both sides move the same rows to different scopes; whichever side each
/// conflict keeps, the merged branch reads as if nothing had moved.
#[test]
fn a_merge_of_rows_both_sides_moved_holds_each_row_once_in_its_place() {
    for side in [Side::Target, Side::Source] {
        let (moved, still) = (world(), world());
        let fork = |world: &World| world.editor.branches().create("side").unwrap();
        let (fork, twin) = (fork(&moved), fork(&still));
        for (world, side) in [(&moved, fork), (&still, twin)] {
            world.set(13, 1, 5);
            world.editor.branches().switch(side).unwrap();
            world.set(12, 1, 6);
        }
        act(&moved.editor, |w| {
            moved
                .rows
                .iter()
                .try_for_each(|&row| w.move_scope(row, SEEN[2]))
        })
        .unwrap();
        for world in [&moved, &still] {
            world.editor.branches().switch(MAIN).unwrap();
        }
        act(&moved.editor, |w| {
            moved
                .rows
                .iter()
                .take(9)
                .try_for_each(|&row| w.move_scope(row, SEEN[1]))
        })
        .unwrap();
        let review = moved
            .editor
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        let mut resolutions = review.clone_merge().unwrap();
        assert_eq!(review.conflicts().len(), 9, "one placement each");
        for conflict in review.conflicts() {
            resolutions.resolve(conflict, side).unwrap();
        }
        (moved.editor.branches())
            .ref_transaction()
            .unwrap()
            .land(resolutions, None)
            .unwrap();
        (still.editor.branches())
            .merge_branch(twin, None, None)
            .unwrap();
        assert_eq!(moved.told(), still.told(), "{side:?}");
    }
}

/// Rows the reader cannot see move among scopes it cannot read: no read,
/// callback, evaluation or frame tells the two homes apart.
#[test]
fn rows_moved_among_hidden_scopes_wake_and_change_nothing() {
    let (moved, still) = (world(), world());
    assert!(moved
        .reader
        .pin()
        .unwrap()
        .query(InCodes { codes: vec![0] })
        .is_ok_and(|page| { matches!(page.plan(), QueryPlan::Ordered { .. }) }));
    let watch = |world: &World| {
        let calls = Arc::new(AtomicU64::new(0));
        let seen = calls.clone();
        let live = world
            .reader
            .live(FromCode { least: 1 }, Pace::immediate())
            .unwrap();
        live.on_dirty(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let mut held = Held::new(live);
        held.poll();
        (held, calls)
    };
    let (mut left, mut right) = (watch(&moved), watch(&still));
    let mut rng = Rng(77);
    for step in 0..40 {
        moved.place(&moved.hidden, &mut rng, &HIDDEN);
        let quiet = (left.0.poll(), left.1.load(Ordering::SeqCst));
        assert_eq!(
            quiet,
            (right.0.poll(), right.1.load(Ordering::SeqCst)),
            "step {step}"
        );
        assert_eq!(moved.told(), still.told());
        if step % 5 == 4 {
            let (row, field, value) = (rng.below(14), rng.below(4), rng.below(3) as i64);
            moved.set(row, field, value);
            still.set(row, field, value);
            assert_eq!(left.0.poll(), right.0.poll());
            assert_eq!(
                left.1.load(Ordering::SeqCst),
                right.1.load(Ordering::SeqCst)
            );
            assert_eq!(rows(left.0.rows()), rows(right.0.rows()));
            assert_eq!(
                format!("{:?}", left.0.stats()),
                format!("{:?}", right.0.stats())
            );
        }
    }
    assert!(
        left.1.load(Ordering::SeqCst) > 0,
        "visible edits did wake it"
    );
}
mod revert;
