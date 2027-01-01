//! A payment and its invoice are independently edited subjects of one book.
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::lean_vectors::{definition, items, numbers};
use worth_query_ops::OpsReadExt;
use worth_query_ops::ReferenceBreach;
const MODEL: &str = include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean");
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, worth_program, BranchAuthorization, EntityRef, RebacPolicy,
    WorthAction, WorthEntity, WorthKey, WorthProducer, WorthRelation,
};
use worth_query_host::{Error, Home};
use worth_query_open::{advanced_naming::NamePlan, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "ledger.book")]
pub struct Book {
    pub year: u64,
}
#[derive(WorthEntity)]
#[worth(name ="ledger.invoice",disclosed_with=Book,via=book)]
pub struct Invoice {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub cents: u64,
}
#[derive(WorthEntity)]
#[worth(name ="ledger.payment",disclosed_with=Book,via=book)]
pub struct Payment {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub active: bool,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name ="ledger.number",version=1,life=owner)]
pub struct Number(u64);

#[derive(WorthEntity)]
#[worth(name ="ledger.entry",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Entry {
    pub book: EntityRef<Book>,
    pub cents: u64,
    #[worth(link=SettledBy)]
    pub payment: EntityRef<Settlement>,
}
#[derive(WorthEntity)]
#[worth(name ="ledger.settlement",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Settlement {
    pub book: EntityRef<Book>,
    #[worth(link=Settles)]
    pub entry: EntityRef<Entry>,
}

#[derive(WorthRelation)]
#[worth(name ="ledger.settled_by",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct SettledBy;
#[derive(WorthRelation)]
#[worth(name ="verification.posted",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct Posted;
#[derive(WorthRelation)]
#[worth(name ="ledger.settles",from=Settlement,to=Entry,max_out=1,on_delete=block)]
pub struct Settles;
#[derive(WorthEntity)]
#[worth(name = "ledger.period")]
pub struct Period {
    #[worth(public_projection)]
    pub closed: bool,
}
#[derive(WorthRelation)]
#[worth(name ="ledger.in_period",from=Invoice,to=Period,max_out=1,cross_context)]
pub struct InPeriod;
#[derive(WorthProducer)]
#[worth(name ="ledger.invoice_writer", subject = Invoice, linked(InPeriod, Period::CLOSED), emits(Entry,Posted), targets(Settlement), output=u64, reads(Invoice::{CENTS, NUMBER}))]
pub struct PostInvoice;
#[derive(WorthProducer)]
#[worth(name ="ledger.payment_writer", subject = Payment, emits(Settlement), targets(Entry), output=u64, reads(Payment::{ACTIVE, NUMBER}))]
pub struct PostPayment;
#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ledger.op")]
#[repr(u8)]
pub enum LedgerOp {
    InScope {
        scope: worth_query_decl::ScopeKey,
    } = 1,
    InsertBook {
        year: u64,
    } = 2,
    InsertPeriod {
        closed: bool,
    } = 3,
    SetPeriodClosed {
        period: EntityRef<Period>,
        closed: bool,
    } = 4,
    InsertInvoice {
        book: EntityRef<Book>,
        number: u64,
        cents: u64,
    } = 5,
    InsertInvoiceOnLastBook {
        number: u64,
        cents: u64,
    } = 6,
    SetInvoiceNumber {
        invoice: EntityRef<Invoice>,
        number: u64,
    } = 7,
    SetInvoiceCents {
        invoice: EntityRef<Invoice>,
        cents: u64,
    } = 8,
    DeleteInvoice {
        invoice: EntityRef<Invoice>,
    } = 9,
    InsertPayment {
        book: EntityRef<Book>,
        number: u64,
        active: bool,
    } = 10,
    InsertPaymentOnLastBook {
        number: u64,
        active: bool,
    } = 11,
    SetPaymentNumber {
        payment: EntityRef<Payment>,
        number: u64,
    } = 12,
    SetPaymentActive {
        payment: EntityRef<Payment>,
        active: bool,
    } = 13,
    RelateLastInvoiceInLastPeriod = 14,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.ledger_out",version=1,life=owner)]
pub struct LedgerOut {
    pub books: worth_query_decl::BoundedVec<EntityRef<Book>, 4096>,
    pub periods: worth_query_decl::BoundedVec<EntityRef<Period>, 4096>,
    pub invoices: worth_query_decl::BoundedVec<EntityRef<Invoice>, 4096>,
    pub payments: worth_query_decl::BoundedVec<EntityRef<Payment>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "ledger.edit", writes(Book, Invoice, Payment, Period, InPeriod))]
