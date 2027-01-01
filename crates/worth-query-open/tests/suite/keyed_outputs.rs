//! A bill owns lines. Each line owns a charge and has a settled amount.

mod causes;
mod cross_subject_names;
mod cyclic_references;
pub(super) mod immediate_links;
mod inherited_rank;
mod links_and_lineage;
mod origin_chain;
mod ownership;
mod previews;
mod ranked_keys;
mod reference_cancellation;
mod reference_keys;
mod reference_sequences;
mod withdrawn_targets;

use super::fixture::{config, principal, EDITOR};
use crate::suite::fixture::Ordinal;
use worth_query_decl::lowering::WorthProducer;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, WorthBinaryValue,
    WorthEntity, WorthProducer,
};
use worth_query_host::{Error, Home, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::ReadHeadOpsExt;

#[derive(WorthEntity)]
#[worth(name = "billing.invoice")]
pub struct Invoice {
    pub quantity: u64,
    pub price: u64,
    pub offset: u64,
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "billing.line", unique(code), disclosed_with=Invoice, via=invoice, local_key=Ordinal)]
pub struct Line {
    pub number: u64,
    pub code: u64,
    pub price: u64,

    pub invoice: worth_query_decl::EntityRef<Invoice>,
}

#[derive(WorthEntity)]
#[worth(name = "billing.charge", disclosed_with=Invoice, via=invoice, local_key=Ordinal)]
pub struct Charge {
    pub total: u64,

    pub invoice: worth_query_decl::EntityRef<Invoice>,
}

#[worth_query_decl::listing(name = "billing.lines", from = Line, public, order_by(number))]
pub struct Lines;

#[worth_query_decl::listing(name = "billing.charges", from = Charge, public, order_by(total))]
pub struct Charges;

#[derive(WorthProducer)]
#[worth(name = "billing.itemize", subject = Invoice, output = u64, emits(Line), reads(Invoice::{OFFSET, PRICE, QUANTITY, REVISION}))]
pub struct Itemize;

#[derive(WorthProducer)]
#[worth(name = "billing.bill", subject = Line, output = u64, emits(Charge), reads(Line::PRICE))]
pub struct Bill;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "billing.untaxed")]
pub enum Untaxed {
    #[worth(say = "zero charge")]
    ZeroCharge,
}

#[derive(WorthProducer)]
#[worth(name = "billing.tax", refusal = Untaxed, subject = Charge, output = u64, reads(Charge::TOTAL))]
pub struct Tax;

/// The tax of a charge, shown on its invoice.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown_on, name = "billing.taxed")]
pub struct Taxed {
    charge: EntityRef<Charge>,
    shown_on: EntityRef<Invoice>,
}

#[worth_query_decl::question(name = "billing.summary", question = Taxed, publishes = Invoice::REVISION, output = u64,)]
pub struct Summary;

#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "billing.invoice_field")]
#[repr(u8)]
pub enum InvoiceField {
    Quantity = 1,
    Price = 2,
    Offset = 3,
    Revision = 4,
}

#[worth_query_host::action(name = "billing.core.set_invoice_field", writes(Invoice))]
pub fn set_invoice_field(
    d: &mut worth_query_host::Draft<'_, Billing, SetInvoiceField>,
    invoice: EntityRef<Invoice>,
    field: InvoiceField,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    match field {
        InvoiceField::Quantity => d.set(invoice, Invoice::QUANTITY, value),
        InvoiceField::Price => d.set(invoice, Invoice::PRICE, value),
        InvoiceField::Offset => d.set(invoice, Invoice::OFFSET, value),
        InvoiceField::Revision => d.set(invoice, Invoice::REVISION, value),
    }
}

#[worth_query_host::action(name = "billing.core.replace_invoice", writes(Invoice))]
pub fn replace_invoice(
    d: &mut worth_query_host::Draft<'_, Billing, ReplaceInvoice>,
    old: EntityRef<Invoice>,
    quantity: u64,
    price: u64,
    offset: u64,
    revision: u64,
) -> Result<EntityRef<Invoice>, worth_query_host::Error> {
    d.delete(old)?;
    d.insert(Invoice {
        quantity,
        price,
        offset,
        revision,
    })
}

#[worth_query_host::action(name = "billing.core.insert_invoice", writes(Invoice))]
pub fn insert_invoice(
    d: &mut worth_query_host::Draft<'_, Billing, InsertInvoice>,
    scope: Option<u64>,
    quantity: u64,
    price: u64,
    offset: u64,
    revision: u64,
) -> Result<worth_query_decl::EntityRef<Invoice>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Invoice {
                quantity,
                price,
                offset,
                revision,
            }),
        None => d.insert(Invoice {
            quantity,
            price,
            offset,
            revision,
        }),
    }
}

