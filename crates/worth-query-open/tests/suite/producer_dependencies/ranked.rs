//! Each entry can carry a balance from an earlier entry without a prefix scan.

mod boundaries;
mod footprint;
mod producer_class;
mod reference_admission;
use super::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity,
    WorthProducer,
};
use worth_query_host::{DerivedReport, Error, Home, Stamp};
use worth_query_open::{ExecutionRequestPolicy, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "ledger.account")]
pub struct Account {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.entry", disclosed_with = Account, keyed = crate::suite::fixture::TextKey)]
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
#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ledger.op")]
#[repr(u8)]
pub enum LedgerOp {
    InsertAccount {
        number: u64,
    } = 1,
    InsertEntry {
        account: EntityRef<Account>,
        position: u64,
        amount: u64,
        carry: Option<EntityRef<Entry>>,
    } = 2,
    InsertEntryOnLastAccount {
        position: u64,
        amount: u64,
        carry_last: bool,
    } = 3,
    SetPosition {
        entry: EntityRef<Entry>,
        position: u64,
    } = 4,
    SetAmount {
        entry: EntityRef<Entry>,
        amount: u64,
    } = 5,
    SetCarry {
        entry: EntityRef<Entry>,
        carry: Option<EntityRef<Entry>>,
    } = 6,
    DeleteEntry {
        entry: EntityRef<Entry>,
    } = 7,
    RelateLastPair {
        reverse: bool,
    } = 8,
    SetCarryLastToPrev = 9,
    KeyedPosting {
        account: EntityRef<Account>,
    } = 10,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.ledger_out",version=1,life=owner)]
pub struct LedgerOut {
    pub accounts: worth_query_decl::BoundedVec<EntityRef<Account>, 4096>,
    pub entries: worth_query_decl::BoundedVec<EntityRef<Entry>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "ledger.write", writes(Account, Entry, Link))]
pub struct Write {
    pub ops: worth_query_decl::BoundedVec<LedgerOp, 4096>,
}

impl Write {
    pub fn one(op: LedgerOp) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Write
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Account>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Entry>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Relation, Link>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, Self>,
{
    type Made = LedgerOut;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = LedgerOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                LedgerOp::InsertAccount { number } => {
                    out.accounts.try_push(d.insert(Account { number })?)?;
                }
                LedgerOp::InsertEntry {
                    account,
                    position,
                    amount,
                    carry,
                } => {
                    let mut row = entry(account, position, amount);
                    row.carry = carry;
                    out.entries.try_push(d.insert(row)?)?;
                }
                LedgerOp::InsertEntryOnLastAccount {
                    position,
                    amount,
                    carry_last,
                } => {
                    let account = *out.accounts.last().unwrap();
                    let mut row = entry(account, position, amount);
                    if carry_last {
                        row.carry = out.entries.last().copied();
                    }
                    out.entries.try_push(d.insert(row)?)?;
                }
                LedgerOp::KeyedPosting { account } => {
                    out.entries.try_push(d.insert_child(
                        account,
                        &crate::suite::fixture::TextKey::new("opening"),
                        entry(account, 1, 7),
                    )?)?;
                }
                LedgerOp::SetPosition { entry, position } => {
                    d.set(entry, Entry::POSITION, position)?;
                }
                LedgerOp::SetAmount { entry, amount } => {
                    d.set(entry, Entry::AMOUNT, amount)?;
                }
                LedgerOp::SetCarry { entry, carry } => {
                    d.set(entry, Entry::CARRY, carry)?;
                }
                LedgerOp::DeleteEntry { entry } => {
                    d.delete(entry)?;
                }
                LedgerOp::RelateLastPair { reverse } => {
                    let n = out.entries.len();
                    let (a, b) = (out.entries[n - 2], out.entries[n - 1]);
                    if reverse {
                        d.relate::<Link>(b, a)?;
                    } else {
                        d.relate::<Link>(a, b)?;
                    }
                }
                LedgerOp::SetCarryLastToPrev => {
                    let n = out.entries.len();
                    let (a, b) = (out.entries[n - 2], out.entries[n - 1]);
                    d.set(a, Entry::CARRY, Some(b))?;
                }
            }
        }
        Ok(out)
    }
}

#[worth_query_host::action(name = "ledger.program.set_entry_position", writes(Entry::POSITION))]
pub fn set_entry_position(
    d: &mut worth_query_host::Draft<'_, Ledger, SetEntryPosition>,
    row: worth_query_decl::EntityRef<Entry>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Entry::POSITION, value)
}

#[worth_query_host::action(name = "ledger.program.set_entry_carry", writes(Entry::CARRY))]
pub fn set_entry_carry(
    d: &mut worth_query_host::Draft<'_, Ledger, SetEntryCarry>,
    row: worth_query_decl::EntityRef<Entry>,
    value: Option<EntityRef<Entry>>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Entry::CARRY, value)
}

