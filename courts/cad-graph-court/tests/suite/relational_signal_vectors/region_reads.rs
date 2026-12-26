//! The vectors of `RegionCrossing.lean` replayed against a home. A reader of
//! one owner's rows is a producer, and its runs are counted. A reader of the
//! whole index is a transaction whose probe another commit may cross before
//! it publishes: it is refused whenever the model runs it again. It is
//! shown a tie at the nearest key whole, so a new tie is refused too.

use std::collections::BTreeMap;

use cad_graph_court::{clock, config, reader, READER, SCOPE};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy, Work,
};
use worth_home::{ForkNote, Home};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{ConflictReason, DurabilityPolicy, Error, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::{vector, Field};
use world::{
    mask, owner, queries, row, schema, Query, Runs, FOUND, KEY, READS, ROWS_IN, ROW_OWNER,
    WATCHES_IN,
};

mod world;

const MODEL: &str =
    include_str!("../../../../../proofs/lean/composition/relational_signal/RegionCrossing.lean");

struct Court {
    disk: RamDisk,
    runs: Runs,
    home: Home,
    queries: Vec<Query>,
    /// The producers standing for readers of one owner, by reader number.
    watches: BTreeMap<u64, EntityId>,
}

fn open(disk: &RamDisk, runs: &Runs) -> Home {
    let media = RamMedia::new(disk);
    let opened = Home::open(media, schema(runs), config(&clock()));
    opened.expect("the region home opens").0
}

/// One row's new owner and key; owner zero deletes it.
fn put(tx: &mut Tx, write: &[u64]) -> Result<(), Error> {
    let &[id, to, key] = write else {
        panic!("a write names a row, an owner and a key");
    };
    let id = row(id);
    if to == 0 {
        return tx.delete(id).map(drop);
    }
    // Another owner's rows lie in another cluster, so a row that changes
    // owner leaves its place and takes the new one in the same commit.
    let named = Some(vec![Value::Entity(owner(to))]);
    let stays = tx.exists(id)? && tx.get(id, ROW_OWNER)? == named;
    if !stays {
        if tx.exists(id)? {
            tx.delete(id)?;
        }
        tx.insert(id, to, SCOPE)?;
        tx.relate(ROWS_IN.via, id, owner(to))?;
    }
    tx.put(id, ROW_OWNER, vec![Value::Entity(owner(to))])?;
    tx.put(id, KEY, vec![Value::Int(key as i64)])
}

fn work() -> Work {
    issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    )
}

/// Lets `READER` commit to `branch`.
fn admit(tx: &mut Tx, branch: BranchId) -> Result<(), Error> {
    tx.grant(&Grant::allow(
        EntityId::new(TableId::new(43), branch.get(), 0),
        READER,
        Rights::of(&[Ability::Enter, Ability::Commit]),
        GrantTarget::Branch(branch),
    ))
}

/// The rows `query` finds in the index a transaction opened on. A
/// transaction is shown every row at the nearest key, not only the first.
fn found(tx: &mut Tx, query: &Query) -> Result<Vec<EntityId>, Error> {
    let lane = (query.lane != 0).then(|| owner(query.lane));
    let (aspect, asked) = query.probe();
    let mut found = Vec::new();
    tx.edit_fields(
        &work(),
        &[()],
        |_, mut view, ()| view.probe(aspect, asked.clone(), lane),
        |_, hits| {
            found = hits;
            Ok::<_, Error>(())
        },
    )?;
    found.sort_unstable();
    Ok(found)
}

/// What the model says `query` answers.
fn probe(tx: &mut Tx, query: &Query) -> Result<u64, Error> {
    let mut found = found(tx, query)?;
    if query.first {
        found.truncate(1);
    }
    Ok(mask(&found))
}

impl Court {
    fn new() -> Self {
        let (disk, runs) = (RamDisk::new(), Runs::default());
        let home = open(&disk, &runs);
        let queries = queries();
        let (watches, _) = home
            .act(MAIN, |tx| {
                reader(tx)?;
                admit(tx, MAIN)?;
                tx.insert(owner(1), 1, SCOPE)?;
                tx.insert(owner(2), 2, SCOPE)?;
                let mut watches = BTreeMap::new();
                for (at, query) in (0..).zip(&queries).filter(|(_, query)| query.lane != 0) {
                    let watch = WATCHES_IN.create(tx, query.lane, SCOPE)?;
                    tx.put(watch, READS, vec![Value::UInt(at)])?;
                    watches.insert(at, watch);
                }
                Ok(watches)
            })
            .unwrap();
        Self {
            disk,
            runs,
            home,
            queries,
            watches,
        }
    }

    fn reopen(self) -> Self {
        self.home.checkpoint().unwrap();
        self.disk.crash();
        drop(self.home);
        // The counter outlives the home: a run on opening shows in it.
        let home = open(&self.disk, &self.runs);
        Self { home, ..self }
    }

    fn ran(&self) -> Vec<u64> {
        let mut ran = std::mem::take(&mut *self.runs.lock().unwrap());
        ran.sort_unstable();
        ran
    }

    fn begin(&self, branch: BranchId) -> Tx {
        self.home.begin(branch, Some(READER.into())).unwrap()
    }

