//! The governance program certified: an administrator inserts, edits and
//! deletes open items on the main line, inserts them on a feature branch
//! whose edits it undoes and redoes and which it merges back, steps the
//! clock through every pace's window, and denies the reader the open rows
//! or their sensitive cost and lifts the denial again; the hidden twin
//! also has a keeper write sealed items the reader holds no right on. The
//! reader keeps the items live, their amounts folded and grouped by cost,
//! and pages them three at a time, the pages walked by cursor being
//! exactly the items in order; it reads each item, a memo over them and
//! its previews of merging the feature and a review branch the keeper
//! also writes sealed items on. The home refuses the reader's writes and
//! merges, the administrator's debits past their ceiling and its edits of
//! deleted items.

use worth_query_ops::OpsConflictReviewExt;
mod chains;
mod world;

use crate::suite::{governed_home::Tally as ItemTally, one_job};
use std::cell::RefCell;
use std::time::Duration;

use dst_court::{Matrix, Rng};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::EntityRef;
use worth_query_host::{Home, Session, SnapshotRead};

use super::super::governed_home::{
    Chain, Chains, DeleteItem, ExceedDebitCeiling, Gov, InsertItem, Item, ItemPages, Items, Seen,
    SetItemAmount,
};
use super::super::matrix_run::run_matrix;
use super::{certify, e, told, Certifiable, Judge, Lens, Tally};
use world::{code, write, World};

pub const MATRIX: Matrix = Matrix::new("certified_governed", 8, 60);

/// Every workload step and refusal class the matrix must take.
const STEPS: [&str; 14] = [
    "insert",
    "set",
    "delete",
    "clock",
    "deny",
    "lift",
    "feature",
    "merge",
    "undo",
    "redo",
    "review",
    "reader write",
    "ceiling",
    "reader merge",
];

#[test]
fn the_governance_program_certifies() {
    let tally = RefCell::new(Tally::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        certify::<Governed>(seed, steps, trace, &mut tally.borrow_mut());
    });
    tally
        .into_inner()
        .floors(&[&STEPS[..], &["edit gone"]].concat());
}

struct Governed {
    world: World,
    /// The open items on the main line, in the order they were inserted.
    items: Vec<EntityRef<Item>>,
    /// The open items inserted on the feature since its last merge.
    pending: Vec<EntityRef<Item>>,
    /// The open items deleted from the main line.
    gone: Vec<EntityRef<Item>>,
    sealed: Vec<EntityRef<Item>>,
    /// Counts the amounts drawn, so no two open items tie on their amount,
    /// and the page orders no rows by the ids each twin minted.
    drawn: i64,
}

impl Governed {
    fn merge(&mut self) -> String {
        let feature = self.world.ids.feature;
        let branches = self.world.admin().branches();
        let merged =
            (branches.review(worth_query_host::ReviewTarget::Merge(feature))).and_then(|review| {
                let idle = review.up_to_date();
                let digest = review.digest()?;
                (branches.merge_branch(feature, Some(digest), None)).map(|_| idle)
            });
        match merged {
            // Nothing to merge: a merge that lands no change.
            Ok(true) => "merge idle".to_owned(),
            Ok(false) => {
                // An insert the feature undid did not land.
                let pin = self.world.admin().pin().expect("pins");
                let (landed, undone): (Vec<_>, Vec<_>) = (self.pending.iter())
                    .partition(|item| pin.exists(**item).expect("an existence read"));
                self.items.extend(landed);
                self.pending = undone;
                "merge".to_owned()
            }
            Err(refused) => format!("merge refused {}", refused.spec().code),
        }
    }

    /// The keeper's write of a sealed item the reader holds no right on:
    /// on the main line, or on the review branch.
    fn hidden(&mut self, (secret, touched, cost): (i64, u64, i64)) {
        let lands = "the keeper's write lands";
        if touched % 3 == 2 {
            let review = self.world.review(true);
            write(
                review,
                InsertItem {
                    scope: 2,
                    amount: secret,
                    cost,
                },
            )
            .expect(lands);
            return;
        }
        let keeper = self.world.keeper();
        match (touched % 2, self.sealed.len()) {
            (0, _) | (_, 0) => {
                let sealed = write(
                    keeper,
                    InsertItem {
                        scope: 2,
                        amount: secret,
                        cost,
                    },
                );
                self.sealed.push(sealed.expect(lands));
            }
            (_, held) => {
                let sealed = self.sealed[(touched as usize / 2) % held];
                write(
                    keeper,
                    SetItemAmount {
                        item: sealed,
                        amount: secret,
                    },
                )
                .expect(lands);
            }
        }
    }
}

impl Certifiable for Governed {
    type Program = Gov;

    fn create() -> Self {
        Self {
            world: World::create(),
            items: Vec::new(),
            pending: Vec::new(),
            gone: Vec::new(),
            sealed: Vec::new(),
            drawn: 0,
        }
    }

    fn home(&self) -> &Home<Gov> {
        self.world.home()
    }

    fn reader(&self) -> &Session<Gov> {
        self.world.reader()
    }

    fn lenses(reader: &Session<Gov>) -> Result<Vec<Box<dyn Judge<Gov>>>, String> {
        let (amount, cost) = (Item::AMOUNT.unplaced(), Item::COST.unplaced());
        let items = Lens::open(reader, || Items, Some(amount))?.grouped(reader, (cost, amount))?;
        Ok(vec![
            Box::new(items),
            Box::new(
                Lens::open(reader, || Chains, Some(Chain::MIDDLE.unplaced()))?
                    .named_chain(Chain::INPUT.unplaced(), Chain::OUTPUT.unplaced()),
            ),
            Box::new(Lens::open(reader, || ItemPages, None)?),
        ])
    }