#[worth_query_host::action(name = "billing.core.delete_invoice", writes(Invoice))]
pub fn delete_invoice(
    d: &mut worth_query_host::Draft<'_, Billing, DeleteInvoice>,
    row: worth_query_decl::EntityRef<Invoice>,
) -> Result<(), worth_query_host::Error> {
    d.delete(row)
}

#[worth_query_host::action(name = "billing.core.forged_line_probe", writes(Invoice))]
pub fn forged_line_probe(
    d: &mut worth_query_host::Draft<'_, Billing, ForgedLineProbe>,
    invoice: EntityRef<Invoice>,
    id: EntityRef<Line>,
) -> Result<(), worth_query_host::Error> {
    assert!(d
        .insert(Line {
            invoice,
            number: 7,
            code: 7,
            price: 7
        })
        .is_err());
    assert!(d.set(id, Line::PRICE, 10).is_err());
    assert!(d.set(id, Line::PRICE, 99).is_err());
    assert!(d.reparent(id, invoice).is_err());
    assert!(d.delete(id).is_err());
    Ok(())
}

worth_program! {
    pub struct Billing;
    name: "billing.core",
    declare: [Invoice, Line, Charge, Itemize, Bill, Tax, SetInvoiceField, ReplaceInvoice, Lines, Charges, Summary, InsertInvoice, DeleteInvoice, ForgedLineProbe],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Billing> {
    worth_query_open::HomeBuilder::<Billing>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Itemize>(|reads, id, rows| {
            let quantity = reads.read_field(id, Invoice::QUANTITY)?;
            let offset = reads.read_field(id, Invoice::OFFSET)?;
            let price = reads.read_field(id, Invoice::PRICE)?;
            let revision = reads.read_field(id, Invoice::REVISION)?;
            for number in 0..quantity {
                let code = offset
                    + if revision == 1 {
                        quantity - number - 1
                    } else {
                        number
                    };
                let price = if number == 0 { price } else { 20 };
                let key = Ordinal(i64::try_from(number).unwrap());
                let slot = rows.put(
                    key,
                    NewLine {
                        number,
                        code,
                        price,
                    },
                )?;
                assert_eq!(*slot.key(), key);
                if revision == 90 {
                    let _ = slot.split_from(Ordinal(7));
                } else if revision == 91 {
                    let _ = slot.merged_from((7..9).map(Ordinal));
                } else if revision == 2 {
                    // Ignoring a duplicate cannot authorize a partial result.
                    let _ = rows.put(
                        key,
                        NewLine {
                            number,
                            code,
                            price,
                        },
                    );
                }
            }
            Ok(quantity)
        })
        .bind_row_producer::<Bill>(|reads, id, rows| {
            let price = reads.read_field(id, Line::PRICE)?;
            rows.put(Ordinal(0), NewCharge { total: price * 2 })?;
            Ok(price * 2)
        })
        .bind_producer::<Tax>(|reads, id| {
            let total = reads.read_field(id, Charge::TOTAL)?;
            if total == 0 {
                return Err(Untaxed::ZeroCharge.into());
            }
            Ok(total / 10)
        })
        .bind_recipe::<Summary>(|r, taxed| Ok(r.output::<Tax>(taxed.charge)?.unwrap()))
        .open()
        .unwrap()
        .0
}

fn start(disk: &RamDisk) -> (Home<Billing>, Session<Billing>, EntityRef<Invoice>) {
    let home = open(disk);
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let id = session
        .act(InsertInvoice {
            scope: None,
            quantity: 2,
            price: 10,
            offset: 0,
            revision: 0,
        })
        .unwrap();
    (home, session, id)
}

fn lines(session: &Session<Billing>) -> Vec<EntityRef<Line>> {
    session
        .pin()
        .unwrap()
        .query(Lines)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect()
}

fn charges(session: &Session<Billing>) -> Vec<EntityRef<Charge>> {
    session
        .pin()
        .unwrap()
        .query(Charges)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect()
}

fn change<I>(
    session: &Session<Billing>,
    id: EntityRef<Invoice>,
    handle: worth_query_decl::lowering::FieldRef<Invoice, u64, I>,
    value: u64,
) -> Result<worth_query_host::Receipt, Error> {
    let field = match handle.position() {
        0 => InvoiceField::Quantity,
        1 => InvoiceField::Price,
        2 => InvoiceField::Offset,
        3 => InvoiceField::Revision,
        _ => panic!("unknown invoice field {}", handle.position()),
    };
    session
        .observe_publication(|session| {
            session.act(SetInvoiceField {
                invoice: id,
                field,
                value,
            })
        })
        .map_err(worth_query_host::Error::from)
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .map(|(_, receipt)| receipt)
}

#[test]
fn ignored_donor_errors_on_address_only_rows_abort_the_whole_batch() {
    let (_home, session, invoice) = start(&RamDisk::new());
    let original = lines(&session);
    let head = session.branch_head().unwrap();
    for revision in [90, 91] {
        assert!(change(&session, invoice, Invoice::REVISION, revision).is_err());
        assert_eq!(session.branch_head().unwrap(), head);
        assert_eq!(lines(&session), original);
    }
}

#[test]
fn complete_sets_create_and_retract_descendants_in_the_same_commit() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    let fees = charges(&s);
    assert_eq!((ids.len(), fees.len()), (2, 2));
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<Bill>(ids[0]).unwrap(), Some(20));
    assert_eq!(pin.output::<Tax>(fees[1]).unwrap(), Some(4));
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    assert_eq!(charges(&s), &fees[..1]);
    assert!(!s.pin().unwrap().exists(ids[1]).unwrap());
    assert!(!s.pin().unwrap().exists(fees[1]).unwrap());
    change(&s, invoice, Invoice::QUANTITY, 2).unwrap();
    assert_ne!(lines(&s)[1], ids[1]);
    s.act(DeleteInvoice { row: invoice }).unwrap();
    assert!(lines(&s).is_empty() && charges(&s).is_empty());
    assert_eq!(pin.output::<Tax>(fees[1]).unwrap(), Some(4));
}

