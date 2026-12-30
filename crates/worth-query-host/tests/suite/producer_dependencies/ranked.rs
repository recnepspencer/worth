//! Each entry can carry a balance from an earlier entry without a prefix scan.
mod boundaries;
mod footprint;
use super::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{
    Acted, DerivedReport, Error, ExecutionRequestPolicy, Home, RamDisk, RamMedia, Run, Stamp,
    Unproduced,
};

#[derive(WorthSchema)]
#[worth(entity = "ledger.account")]
pub struct Account {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "ledger.entry", disclosed_with = Account)]
pub struct Entry {
    pub account: EntityRef<Account>,
    pub position: u64,
    #[worth(weak_ref = "prior posting may be absent")]
    pub carry: Option<EntityRef<Entry>>,
    #[worth(sensitive)]
    pub amount: u64,
}

#[derive(WorthProducer)]
#[worth(producer = "ledger.posted", subject = Entry, output = u64, rank = Entry::POSITION, owner = Entry::ACCOUNT, uses_earlier(Statement, Posted), reads(Entry::{AMOUNT, CARRY}), outgoing(Link), incoming(Link))]
pub struct Posted;

#[derive(WorthProducer)]
#[worth(producer = "ledger.statement", subject = Entry, output = Vec<u64>, rank = Entry::POSITION, owner = Entry::ACCOUNT, uses(Posted), uses_earlier(Statement), reads(Entry::CARRY))]
pub struct Statement;