    /// Each reader's answer. A producer's is its settled output.
    fn answers(&self) -> Vec<u64> {
        let view = self.home.view(MAIN, READER, None).unwrap();
        let answer = |(at, query): (u64, &Query)| match self.watches.get(&at) {
            None => probe(&mut self.begin(MAIN), query).unwrap(),
            Some(watch) => {
                let settled = view.get(*watch, FOUND).unwrap().unwrap();
                match settled.fields()[0].value() {
                    Some(Value::UInt(mask)) => *mask,
                    other => panic!("a watch answers a mask, not {other:?}"),
                }
            }
        };
        (0..).zip(&self.queries).map(answer).collect()
    }

    /// Whether the transaction that probed first still publishes.
    fn publishes(&self, tx: Tx) -> bool {
        match self.home.commit(tx).into_result() {
            Ok(_) => true,
            Err(Error::Conflict(ConflictReason::ReadSetChanged)) => false,
            Err(error) => panic!("only a crossed region refuses: {error:?}"),
        }
    }
}

#[test]
fn settle_vector_replays_through_producers_transactions_and_reopened_homes() {
    let mut court = Court::new();
    assert_eq!(court.ran(), [0, 1, 3]);
    let steps = vector(MODEL, "settleVector");
    assert_eq!(steps.len(), 16, "the model's steps were not all parsed");
    for (at, step) in steps.iter().enumerate() {
        let write: Vec<u64> = step[..3].iter().map(Field::number).collect();
        let mut woken = Vec::new();
        if write[0] == 0 {
            court = court.reopen();
        } else {
            let whole = (0..).zip(&court.queries).filter(|(_, q)| q.lane == 0);
            let waiting: Vec<_> = whole
                .map(|(at, query)| {
                    let mut tx = court.begin(MAIN);
                    let before = found(&mut tx, query).unwrap();
                    (at, query, tx, before)
                })
                .collect();
            court.home.act(MAIN, |tx| put(tx, &write)).unwrap();
            for (number, query, tx, before) in waiting {
                let after = found(&mut court.begin(MAIN), query).unwrap();
                let moved = before != after;
                // The fence may refuse a candidate that only moved.
                assert!(!court.publishes(tx) || !moved, "step {at}: {number}");
                let tied = query.first && before.first() == after.first();
                if moved && !tied {
                    woken.push(number);
                }
            }
        }
        woken.extend(court.ran());
        woken.sort_unstable();
        assert_eq!(woken, step[3].numbers(), "step {at}: {step:?}");
        assert_eq!(court.answers(), step[4].numbers(), "step {at}: {step:?}");
    }
}

/// A home where the model's `based` stands, and a transaction that probed
/// for the first reader and found nothing.
fn proposed(branches: usize) -> (Court, Vec<BranchId>, Tx) {
    let court = Court::new();
    court.home.act(MAIN, |tx| put(tx, &[1, 2, 10])).unwrap();
    let durable = DurabilityPolicy::PowerLossDurable;
    let forks = (0..branches)
        .map(|_| court.home.fork(MAIN, durable, ForkNote::None).unwrap())
        .collect::<Vec<_>>();
    for fork in &forks {
        court.home.act(MAIN, |tx| admit(tx, *fork)).unwrap();
    }
    let mut tx = court.begin(forks.first().copied().unwrap_or(MAIN));
    assert_eq!(probe(&mut tx, &court.queries[0]).unwrap(), 0);
    (court, forks, tx)
}

/// Commits each write to `branch`. A row of zero stands for evidence a graph
/// lost, which a home cannot show: publication asks the head again.
fn outside(court: &Court, branch: BranchId, writes: &Field) {
    for write in writes.tuples().iter().filter(|write| write[0] != 0) {
        court.home.act(branch, |tx| put(tx, write)).unwrap();
    }
}

#[test]
fn proposal_vector_replays_as_transactions_other_commits_overtake() {
    let offers = vector(MODEL, "proposalVector");
    assert_eq!(offers.len(), 8, "the model's offers were not all parsed");
    for offer in offers {
        let (court, _, tx) = proposed(0);
        outside(&court, MAIN, &offer[0]);
        // Publication compares answers on both heads, so only what the
        // commits moved together is refused.
        let net = offer[2].flag();
        assert_eq!(court.publishes(tx), !net, "{offer:?}");
        let again = probe(&mut court.begin(MAIN), &court.queries[0]).unwrap();
        assert_eq!(again, offer[3].number(), "{offer:?}");
        assert_eq!(court.answers()[0], offer[3].number(), "{offer:?}");
    }
}

#[test]
fn twin_vector_replays_on_two_branches_that_moved_alike() {
    let twins = vector(MODEL, "twinVector");
    assert_eq!(twins.len(), 3, "the model's twins were not all parsed");
    for twin in twins {
        let (court, forks, tx) = proposed(2);
        outside(&court, forks[0], &twin[0]);
        outside(&court, forks[1], &twin[1]);
        // The answer stands on the branch it was computed on, whatever its
        // twin did. On the other branch it is computed again.
        let returned = twin[2].flag();
        assert!(court.publishes(tx), "{twin:?}");
        let at = forks[usize::from(!returned)];
        let answer = probe(&mut court.begin(at), &court.queries[0]).unwrap();
        assert_eq!(answer, twin[4].number(), "{twin:?}");
    }
}