#[worth_query_host::action(name = "ledger.program.set_entry_amount", writes(Entry::AMOUNT))]
pub fn set_entry_amount(
    d: &mut worth_query_host::Draft<'_, Ledger, SetEntryAmount>,
    row: worth_query_decl::EntityRef<Entry>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Entry::AMOUNT, value)
}

#[worth_query_host::action(name = "ledger.program.act_edits", writes(Account, Entry, Link))]
pub fn act_edits(
    d: &mut worth_query_host::Draft<'_, Ledger, ActEdits>,
) -> Result<
    (
        worth_query_decl::EntityRef<Account>,
        worth_query_decl::EntityRef<Entry>,
        worth_query_decl::EntityRef<Entry>,
    ),
    worth_query_host::Error,
> {
    let account = d.insert(Account { number: 1 })?;
    let last = d.insert(entry(account, 40, 4))?;
    let first = d.insert(entry(account, 20, 2))?;
    d.set(last, Entry::CARRY, Some(first))?;
    Ok((account, first, last))
}

#[worth_query_host::action(name = "ledger.program.act_fill_gap", writes(Account, Entry, Link))]
pub fn act_fill_gap(
    d: &mut worth_query_host::Draft<'_, Ledger, ActFillGap>,
) -> Result<
    (
        worth_query_decl::EntityRef<Account>,
        worth_query_decl::EntityRef<Entry>,
    ),
    worth_query_host::Error,
> {
    let account = d.insert(Account { number: 1 })?;
    Ok((account, d.insert(entry(account, 20, 2))?))
}

#[worth_query_host::action(name = "ledger.program.act_fill_gap_2", writes(Account, Entry, Link))]
pub fn act_fill_gap_2(
    d: &mut worth_query_host::Draft<'_, Ledger, ActFillGap2>,
    account: worth_query_decl::EntityRef<Account>,
) -> Result<worth_query_decl::EntityRef<Entry>, worth_query_host::Error> {
    d.insert(entry(account, u64::MAX, 1))
}

#[worth_query_host::action(
    name = "ledger.program.act_ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic",
    writes(Account, Entry, Link)
)]
pub fn act_ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic(
    d: &mut worth_query_host::Draft<
        '_,
        Ledger,
        ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic,
    >,
) -> Result<
    (
        worth_query_decl::EntityRef<Entry>,
        worth_query_decl::EntityRef<Entry>,
    ),
    worth_query_host::Error,
> {
    let account = d.insert(Account { number: 1 })?;
    Ok((
        d.insert(entry(account, 1, 1))?,
        d.insert(entry(account, 2, 2))?,
    ))
}

#[worth_query_host::action(
    name = "ledger.program.act_ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic_2",
    writes(Account, Entry, Link)
)]
pub fn act_ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic_2(
    d: &mut worth_query_host::Draft<
        '_,
        Ledger,
        ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic2,
    >,
    a: worth_query_decl::EntityRef<Entry>,
    b: worth_query_decl::EntityRef<Entry>,
) -> Result<(), worth_query_host::Error> {
    d.set(a, Entry::CARRY, Some(b))?;
    d.set(b, Entry::CARRY, Some(a))
}

#[worth_query_host::action(
    name = "ledger.program.act_ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic_3",
    writes(Account, Entry, Link)
)]
pub fn act_ties_and_forward_references_refuse_the_whole_commit_but_swaps_are_atomic_3(
    d: &mut worth_query_host::Draft<
        '_,
        Ledger,
        ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic3,
    >,
    a: worth_query_decl::EntityRef<Entry>,
    b: worth_query_decl::EntityRef<Entry>,
) -> Result<(), worth_query_host::Error> {
    d.set(a, Entry::POSITION, 2)?;
    d.set(b, Entry::POSITION, 1)
}

#[worth_query_host::action(
    name = "ledger.program.separate_accounts",
    writes(Account, Entry, Link)
)]
pub fn separate_accounts(
    d: &mut worth_query_host::Draft<'_, Ledger, SeparateAccounts>,
    carry: bool,
) -> Result<
    (
        worth_query_decl::EntityRef<Entry>,
        worth_query_decl::EntityRef<Entry>,
    ),
    worth_query_host::Error,
> {
    let a = d.insert(Account { number: 1 })?;
    let b = d.insert(Account { number: 2 })?;
    let local = d.insert(entry(a, 2, 9))?;
    let hidden = d.insert(entry(b, 1, 7))?;
    d.insert(entry(b, 2, 5))?;
    if carry {
        d.set(local, Entry::CARRY, Some(hidden))?;
    }
    Ok((local, hidden))
}

