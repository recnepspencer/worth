//! A payment and its invoice are independently edited subjects of one book.
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::lean_vectors::{definition, items, numbers};
const MODEL: &str = include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean");
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthKey,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
    WorthSchema,
};
use worth_query_host::{
    Acted, Error, Home, NamePlan, RamDisk, RamMedia, ReferenceBreach, Run, SnapshotRead,
};

#[derive(WorthSchema)]
#[worth(entity = "ledger.book")]
pub struct Book {
    pub year: u64,
}
#[derive(WorthSchema)]
#[worth(entity="ledger.invoice",disclosed_with=Book,via=book)]
pub struct Invoice {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub cents: u64,
}
#[derive(WorthSchema)]
#[worth(entity="ledger.payment",disclosed_with=Book,via=book)]
pub struct Payment {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub active: bool,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(key="ledger.number",version=1,life=owner)]
pub struct Number(u64);

#[derive(WorthSchema)]
#[worth(entity="ledger.entry",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Entry {
    pub book: EntityRef<Book>,
    pub cents: u64,
    #[worth(link=SettledBy)]
    pub payment: EntityRef<Settlement>,
}
#[derive(WorthSchema)]
#[worth(entity="ledger.settlement",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Settlement {
    pub book: EntityRef<Book>,
    #[worth(link=Settles)]
    pub entry: EntityRef<Entry>,
}

#[derive(WorthSchema)]
#[worth(relation="ledger.settled_by",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct SettledBy;
#[derive(WorthSchema)]
#[worth(relation="verification.posted",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct Posted;
#[derive(WorthSchema)]
#[worth(relation="ledger.settles",from=Settlement,to=Entry,max_out=1,on_delete=block)]
pub struct Settles;
#[derive(WorthSchema)]
#[worth(entity = "ledger.period")]
pub struct Period {
    #[worth(public_projection)]
    pub closed: bool,
}
#[derive(WorthSchema)]
#[worth(relation="ledger.in_period",from=Invoice,to=Period,max_out=1,cross_context)]
pub struct InPeriod;
#[derive(WorthProducer)]
#[worth(producer="ledger.invoice_writer", subject = Invoice, linked(InPeriod, Period::CLOSED), emits(Entry,Posted), targets(Settlement), output=u64, reads(Invoice::{CENTS, NUMBER}))]
pub struct PostInvoice;
#[derive(WorthProducer)]
#[worth(producer="ledger.payment_writer", subject = Payment, emits(Settlement), targets(Entry), output=u64, reads(Payment::{ACTIVE, NUMBER}))]
pub struct PostPayment;
#[derive(WorthAction)]
#[worth(
    action = "ledger.edit",
    writes(Book, Invoice, Payment, Period, InPeriod)
)]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(query="ledger.entries",from=Entry,public,order_by(cents),limit=100)]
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
            let n = reads.read_field(invoice, Invoice::NUMBER)?;
            let cents = reads.read_field(invoice, Invoice::CENTS)?;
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
            let n = reads.read_field(payment, Payment::NUMBER)?;
            if reads.read_field(payment, Payment::ACTIVE)? {
                let entry = rows.target::<Entry>(Number(n))?.into();
                rows.put(Number(n), NewSettlement { entry })?;
            }
            Ok(n)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn linked_ledger_survives_a_subject_transfer_and_refuses_cold_competition() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, first, invoice), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            let invoice = d.insert(Invoice {
                book,
                number: 1,
                cents: 54,
            })?;
            let first = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((book, first, invoice))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let id = pin.query(Entries).unwrap().rows()[0].id().unwrap();
    let payment = pin.get_row(id).unwrap().unwrap().payment;
    let back = pin.get_row(payment).unwrap().unwrap().entry;
    assert_eq!(back, id);
    let vertices = [id.id(), payment.id()];
    let edges = [pin.get_row(id).unwrap().unwrap().payment.id(), back.id()]
        .map(|to| vertices.iter().position(|&v| v == to).unwrap() as u64);
    assert_eq!(edges.as_slice(), numbers(definition(MODEL, "bindVector")));
    assert!(pin.edge::<Settles>(payment, id).unwrap());
    assert!(pin.edge::<SettledBy>(id, payment).unwrap());
    assert!(pin.edge::<Posted>(id, payment).unwrap());
    let head = pin.commit();
    drop(pin);
    drop(s);
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let dispute = s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(first, Payment::ACTIVE, false)
    });
    assert!(
        matches!(dispute.as_ref().err(), Some(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.row=="ledger.entry" && b.field=="payment" && b.subject==invoice.id()),
        "{:?}",
        dispute.err()
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let duplicate = s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(Payment {
            book,
            number: 1,
            active: true,
        })
    });
    assert!(matches!(
        duplicate,
        Err(Error::ContestedKey {
            row: "ledger.settlement",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
    let broken = s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(invoice, Invoice::CENTS, 0)
    });
    assert!(
        matches!(broken,Err(Error::BrokenReference(b)) if b.subject==invoice.id() && b.field=="verification.posted" && b.breach==ReferenceBreach::Missing)
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let missing = s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(invoice, Invoice::NUMBER, 2)
    });
    assert!(
        matches!(missing,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Missing && b.subject==invoice.id() && b.field=="payment")
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(first, Payment::ACTIVE, false)?;
        d.insert(Payment {
            book,
            number: 1,
            active: true,
        })
    })
    .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.get_row(id).unwrap().unwrap().payment, payment);
    assert!(pin.edge::<SettledBy>(id, payment).unwrap());
    assert!(pin.edge::<Posted>(id, payment).unwrap());
    assert!(pin.edge::<Settles>(payment, id).unwrap());
}