#[test]
fn stable_keys_cut_off_equal_sets_and_write_only_changed_fields() {
    let (home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    let fees = charges(&s);
    let before = s.pin().unwrap();
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let base = diagnostics.settlement_stats::<Itemize>(None).unwrap();
    let downstream = diagnostics.settlement_stats::<Bill>(None).unwrap();
    let report = change(&s, invoice, Invoice::REVISION, 3).unwrap().derived();
    let delta = diagnostics
        .settlement_stats::<Itemize>(None)
        .unwrap()
        .since(base)
        .unwrap();
    assert_eq!(
        (delta.settlement.executions, delta.settlement.early_cutoffs),
        (1, 1)
    );
    assert_eq!(
        diagnostics.settlement_stats::<Bill>(None).unwrap(),
        downstream
    );
    assert_eq!((report.evaluated, report.cut_off), (1, 1));
    for &id in &ids {
        assert_eq!(
            before.stamp(id).unwrap(),
            s.pin().unwrap().stamp(id).unwrap()
        );
    }
    let report = change(&s, invoice, Invoice::PRICE, 11).unwrap().derived();
    assert_eq!(report.evaluated, 3);
    assert_eq!(lines(&s), ids);
    assert_eq!(charges(&s), fees);
    let now = s.pin().unwrap();
    assert_eq!(now.row(ids[0]).unwrap().price, 11);
    assert_eq!(now.why_changed(ids[0], Line::PRICE, 3).unwrap().len(), 2);
    assert_eq!(now.why_changed(ids[0], Line::CODE, 3).unwrap().len(), 1);
    assert_eq!(before.stamp(ids[1]).unwrap(), now.stamp(ids[1]).unwrap());
    assert_eq!(now.row(fees[0]).unwrap().total, 22);
}

#[test]
fn unique_values_exchange_without_exchanging_row_ids() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    change(&s, invoice, Invoice::REVISION, 1).unwrap();
    assert_eq!(lines(&s), ids);
    let pin = s.pin().unwrap();
    assert_eq!(pin.row(ids[0]).unwrap().code, 1);
    assert_eq!(pin.row(ids[1]).unwrap().code, 0);
}

#[test]
fn duplicate_local_keys_unique_collisions_and_late_refusals_publish_nothing() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let other = s
        .act(InsertInvoice {
            scope: None,
            quantity: 1,
            price: 30,
            offset: 5,
            revision: 0,
        })
        .unwrap();
    let (ids, fees) = (lines(&s), charges(&s));
    assert_eq!(ids.len(), 3);
    let before = s.pin().unwrap();
    let check = || {
        assert_eq!(s.pin().unwrap().commit(), before.commit());
        assert_eq!((lines(&s), charges(&s)), (ids.clone(), fees.clone()));
    };
    assert!(matches!(
        change(&s, invoice, Invoice::REVISION, 2),
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
    check();
    assert!(change(&s, other, Invoice::OFFSET, 1).is_err());
    check();
    assert!(
        matches!(change(&s, invoice, Invoice::PRICE, 0), Err(ref e) if e.producer_refusal::<Tax>() == Some(Untaxed::ZeroCharge))
    );
    check();
    change(&s, other, Invoice::OFFSET, 6).unwrap();
}

mod replay;
