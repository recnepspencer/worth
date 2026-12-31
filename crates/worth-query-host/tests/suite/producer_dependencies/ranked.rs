//! Each entry can carry a balance from an earlier entry without a prefix scan.
mod boundaries;
mod footprint;
use super::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity,
    WorthProducer,
};
use worth_query_host::{
    Acted, DerivedReport, Error, ExecutionRequestPolicy, Home, RamDisk, RamMedia, Run,
    SnapshotRead, Stamp,
};

#[derive(WorthEntity)]
#[worth(name = "ledger.account")]
pub struct Account {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.entry", disclosed_with = Account)]
pub struct Entry {
    pub account: EntityRef<Account>,
    pub position: u64,
    #[worth(weak_ref = "prior posting may be absent")]
    pub carry: Option<EntityRef<Entry>>,
    #[worth(sensitive)]
    pub amount: u64,
}

#[derive(WorthProducer)]
#[worth(name = "ledger.posted", subject = Entry, output = u64, rank = Entry::POSITION, owner = Entry::ACCOUNT, uses_earlier(Statement, Posted), reads(Entry::{AMOUNT, CARRY}), outgoing(Link), incoming(Link))]
pub struct Posted;

#[derive(WorthProducer)]
#[worth(name = "ledger.statement", subject = Entry, output = Vec<u64>, rank = Entry::POSITION, owner = Entry::ACCOUNT, uses(Posted), uses_earlier(Statement), reads(Entry::CARRY))]
pub struct Statement;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "ledger.link", from = Entry, to = Entry)]
pub struct Link;
#[derive(WorthAction)]
#[worth(name = "ledger.write", writes(Account, Entry, Link))]
pub struct Write {}

worth_program! {
    pub struct Ledger;
    name: "ledger.program",
    entities: [Account, Entry],
    actions: [Write],
    relations: [Link],
    producers: [Posted, Statement],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, workers: usize) -> Home<Ledger> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Home::<Ledger>::builder(RamMedia::new(disk), config().workers(policy))
        .footprint(Entry::ACCOUNT, |account: EntityRef<Account>| {
            worth_query_decl::Footprint::Keys(vec![account.id().slot()])
        })
        .produce::<Posted>(|r, id| {
            let mut amount = r.read_field(id, Entry::AMOUNT)?;
            if let Some(host) = r.read_field(id, Entry::CARRY)?
                && let Some(statement) = r.earlier().output::<Statement>(host)?
            {
                amount += statement.iter().sum::<u64>();
            }
            Ok(amount)
        })
        .produce::<Statement>(|r, id| {
            let mut entries = r.earlier().subjects()?;
            entries.push(id);
            entries
                .into_iter()
                .map(|entry| Ok(r.output::<Posted>(entry)?.expect("a settled entry")))
                .collect()
        })
        .open()
        .unwrap()
        .0
}

fn entry(account: EntityRef<Account>, position: u64, amount: u64) -> Entry {
    Entry {
        account,
        position,
        amount,
        carry: None,
    }
}

#[derive(Debug, PartialEq)]
struct Step {
    report: DerivedReport,
    statements: Vec<(Vec<u64>, Stamp)>,
}

fn edits(workers: usize) -> (Vec<Step>, Vec<u8>) {
    let disk = RamDisk::new();
    let home = open(&disk, workers);
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let mut steps = Vec::new();
    let mut record = |receipt: worth_query_host::Committed, ids: &[EntityRef<Entry>]| {
        let pin = session.pin().unwrap();
        let statements = ids
            .iter()
            .map(|&id| {
                (
                    pin.output::<Statement>(id).unwrap().unwrap(),
                    pin.stamp(id).unwrap().unwrap(),
                )
            })
            .collect();
        let report = receipt.derived();
        assert_eq!(report.max_in_flight, 1);
        steps.push(Step { report, statements });
        home.checkpoint().unwrap();
    };
    let ((account, first, last), receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            let account = d.insert(Account { number: 1 })?;
            let last = d.insert(entry(account, 40, 4))?;
            let first = d.insert(entry(account, 20, 2))?;
            d.set(last, Entry::CARRY, Some(first))?;
            Ok((account, first, last))
        })
        .and_then(Acted::executed)
        .unwrap();
    record(receipt, &[first, last]);

    let (middle, receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.insert(entry(account, 30, 3))
        })
        .and_then(Acted::executed)
        .unwrap();
    record(receipt, &[first, middle, last]);
    let (_, receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(middle, Entry::POSITION, 10)
        })
        .and_then(Acted::executed)
        .unwrap();
    record(receipt, &[middle, first, last]);
    let (_, receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| d.delete(middle))
        .and_then(Acted::executed)
        .unwrap();
    record(receipt, &[first, last]);
    // These include the settled parts tree, whose encoded reads carry
    // point stamps, range counts and maxima, and upstream change stamps.
    (steps, disk.contents("pages/slots.dat").unwrap())
}

