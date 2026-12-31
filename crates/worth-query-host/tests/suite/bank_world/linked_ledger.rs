//! A payment and its invoice are independently edited subjects of one book.
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::lean_vectors::{definition, items, numbers};
const MODEL: &str = include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean");
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity, WorthKey,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
};
use worth_query_host::{Acted, Error, Home, NamePlan, RamDisk, RamMedia, ReferenceBreach, Run};

#[derive(WorthEntity)]
#[worth(name = "ledger.book")]
pub struct Book {
    pub year: u64,
}
#[derive(WorthEntity)]
#[worth(name="ledger.invoice",disclosed_with=Book,via=book)]
pub struct Invoice {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub cents: u64,
}
#[derive(WorthEntity)]
#[worth(name="ledger.payment",disclosed_with=Book,via=book)]
pub struct Payment {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub active: bool,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name="ledger.number",version=1,life=owner)]
pub struct Number(u64);

#[derive(WorthEntity)]
#[worth(name="ledger.entry",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Entry {
    pub book: EntityRef<Book>,
    pub cents: u64,
    #[worth(link=SettledBy)]
    pub payment: EntityRef<Settlement>,
}
#[derive(WorthEntity)]
#[worth(name="ledger.settlement",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Settlement {
    pub book: EntityRef<Book>,
    #[worth(link=Settles)]
    pub entry: EntityRef<Entry>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="ledger.settled_by",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct SettledBy;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="verification.posted",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct Posted;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="ledger.settles",from=Settlement,to=Entry,max_out=1,on_delete=block)]
pub struct Settles;
#[derive(WorthEntity)]
#[worth(name = "ledger.period")]
pub struct Period {
    #[worth(public_projection)]
    pub closed: bool,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="ledger.in_period",from=Invoice,to=Period,max_out=1,cross_context)]
pub struct InPeriod;
#[derive(WorthProducer)]
#[worth(name="ledger.invoice_writer", subject = Invoice, linked(InPeriod, Period::CLOSED), emits(Entry,Posted), targets(Settlement), output=u64, reads(Invoice::{CENTS, NUMBER}))]
pub struct PostInvoice;
#[derive(WorthProducer)]
#[worth(name="ledger.payment_writer", subject = Payment, emits(Settlement), targets(Entry), output=u64, reads(Payment::{ACTIVE, NUMBER}))]
pub struct PostPayment;
#[derive(WorthAction)]
#[worth(name = "ledger.edit", writes(Book, Invoice, Payment, Period, InPeriod))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(name="ledger.entries",from=Entry,public,order_by(cents),limit=100)]
pub struct Entries;
worth_program! {
    pub struct Ledger;
    name:"ledger.home",entities:[Book,Invoice,Payment,Entry,Settlement,Period],relations:[SettledBy,Settles,InPeriod,Posted],
    producers:[PostInvoice,PostPayment],actions:[Edit],queries:[Entries],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn open(disk: &RamDisk) -> Home<Ledger> {
    with_workers(disk, 0)
}
fn with_workers(disk: &RamDisk, workers: usize) -> Home<Ledger> {
    use worth_query_host::ExecutionRequestPolicy;
    let policy = std::num::NonZeroUsize::new(workers).map_or(
        ExecutionRequestPolicy::Serial,
        ExecutionRequestPolicy::Automatic,
    );
    Home::<Ledger>::builder(RamMedia::new(disk), config().workers(policy))
        .produce_rows::<PostInvoice>(|reads, invoice, rows| {
            let n = reads.field(invoice, Invoice::NUMBER)?;
            let cents = reads.field(invoice, Invoice::CENTS)?;
            let closed = reads
                .linked_field::<InPeriod, _, _>(invoice, Period::CLOSED)?
                .unwrap_or(false);
            let payment = rows
                .target::<Settlement>(Number(n + u64::from(closed)))?
                .into();
            let entry = rows.put(Number(n), NewEntry { cents, payment })?;
            let posted = rows.target::<Settlement>(Number(n + u64::from(cents == 0)))?;
            rows.link::<Posted>(entry.into(), posted.into())?;
            Ok(cents)
        })
        .produce_rows::<PostPayment>(|reads, payment, rows| {
            let n = reads.field(payment, Payment::NUMBER)?;
            if reads.field(payment, Payment::ACTIVE)? {
                let entry = rows.target::<Entry>(Number(n))?.into();
                rows.put(Number(n), NewSettlement { entry })?;
            }
            Ok(n)
        })
        .open()
        .unwrap()
        .0
}

mod transfers;

mod disclosure;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "ledger.roles")]
#[repr(u16)]
pub enum Role {
    Entry = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "ledger.names", entity = Entry, role = Role, split(Entry=Side))]