    fn step(&mut self, rng: &mut Rng, hidden: bool) -> String {
        self.drawn += 1;
        let amount = rng.range(0, 50) as i64 * 1_000 + self.drawn;
        let cost = rng.range(1, 9) as i64;
        // Drawn alike in both twins, written only in the hidden one.
        let secret = (rng.range(0, 50) as i64, rng.next_u64(), cost);
        let admin = self.world.admin();
        let said = match rng.weighted(&[4, 4, 1, 3, 1, 2, 1, 1, 1, 1]) {
            0 => {
                let item = write(
                    admin,
                    InsertItem {
                        scope: 0,
                        amount,
                        cost,
                    },
                );
                self.items
                    .push(item.expect("the administrator's insert lands"));
                format!("insert {amount}")
            }
            1 if !self.items.is_empty() => {
                let item = self.items[rng.index(self.items.len())];
                write(admin, SetItemAmount { item, amount }).expect("the edit lands");
                format!("set {amount}")
            }
            2 if !self.items.is_empty() => {
                let item = self.items.remove(rng.index(self.items.len()));
                write(admin, DeleteItem { item }).expect("the delete lands");
                self.gone.push(item);
                "delete".to_owned()
            }
            3 => {
                let micros = rng.range(100_000, 3_000_000);
                self.world.clock.forward(Duration::from_micros(micros));
                format!("clock +{micros}us")
            }
            4 => self.world.toggle_denial(),
            5 => {
                let item = write(
                    self.world.feature(),
                    InsertItem {
                        scope: 0,
                        amount,
                        cost,
                    },
                );
                self.pending.push(item.expect("the feature insert lands"));
                format!("feature insert {amount}")
            }
            6 => self.merge(),
            7 => {
                let undone = self.world.feature().history().undo(
                    &self
                        .world
                        .feature()
                        .branch_head()
                        .expect("observe history head"),
                );
                format!("undo {:?}", undone.map(|_| ()).map_err(|e| e.spec().code))
            }
            8 => {
                let redone = self.world.feature().history().redo(
                    &self
                        .world
                        .feature()
                        .branch_head()
                        .expect("observe history head"),
                );
                format!("redo {:?}", redone.map(|_| ()).map_err(|e| e.spec().code))
            }
            9 => {
                write(
                    self.world.review(false),
                    InsertItem {
                        scope: 0,
                        amount,
                        cost,
                    },
                )
                .expect("the review insert lands");
                format!("review insert {amount}")
            }
            _ => "idle".to_owned(),
        };
        if hidden {
            if self.drawn == 1 {
                chains::merge_hidden(self.world.admin(), self.world.ids.chain);
            }
            self.hidden(secret);
        }
        said
    }

    fn refuse(&mut self, rng: &mut Rng) -> Result<String, String> {
        let (amount, gone) = (rng.range(0, 50) as i64, rng.next_u64());
        let (admin, reader) = (self.world.admin(), self.world.reader());
        let account = self.world.ids.account;
        match rng.weighted(&[2, 2, 1, 1]) {
            1 => code("ceiling", write(admin, ExceedDebitCeiling { account })),
            2 if !self.gone.is_empty() => {
                let item = self.gone[gone as usize % self.gone.len()];
                code("edit gone", write(admin, SetItemAmount { item, amount }))
            }
            3 => {
                let feature = self.world.ids.feature;
                let merged = (reader.branches())
                    .merge_branch(feature, None, None)
                    .map_err(|refused| refused.spec().code);
                code("reader merge", merged)
            }
            _ => code(
                "reader write",
                write(
                    reader,
                    InsertItem {
                        scope: 0,
                        amount,
                        cost: 1,
                    },
                ),
            ),
        }
    }

    fn reopen(&mut self) {
        self.world.reopen();
    }

    fn observe(&self) -> Result<String, String> {
        let pin = self.world.reader().pin().map_err(e)?;
        let page: Vec<_> = (pin.query(Items).map_err(e)?.rows().iter())
            .map(|row| {
                let amount = row.value(Item::AMOUNT).ok().and_then(Disclosed::present);
                let cost = row
                    .value(Item::COST)
                    .map(Disclosed::present)
                    .map_err(|e| e.spec().code);
                (amount, cost)
            })
            .collect();
        let known = self.items.iter().chain(&self.gone).copied().collect();
        let reads = (self.items.iter().chain(&self.gone))
            .map(|item| {
                let exists = pin.exists(*item).map_err(e)?;
                let row = pin.view(*item).map(|row| row.amount);
                Ok(format!("{exists} {:?}", row.map_err(|e| e.spec().code)))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let memo =
            one_job::ask::<_, Seen>(&pin, &ItemTally::Amounts(known)).map_err(|e| e.spec().code);
        let ids = self.world.ids;
        let previews =
            [ids.feature, ids.review].map(|source| world::preview(self.world.reader(), source));
        let pages = told::walk(&pin, || ItemPages)?;
        let whole: Vec<_> = (pin.query(Items).map_err(e)?.rows().iter())
            .map(told::fields)
            .collect();
        if pages.concat() != whole || pages.iter().skip(1).any(Vec::is_empty) {
            return Err(format!(
                "paging: the pages {pages:?} walk the items {whole:?}"
            ));
        }
        Ok(format!(
            "page {page:?} reads {reads:?} memo {memo:?} previews {previews:?}"
        ))
    }
}