worth_program! {
    pub struct Ledger;
    name: "ledger.program",



    declare: [Account, Entry, Posted, Statement, Write, Link, SetEntryPosition, SetEntryCarry, SetEntryAmount, ActEdits, ActFillGap, ActFillGap2, ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic, ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic2, ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic3, SeparateAccounts],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, workers: usize) -> Home<Ledger> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Entry::ACCOUNT, 1, |account: EntityRef<Account>| {
            worth_query_decl::lowering::Footprint::Keys(vec![account.id().slot()])
        })
        .bind_producer::<Posted>(|r, id| {
            let mut amount = r.read_field(id, Entry::AMOUNT)?;
            if let Some(host) = r.read_field(id, Entry::CARRY)?
                && let Some(statement) = r.earlier().output::<Statement>(host)?
            {
                amount += statement.iter().sum::<u64>();
            }
            Ok(amount)
        })
        .bind_producer::<Statement>(|r, id| {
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
    let mut record = |receipt: worth_query_host::Receipt, ids: &[EntityRef<Entry>]| {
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
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    };
    let ((account, first, last), receipt) =
        session.observe_publication(|s| s.act(ActEdits {})).unwrap();
    let receipt = receipt.unwrap();
    record(receipt, &[first, last]);

    let (out, receipt) = session
        .observe_publication(|session| {
            session.act(Write::one(LedgerOp::InsertEntry {
                account,
                position: 30,
                amount: 3,
                carry: None,
            }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let middle = out.entries[0];
    record(receipt, &[first, middle, last]);
    let (_, receipt) = session
        .observe_publication(|session| {
            session.act(SetEntryPosition {
                row: middle,
                value: 10,
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    record(receipt, &[middle, first, last]);
    let (_, receipt) = session
        .observe_publication(|session| {
            session.act(Write::one(LedgerOp::DeleteEntry { entry: middle }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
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
    let (account, first) = home.session(who).unwrap().act(ActFillGap {}).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let home = open(&disk, 8);
    let session = home.session(who).unwrap();
    let (later, receipt) = session
        .observe_publication(|session| session.act(ActFillGap2 { account }))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    // One posting, two stages. The earlier entry stayed settled.
    assert_eq!(receipt.derived().evaluated, 3);
    let (_, receipt) = session
        .observe_publication(|session| {
            session.act(Write::one(if move_existing {
                LedgerOp::SetPosition {
                    entry: later,
                    position: 0,
                }
            } else {
                LedgerOp::InsertEntry {
                    account,
                    position: 0,
                    amount: 1,
                    carry: None,
                }
            }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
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
    let (a, b) = session
        .act(ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic {})
        .unwrap();
    let tied = session.act(SetEntryPosition { row: b, value: 1 });
    assert!(matches!(
        tied,
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
    ));
    for target in [a, b] {
        let forward = session.act(SetEntryCarry {
            row: a,
            value: Some(target),
        });
        assert!(
            matches!(
                forward,
                Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"),
            "{forward:?}"
        );
    }
    let cycle =
        session.act(ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic2 { a, b });
    assert!(matches!(
        cycle,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
    session
        .act(ActTiesAndForwardReferencesRefuseTheWholeCommitButSwapsAreAtomic3 { a, b })
        .unwrap();
    session
        .act(SetEntryCarry {
            row: a,
            value: Some(b),
        })
        .unwrap();
    let reversed = session.act(SetEntryPosition { row: b, value: 3 });
    assert!(matches!(
        reversed,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
    assert_eq!(
        session.pin().unwrap().output::<Statement>(a).unwrap(),
        Some(vec![2, 3])
    );
}

#[test]
fn other_owners_have_independent_ranks_and_balances() {
    let home = open(&RamDisk::new(), 8);
    let who = principal(&home, "writer", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let session = home.session(who).unwrap();
    let (local, hidden) = session.act(SeparateAccounts { carry: false }).unwrap();
    let shown = || session.pin().unwrap().output::<Statement>(local).unwrap();
    assert_eq!(shown(), Some(vec![9]));
    let (_, receipt) = session
        .observe_publication(|session| {
            session.act(SetEntryAmount {
                row: hidden,
                value: 100,
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 3);
    session
        .act(SetEntryCarry {
            row: local,
            value: None,
        })
        .unwrap();
    assert_eq!(shown(), Some(vec![9]));
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert!(matches!(
        pin.output::<Statement>(local),
        Err(ref e) if e.code() == "HOST_WITHHELD"));
}

mod peer_reads;

#[test]
fn foreign_carry_cannot_publish_an_understated_statement() {
    let home = open(&RamDisk::new(), 8);
    let session = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let before = session.pin().unwrap().commit();
    let refused = session.act(SeparateAccounts { carry: true }).unwrap_err();
    assert_eq!(refused.code(), "HOST_PRODUCER_DEFECT");
    crate::suite::fixture::assert_outside_class(&refused);
    assert_eq!(session.pin().unwrap().commit(), before);

    let (local, hidden) = session.act(SeparateAccounts { carry: false }).unwrap();
    let before = session.pin().unwrap().commit();
    let refused = session
        .act(SetEntryCarry {
            row: local,
            value: Some(hidden),
        })
        .unwrap_err();
    assert_eq!(refused.code(), "HOST_PRODUCER_DEFECT");
    crate::suite::fixture::assert_outside_class(&refused);
    assert_eq!(session.pin().unwrap().commit(), before);
}