#[derive(WorthSchema)]
#[worth(relation = "ledger.link", from = Entry, to = Entry)]
pub struct Link;
#[derive(WorthAction)]
#[worth(action = "ledger.write", writes(Account, Entry, Link))]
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
        .produce::<Posted, Entry>(|r, id| {
            let mut amount = r.field(id, Entry::AMOUNT)?;
            if let Some(host) = r.field(id, Entry::CARRY)?
                && let Some(statement) = r.produced::<Statement, _>(host)?
            {
                amount += statement.iter().sum::<u64>();
            }
            Ok(amount)
        })
        .produce::<Statement, Entry>(|r, id| {
            let mut entries = r.earlier::<Entry>()?;
            entries.push(id);
            entries
                .into_iter()
                .map(|entry| {
                    r.produced::<Posted, _>(entry)?
                        .ok_or_else(|| Unproduced::refused("missing entry"))
                })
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
                    pin.produced::<Statement, _>(id).unwrap().unwrap(),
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
        .act::<Write, _>(Run::Fresh, who, None, |d| {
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
        .act::<Write, _>(Run::Fresh, who, None, |d| d.insert(entry(account, 30, 3)))
        .and_then(Acted::executed)
        .unwrap();
    record(receipt, &[first, middle, last]);
    let (_, receipt) = session
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.set(middle, Entry::POSITION, 10)
        })
        .and_then(Acted::executed)
        .unwrap();
    record(receipt, &[middle, first, last]);
    let (_, receipt) = session
        .act::<Write, _>(Run::Fresh, who, None, |d| d.delete(middle))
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
        .act::<Write, _>(Run::Fresh, who, None, |d| {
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
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.insert(entry(account, u64::MAX, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    // One posting, two stages. The earlier entry stayed settled.
    assert_eq!(receipt.derived().evaluated, 3);
    let (_, receipt) = session
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            if move_existing {
                d.set(later, Entry::POSITION, 0)
            } else {
                d.insert(entry(account, 0, 1)).map(drop)
            }
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(
        pin.produced::<Statement, _>(first).unwrap(),
        Some(vec![1, 2])
    );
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
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            Ok((
                d.insert(entry(account, 1, 1))?,
                d.insert(entry(account, 2, 2))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let tied = session.act::<Write, _>(Run::Fresh, who, None, |d| d.set(b, Entry::POSITION, 1));
    assert!(matches!(
        tied,
        Err(Error::Invariant {
            rule: "distinct_subject_ranks",
            ..
        })
    ));
    for target in [a, b] {
        let forward = session.act::<Write, _>(Run::Fresh, who, None, |d| {
            d.set(a, Entry::CARRY, Some(target))
        });
        assert!(
            matches!(forward, Err(Error::ProducerRefused { .. })),
            "{forward:?}"
        );
    }
    let cycle = session.act::<Write, _>(Run::Fresh, who, None, |d| {
        d.set(a, Entry::CARRY, Some(b))?;
        d.set(b, Entry::CARRY, Some(a))
    });
    assert!(matches!(cycle, Err(Error::ProducerRefused { .. })));
    session
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.set(a, Entry::POSITION, 2)?;
            d.set(b, Entry::POSITION, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    session
        .act::<Write, _>(Run::Fresh, who, None, |d| d.set(a, Entry::CARRY, Some(b)))
        .and_then(Acted::executed)
        .unwrap();
    let reversed = session.act::<Write, _>(Run::Fresh, who, None, |d| d.set(b, Entry::POSITION, 3));
    assert!(matches!(reversed, Err(Error::ProducerRefused { .. })));
    assert_eq!(
        session.pin().unwrap().produced::<Statement, _>(a).unwrap(),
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
        .act::<Write, _>(Run::Fresh, who, None, |d| {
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
    let shown = || {
        session
            .pin()
            .unwrap()
            .produced::<Statement, _>(local)
            .unwrap()
    };
    assert_eq!(shown(), Some(vec![9]));
    let (_, receipt) = session
        .act::<Write, _>(Run::Fresh, who, None, |d| d.set(hidden, Entry::AMOUNT, 100))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 3);
    session
        .act::<Write, _>(Run::Fresh, who, None, |d| d.set(local, Entry::CARRY, None))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(shown(), Some(vec![9]));
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert!(matches!(
        pin.produced::<Statement, _>(local),
        Err(Error::Withheld { .. })
    ));
}

#[test]
fn rank_must_belong_to_the_registered_subject() {
    let opened = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Entry::ACCOUNT, |account: EntityRef<Account>| {
            worth_query_decl::Footprint::Keys(vec![account.id().slot()])
        })
        .produce::<Posted, Account>(|_, _| Ok(0))
        .produce::<Statement, Entry>(|_, _| Ok(Vec::new()))
        .open();
    assert!(matches!(opened, Err(Error::Unsupported { .. })));
}

#[test]
fn catching_a_same_stage_self_read_cannot_publish_a_default() {
    let home = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Entry::ACCOUNT, |account: EntityRef<Account>| {
            worth_query_decl::Footprint::Keys(vec![account.id().slot()])
        })
        .produce::<Posted, Entry>(|r, id| {
            let _ = r.produced::<Posted, _>(id);
            Ok(0)
        })
        .produce::<Statement, Entry>(|_, _| Ok(Vec::new()))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let refused = home
        .session(who)
        .unwrap()
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            d.insert(entry(account, 1, 2))
        });
    assert!(matches!(refused, Err(Error::ProducerRefused { .. })));
}

#[test]
fn authored_peer_fields_obey_the_same_rank_boundary() {
    let home = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Entry::ACCOUNT, |account: EntityRef<Account>| {
            worth_query_decl::Footprint::Keys(vec![account.id().slot()])
        })
        .produce::<Posted, Entry>(|r, id| {
            let source = r.field(id, Entry::CARRY)?.unwrap_or(id);
            r.field(source, Entry::AMOUNT)
        })
        .produce::<Statement, Entry>(|_, _| Ok(Vec::new()))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let ((a, b), _) = session
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            let a = d.insert(entry(account, 1, 2))?;
            let b = d.insert(entry(account, 2, 3))?;
            d.set(b, Entry::CARRY, Some(a))?;
            Ok((a, b))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        session.pin().unwrap().produced::<Posted, _>(b).unwrap(),
        Some(2)
    );
    let refused =
        session.act::<Write, _>(Run::Fresh, who, None, |d| d.set(a, Entry::CARRY, Some(b)));
    assert!(matches!(refused, Err(Error::ProducerRefused { .. })));
}