pub struct Names;

worth_program! {
    pub struct NamedLedger;
    name:"ledger.named",entities:[Book,Invoice,Payment,Entry,Settlement,Period],
    relations:[SettledBy,Settles,InPeriod,Posted],producers:[PostInvoice,PostPayment],
    actions:[Edit],queries:[Entries],naming:[Names],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

// The invoice amount identifies the original key. The entry amount
// distinguishes the retained row from an arrival at a vacated key.
mod keepers;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name="ledger.side", role=Role)]
pub struct Side {
    key: u64,
}

mod refills;

#[test]
fn a_branch_dispute_cannot_silently_detach_a_posted_invoice() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, invoice, payment), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            Ok((
                book,
                d.insert(Invoice {
                    book,
                    number: 2,
                    cents: 54,
                })?,
                d.insert(Payment {
                    book,
                    number: 2,
                    active: true,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let dispute = branches.create("dispute").unwrap();
    branches.switch(dispute).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.delete(invoice)?;
        d.set(payment, Payment::ACTIVE, false)
    })
    .unwrap();
    branches.switch(worth_query_host::MAIN).unwrap();
    let (posted, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            d.insert(Invoice {
                book,
                number: 1,
                cents: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();
    for result in [
        branches.review(dispute).map(drop),
        branches.merge_branch(dispute, None, None).map(drop),
    ] {
        assert!(
            matches!(&result,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.subject==posted.id() && b.field=="verification.posted"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

#[test]
fn cyclic_settlement_survives_history_moves_and_cold_replay() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(Book { year: 2026 }))
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("post").unwrap();
    let pick = branches.create("pick").unwrap();
    branches.switch(draft).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Invoice {
            book,
            number: 7,
            cents: 54,
        })?;
        d.insert(Payment {
            book,
            number: 7,
            active: true,
        })
    })
    .unwrap();
    let pin = s.pin().unwrap();
    let entry = pin.query(Entries).unwrap().rows()[0].id().unwrap();
    let payment = pin.row(entry).unwrap().payment;
    let commit = pin.commit();
    drop(pin);
    let check = |s: &worth_query_host::Session<Ledger>| {
        let p = s.pin().unwrap();
        assert_eq!(p.row(entry).unwrap().payment, payment);
        assert_eq!(p.row(payment).unwrap().entry, entry);
        assert!(p.edge::<Settles>(payment, entry).unwrap());
        assert!(p.edge::<SettledBy>(entry, payment).unwrap());
        assert!(p.edge::<Posted>(entry, payment).unwrap());
    };
    branches.switch(pick).unwrap();
    branches.cherry_pick(commit).unwrap();
    check(&s);
    let landed = s.pin().unwrap().commit();
    branches.revert_commit(landed).unwrap();
    assert!(s.pin().unwrap().query(Entries).unwrap().rows().is_empty());
    branches.switch(worth_query_host::MAIN).unwrap();
    assert!(branches.review(draft).unwrap().fast_forward());
    branches.merge_branch(draft, None, None).unwrap();
    check(&s);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert!(s.pin().unwrap().query(Entries).unwrap().rows().is_empty());
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    check(&s);
    drop((s, home));
    let home = open(&disk);
    check(&home.session(who).unwrap());
}