#[test]
fn hosted_balances_and_persisted_read_stamps_agree_across_worker_counts() {
    let (steps, pages) = edits(1);
    let (parallel, other_pages) = edits(8);
    assert_eq!(steps, parallel);
    assert!(!pages.is_empty() && pages == other_pages);
    let actual: Vec<_> = steps
        .iter()
        .map(|step| {
            step.statements
                .iter()
                .map(|(entries, _)| entries.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        actual,
        [
            vec![vec![2], vec![2, 6]],
            vec![vec![2], vec![2, 3], vec![2, 3, 6]],
            vec![vec![3], vec![3, 2], vec![3, 2, 9]],
            vec![vec![2], vec![2, 6]],
        ]
    );
    assert_eq!(steps[1].report.evaluated, 4);
}

#[test]
fn an_insert_into_an_empty_prefix_wakes_its_reader_after_reopen() {
    fill_gap(false);
}

#[test]
fn a_move_into_an_empty_prefix_wakes_its_reader_after_reopen() {
    fill_gap(true);
}

fn fill_gap(move_existing: bool) {
    let disk = RamDisk::new();
    let home = open(&disk, 1);
    let who = principal(&home, "writer", EDITOR);
    let ((account, first), _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(who, Write {}), |d, _| {
            let account = d.insert(Account { number: 1 })?;
            Ok((account, d.insert(entry(account, 20, 2))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, 8);
    let session = home.session(who).unwrap();
    let (later, receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.insert(entry(account, u64::MAX, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    // One posting, two stages. The earlier entry stayed settled.
    assert_eq!(receipt.derived().evaluated, 3);
    let (_, receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            if move_existing {
                d.set(later, Entry::POSITION, 0)
            } else {
                d.insert(entry(account, 0, 1)).map(drop)
            }
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(pin.output::<Statement>(first).unwrap(), Some(vec![1, 2]));
    assert_eq!(
        receipt.derived().evaluated,
        if move_existing { 4 } else { 5 }
    );
}

#[test]
fn ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic() {
    let home = open(&RamDisk::new(), 8);
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let ((a, b), _) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            let account = d.insert(Account { number: 1 })?;
            Ok((
                d.insert(entry(account, 1, 1))?,
                d.insert(entry(account, 2, 2))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let tied = session.act(Run::fresh(who, Write {}), |d, _| {
        d.set(b, Entry::POSITION, 1)
    });
    assert!(matches!(
        tied,
        Err(Error::Invariant {
            rule: "distinct_subject_ranks",
            ..
        })
    ));
    for target in [a, b] {
        let forward = session.act(Run::fresh(who, Write {}), |d, _| {
            d.set(a, Entry::CARRY, Some(target))
        });
        assert!(
            matches!(
                forward,
                Err(Error::ProducerDefect {
                    defect: worth_query_host::ProducerDefect::OutOfOrder,
                    ..
                })
            ),
            "{forward:?}"
        );
    }
    let cycle = session.act(Run::fresh(who, Write {}), |d, _| {
        d.set(a, Entry::CARRY, Some(b))?;
        d.set(b, Entry::CARRY, Some(a))
    });
    assert!(matches!(
        cycle,
        Err(Error::ProducerDefect {
            defect: worth_query_host::ProducerDefect::OutOfOrder,
            ..
        })
    ));
    session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(a, Entry::POSITION, 2)?;
            d.set(b, Entry::POSITION, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(a, Entry::CARRY, Some(b))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reversed = session.act(Run::fresh(who, Write {}), |d, _| {
        d.set(b, Entry::POSITION, 3)
    });
    assert!(matches!(
        reversed,
        Err(Error::ProducerDefect {
            defect: worth_query_host::ProducerDefect::OutOfOrder,
            ..
        })
    ));
    assert_eq!(
        session.pin().unwrap().output::<Statement>(a).unwrap(),
        Some(vec![2, 3])
    );
}

#[test]
fn other_owners_have_independent_ranks_and_hidden_balances_read_as_absent() {
    let home = open(&RamDisk::new(), 8);
    let who = principal(&home, "writer", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let session = home.session(who).unwrap();
    let ((local, hidden), _) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            let a = d.insert(Account { number: 1 })?;
            let b = d.insert(Account { number: 2 })?;
            let local = d.insert(entry(a, 2, 9))?;
            let hidden = d.insert(entry(b, 1, 7))?;
            d.insert(entry(b, 2, 5))?;
            d.set(local, Entry::CARRY, Some(hidden))?;
            Ok((local, hidden))
        })
        .and_then(Acted::executed)
        .unwrap();
    let shown = || session.pin().unwrap().output::<Statement>(local).unwrap();
    assert_eq!(shown(), Some(vec![9]));
    let (_, receipt) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(hidden, Entry::AMOUNT, 100)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 3);
    session
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(local, Entry::CARRY, None)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(shown(), Some(vec![9]));
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert!(matches!(
        pin.output::<Statement>(local),
        Err(Error::Withheld { .. })
    ));
}

mod peer_reads;
