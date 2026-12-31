//! What a writer is told of its own commit is the same whether or not a
//! supplier's block it cannot see stands within reach of its own: how often
//! its write ran, and what settling it took.
use super::*;
use worth_query_host::DerivedReport;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

/// Where the supplier's block stands, and when it got there.
#[derive(Clone, Copy, Debug)]
struct Supplied {
    overlaps: bool,
    /// While the write runs, or before it began.
    meanwhile: bool,
    /// The supplier also changes the row the write reads.
    reads_moved: bool,
}

/// What the writer is told, and what only an operator or the author sees.
#[derive(Debug)]
struct Landed {
    runs: u32,
    attempts: u8,
    derived: DerivedReport,
    executions: u64,
    pairs: usize,
    /// Whether the writer's block is the left end where the two pair.
    left: bool,
}

/// The writer raises the load of its one block, the supplier's block being
/// `supplied`. Vary prior births in the writer's own scope to exercise
/// both endpoint orders. Other scopes cannot change the writer's ID.
fn landed(supplied: Supplied, (earlier, cold, keyed): (usize, bool, bool)) -> Landed {
    let disk = RamDisk::new();
    let mut shop = Shop::on(&disk);
    for at in 0..earlier {
        shop.insert(&[(OWNERS[0], cube([900.0 + 9.0 * at as f64; 3], 1.0))]);
    }
    let mine = shop.insert(&[(OWNERS[0], cube([0.0; 3], 1.0))])[0];
    let apart = if supplied.overlaps { 0.0 } else { 50.0 };
    let supply = |shop: &Shop| {
        if supplied.reads_moved {
            edit(&shop.author, |d| d.set(mine, Block::LOAD, 5));
        }
        shop.insert(&[(DENIED, cube([apart; 3], 1.0))])[0]
    };
    let mut hidden = (!supplied.meanwhile).then(|| supply(&shop));
    if cold {
        let Shop { home, author, .. } = shop;
        drop(author);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        home.close().unwrap();
        drop(home);
        shop = Shop::on(&disk);
    }
    let writer = shop.reader("writer", OWNER, &OWNERS[..1]);
    let who = writer.principal();
    let on_main = GrantTarget::Branch(MAIN);
    grant(&shop.home, ("writer on main", who), OWNER, on_main);
    let before = worth_query_ops::OpsHome::new(&shop.home)
        .diagnostics()
        .pair_stats::<FindNear>();
    let mut settled = before;
    let mut runs = 0;
    let run = match keyed {
        true => Some(worth_query_host::RunKey::unbounded([7; 32]).with_request([1; 32])),
        false => None,
    };
    let acted = writer.act(
        {
            let request = Run::fresh(who, Edit {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |d, _| {
            runs += 1;
            if hidden.is_none() {
                hidden = Some(supply(&shop));
                settled = worth_query_ops::OpsHome::new(&shop.home)
                    .diagnostics()
                    .pair_stats::<FindNear>();
            }
            let load = d.get_row(mine)?.unwrap().load;
            d.set(mine, Block::LOAD, load + 1)
        },
    );
    let ((), committed) = acted.and_then(Acted::executed).unwrap();
    let now = worth_query_ops::OpsHome::new(&shop.home)
        .diagnostics()
        .pair_stats::<FindNear>();
    let hidden = hidden.unwrap();
    let pairs = all_near(&shop.author, &[mine, hidden]);
    let row = shop.author.pin().unwrap().view(mine).unwrap();
    let load = if supplied.reads_moved { 6 } else { 2 };
    assert_eq!((row.load, row.thrust), (load, 10 * load));
    let (rows, _) = near(&shop.author.pin().unwrap(), mine);
    assert!(rows.values().all(|(_, shown, _)| *shown == load + 1));
    Landed {
        runs,
        attempts: committed.attempts(),
        derived: committed.derived(),
        executions: now.executions - settled.executions,
        pairs: pairs.len(),
        left: mine.id() < hidden.id(),
    }
}

/// The supplier's block within reach, and out of it.
fn twins(meanwhile: bool, how: (usize, bool, bool)) -> [Landed; 2] {
    [true, false].map(|overlaps| {
        let supplied = Supplied {
            overlaps,
            meanwhile,
            reads_moved: false,
        };
        landed(supplied, how)
    })
}

fn told(landed: &Landed) -> (u32, u8, DerivedReport) {
    (landed.runs, landed.attempts, landed.derived)
}

#[test]
fn a_hidden_block_landing_within_reach_runs_no_write_again_and_is_paired() {
    for keyed in [false, true] {
        let mut ends = BTreeSet::new();
        for earlier in 0..6 {
            let [near, far] = twins(true, (earlier, false, keyed));
            assert_eq!(told(&near), told(&far));
            assert_eq!((near.runs, near.attempts), (1, 1));
            assert_eq!((near.pairs, far.pairs), (1, 0));
            ends.insert(near.left);
        }
        assert_eq!(ends.len(), 2, "either block can be the left end");
    }
}

#[test]
fn a_receipt_counts_no_pair_with_a_hidden_block() {
    for cold in [false, true] {
        let mut ends = BTreeSet::new();
        for earlier in 0..6 {
            let [near, far] = twins(false, (earlier, cold, false));
            assert_eq!(told(&near), told(&far), "cold: {cold}");
            assert_eq!((near.attempts, near.derived.evaluated), (1, 1));
            assert_eq!(near.derived.loaded_targets, 1);
            assert_eq!((near.executions, far.executions), (1, 0));
            assert_eq!((near.pairs, far.pairs), (1, 0));
            ends.insert(near.left);
        }
        assert_eq!(ends.len(), 2, "either block can be the left end");
    }
}

/// Replays the Lean vector: whether the supplier's block is within reach,
/// lands while the write runs, and comes with a change to what it reads.
#[test]
fn every_receipt_says_exactly_what_lean_says() {
    use crate::suite::lean_vectors::{definition, numbers};
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/witnessed_settlement/SettledPairs.lean"
    );
    let commits = numbers(definition(lean, "commitVector"));
    let receipts = numbers(definition(lean, "receiptVector"));
    assert_eq!((commits.len(), receipts.len()), (18, 18));
    for (commit, receipt) in commits.chunks(3).zip(receipts.chunks(3)) {
        let supplied = Supplied {
            overlaps: commit[0] == 1,
            meanwhile: commit[1] == 1,
            reads_moved: commit[2] == 1,
        };
        let landed = landed(supplied, (0, false, false));
        assert_eq!(u32::from(landed.attempts), landed.runs);
        let told = [
            u64::from(landed.attempts),
            landed.derived.evaluated,
            landed.pairs as u64,
        ];
        assert_eq!(told, receipt, "{supplied:?}");
    }
}