#[test]
fn two_dirty_subjects_have_no_race_winner() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let head = s.pin().unwrap().commit();
    let result = s.act(Run::fresh(who, Edit {}), |d, _| {
        let book = d.insert(Book { year: 2026 })?;
        d.insert(Invoice {
            book,
            number: 1,
            cents: 54,
        })?;
        for _ in 0..2 {
            d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
        }
        Ok(())
    });
    assert!(matches!(
        result,
        Err(Error::ContestedKey {
            row: "ledger.settlement",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn reference_cohort_trace() {
    use std::fmt::Write;
    let home = open(&RamDisk::new());
    let who = principal(&home, "trace", OWNER);
    let session = home.session(who).unwrap();
    let mut recorded = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [",
    );
    for (i, op) in ["start", "missing", "pair"].into_iter().enumerate() {
        if i > 0 {
            let result = session.act(Run::fresh(who, Edit {}), |d, _| {
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: 1,
                    cents: 54,
                })?;
                if op == "pair" {
                    d.insert(Payment {
                        book,
                        number: 1,
                        active: true,
                    })?;
                }
                Ok(())
            });
            if op == "missing" {
                assert!(matches!(result, Err(Error::BrokenReference(_))));
            } else {
                result.unwrap();
            }
            recorded.push(',');
        }
        let pin = session.pin().unwrap();
        let entries = pin.query(Entries).unwrap();
        let mut visible = entries.rows().len();
        let mut paired = false;
        if let Some(entry) = entries.rows().first() {
            let id = entry.id().unwrap();
            let payment = pin.get_row(id).unwrap().unwrap().payment;
            if let Some(row) = pin.get_row(payment).unwrap() {
                visible += 1;
                paired = row.entry == id
                    && pin.edge::<SettledBy>(id, payment).unwrap()
                    && pin.edge::<Settles>(payment, id).unwrap();
            }
        }
        write!(recorded,r##"
    {{ "#meta": {{ "index": {i} }}, "op": "{op}", "visible": {{ "#bigint": "{visible}" }}, "paired": {paired} }}"##).unwrap();
    }
    recorded.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/reference_cohort.itf.json"
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(path, &recorded).unwrap();
    }
    assert_eq!(recorded, std::fs::read_to_string(path).unwrap());
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "ledger.roles")]
#[repr(u16)]
pub enum Role {
    Entry = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "ledger.names", entity = Entry, role = Role, split(Entry=Side))]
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
fn named_ledger(mutual: bool) -> Home<NamedLedger> {
    Home::<NamedLedger>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<PostInvoice>(move |reads, invoice, rows| {
            let origin = reads.read_field(invoice, Invoice::CENTS)?;
            let key = reads.read_field(invoice, Invoice::NUMBER)?;
            let payment = rows.target::<Settlement>(Number(origin))?.into();
            let entry = rows.put(
                Number(key),
                NewEntry {
                    cents: origin,
                    payment,
                },
            )?;
            if origin == 1 || mutual {
                let plan = if origin == key {
                    NamePlan::birth::<Names>(&Number(origin))
                } else {
                    NamePlan::merge_keeping(Number(origin), &[])
                };
                rows.name(entry, plan)?;
            }
            if mutual && key != origin {
                let payment = rows.target::<Settlement>(Number(origin))?.into();
                rows.put(
                    Number(4 - origin),
                    NewEntry {
                        cents: origin + 10,
                        payment,
                    },
                )?;
            }
            Ok(key)
        })
        .produce_rows::<PostPayment>(|reads, payment, rows| {
            let key = reads.read_field(payment, Payment::NUMBER)?;
            let origin = if reads.read_field(payment, Payment::ACTIVE)? {
                1
            } else {
                3
            };
            let entry = rows.target::<Entry>(Number(key))?.into();
            rows.put(Number(origin), NewSettlement { entry })?;
            Ok(key)
        })
        .open()
        .unwrap()
        .0
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace="ledger.side", role=Role)]
pub struct Side {
    key: u64,
}

mod history;
mod refills;

mod competing_claims;
mod renames;