pub struct Edit {
    pub ops: worth_query_decl::BoundedVec<LedgerOp, 4096>,
}

impl Edit {
    pub fn ops(ops: impl Into<Vec<LedgerOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Edit
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Book>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Invoice>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Payment>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Period>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Relation, InPeriod>,
{
    type Made = LedgerOut;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = LedgerOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                LedgerOp::InScope { scope } => {
                    d.in_scope(scope);
                }
                LedgerOp::InsertBook { year } => {
                    out.books.try_push(d.insert(Book { year })?)?;
                }
                LedgerOp::InsertPeriod { closed } => {
                    out.periods.try_push(d.insert(Period { closed })?)?;
                }
                LedgerOp::SetPeriodClosed { period, closed } => {
                    d.set(period, Period::CLOSED, closed)?;
                }
                LedgerOp::InsertInvoice {
                    book,
                    number,
                    cents,
                } => {
                    out.invoices.try_push(d.insert(Invoice {
                        book,
                        number,
                        cents,
                    })?)?;
                }
                LedgerOp::InsertInvoiceOnLastBook { number, cents } => {
                    let book = *out.books.last().unwrap();
                    out.invoices.try_push(d.insert(Invoice {
                        book,
                        number,
                        cents,
                    })?)?;
                }
                LedgerOp::SetInvoiceNumber { invoice, number } => {
                    d.set(invoice, Invoice::NUMBER, number)?;
                }
                LedgerOp::SetInvoiceCents { invoice, cents } => {
                    d.set(invoice, Invoice::CENTS, cents)?;
                }
                LedgerOp::DeleteInvoice { invoice } => d.delete(invoice)?,
                LedgerOp::InsertPayment {
                    book,
                    number,
                    active,
                } => {
                    out.payments.try_push(d.insert(Payment {
                        book,
                        number,
                        active,
                    })?)?;
                }
                LedgerOp::InsertPaymentOnLastBook { number, active } => {
                    let book = *out.books.last().unwrap();
                    out.payments.try_push(d.insert(Payment {
                        book,
                        number,
                        active,
                    })?)?;
                }
                LedgerOp::SetPaymentNumber { payment, number } => {
                    d.set(payment, Payment::NUMBER, number)?;
                }
                LedgerOp::SetPaymentActive { payment, active } => {
                    d.set(payment, Payment::ACTIVE, active)?;
                }
                LedgerOp::RelateLastInvoiceInLastPeriod => {
                    let invoice = *out.invoices.last().unwrap();
                    let period = *out.periods.last().unwrap();
                    d.relate::<InPeriod>(invoice, period)?;
                }
            }
        }
        Ok(out)
    }
}
#[worth_query_decl::listing(name ="ledger.entries",from=Entry,public,order_by(cents),limit=100)]
pub struct Entries;
worth_program! {
    pub struct Ledger;
    name:"ledger.home",


    declare: [Book,Invoice,Payment,Entry,Settlement,Period, PostInvoice,PostPayment, Edit, Entries, SettledBy,Settles,InPeriod,Posted],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn open(disk: &RamDisk) -> Home<Ledger> {
    with_workers(disk, 0)
}
fn with_workers(disk: &RamDisk, workers: usize) -> Home<Ledger> {
    use worth_query_open::ExecutionRequestPolicy;
    let policy = std::num::NonZeroUsize::new(workers).map_or(
        ExecutionRequestPolicy::Serial,
        ExecutionRequestPolicy::Automatic,
    );
    worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), config().workers(policy))
        .bind_row_producer::<PostInvoice>(|reads, invoice, rows| {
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
        .bind_row_producer::<PostPayment>(|reads, payment, rows| {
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
    let seeded = s
        .act(Edit::ops([
            LedgerOp::InsertBook { year: 2026 },
            LedgerOp::InsertInvoiceOnLastBook {
                number: 1,
                cents: 54,
            },
            LedgerOp::InsertPaymentOnLastBook {
                number: 1,
                active: true,
            },
        ]))
        .unwrap();
    let (book, first, invoice) = (seeded.books[0], seeded.payments[0], seeded.invoices[0]);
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
    let dispute = s.act(Edit::ops([LedgerOp::SetPaymentActive {
        payment: first,
        active: false,
    }]));
    assert!(
        matches!(dispute.as_ref().err(), Some(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
        "{:?}",
        dispute.err()
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let duplicate = s.act(Edit::ops([LedgerOp::InsertPayment {
        book,
        number: 1,
        active: true,
    }]));
    assert!(matches!(
        duplicate,
        Err(ref __e) if __e.code() == "REL_CONTESTED_KEY"));
    assert_eq!(s.pin().unwrap().commit(), head);
    let broken = s.act(Edit::ops([LedgerOp::SetInvoiceCents { invoice, cents: 0 }]));
    assert!(matches!(
        broken,
        Err(ref __e) if __e.code() == "REL_BROKEN_REFERENCE"
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
    let missing = s.act(Edit::ops([LedgerOp::SetInvoiceNumber {
        invoice,
        number: 2,
    }]));
    assert!(matches!(
        missing,
        Err(ref __e) if __e.code() == "REL_BROKEN_REFERENCE"
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
    s.act(Edit::ops([
        LedgerOp::SetPaymentActive {
            payment: first,
            active: false,
        },
        LedgerOp::InsertPayment {
            book,
            number: 1,
            active: true,
        },
    ]))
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
    let result = s.act(Edit::ops([
        LedgerOp::InsertBook { year: 2026 },
        LedgerOp::InsertInvoiceOnLastBook {
            number: 1,
            cents: 54,
        },
        LedgerOp::InsertPaymentOnLastBook {
            number: 1,
            active: true,
        },
        LedgerOp::InsertPaymentOnLastBook {
            number: 1,
            active: true,
        },
    ]));
    assert!(matches!(
        result,
        Err(ref __e) if __e.code() == "REL_CONTESTED_KEY"));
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
            let mut ops = vec![
                LedgerOp::InsertBook { year: 2026 },
                LedgerOp::InsertInvoiceOnLastBook {
                    number: 1,
                    cents: 54,
                },
            ];
            if op == "pair" {
                ops.push(LedgerOp::InsertPaymentOnLastBook {
                    number: 1,
                    active: true,
                });
            }
            let result = session.act(Edit::ops(ops));
            if op == "missing" {
                assert!(matches!(result, Err(ref e) if e.code() == "REL_BROKEN_REFERENCE"));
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
    name:"ledger.named",



    declare: [Book,Invoice,Payment,Entry,Settlement,Period, PostInvoice,PostPayment, Edit, Names, Entries, SettledBy,Settles,InPeriod,Posted],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

// The invoice amount identifies the original key. The entry amount
// distinguishes the retained row from an arrival at a vacated key.
fn named_ledger(mutual: bool) -> Home<NamedLedger> {
    worth_query_open::HomeBuilder::<NamedLedger>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_row_producer::<PostInvoice>(move |reads, invoice, rows| {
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
        .bind_row_producer::<PostPayment>(|reads, payment, rows| {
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
#[worth(name ="ledger.side", role=Role)]
pub struct Side {
    key: u64,
}

mod history;
mod refills;

mod competing_claims;
mod renames;
