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
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthProducer, WorthQuery, WorthQuestion, WorthSchema,
};
use worth_query_host::{
    Acted, Committed, Error, Home, ProducerDefect, RamDisk, RamMedia, Run, Session, SnapshotRead,
    MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "billing.invoice")]
pub struct Invoice {
    pub quantity: u64,
    pub price: u64,
    pub offset: u64,
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "billing.line", unique(code), disclosed_with=Invoice, via=invoice, local_key=Ordinal)]
pub struct Line {
    pub number: u64,
    pub code: u64,
    pub price: u64,

    pub invoice: worth_query_decl::EntityRef<Invoice>,
}

#[derive(WorthSchema)]
#[worth(entity = "billing.charge", disclosed_with=Invoice, via=invoice, local_key=Ordinal)]
pub struct Charge {
    pub total: u64,

    pub invoice: worth_query_decl::EntityRef<Invoice>,
}

#[derive(WorthQuery)]
#[worth(query = "billing.lines", from = Line, public, order_by(number))]
pub struct Lines;

#[derive(WorthQuery)]
#[worth(query = "billing.charges", from = Charge, public, order_by(total))]
pub struct Charges;

#[derive(WorthProducer)]
#[worth(producer = "billing.itemize", subject = Invoice, output = u64, emits(Line), reads(Invoice::{OFFSET, PRICE, QUANTITY, REVISION}))]
pub struct Itemize;

#[derive(WorthProducer)]
#[worth(producer = "billing.bill", subject = Line, output = u64, emits(Charge), reads(Line::PRICE))]
pub struct Bill;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "billing.untaxed")]
pub enum Untaxed {
    #[worth(say = "zero charge")]
    ZeroCharge,
}

#[derive(WorthProducer)]
#[worth(producer = "billing.tax", refusal = Untaxed, subject = Charge, output = u64, reads(Charge::TOTAL))]
pub struct Tax;

/// The tax of a charge, shown on its invoice.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "billing.taxed")]
pub struct Taxed {
    charge: EntityRef<Charge>,
    shown_on: EntityRef<Invoice>,
}

impl WorthQuestion for Taxed {
    fn about(&self) -> Option<worth_query_decl::EntityId> {
        Some(self.shown_on.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "billing.summary", evaluation = fresh, question = Taxed, publishes = Invoice::REVISION, output = u64, reads(Charge::TOTAL))]
pub struct Summary;

#[derive(WorthAction)]
#[worth(action = "billing.edit", writes(Invoice))]
pub struct Edit {}

worth_program! {
    pub struct Billing;
    name: "billing.core",
    entities: [Invoice, Line, Charge],
    actions: [Edit],
    producers: [Itemize, Bill, Tax, Summary],
    queries: [Lines, Charges],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Billing> {
    Home::<Billing>::builder(RamMedia::new(disk), config())
        .produce_rows::<Itemize>(|reads, id, rows| {
            let quantity = reads.field(id, Invoice::QUANTITY)?;
            let offset = reads.field(id, Invoice::OFFSET)?;
            let price = reads.field(id, Invoice::PRICE)?;
            let revision = reads.field(id, Invoice::REVISION)?;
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
                if revision == 2 {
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
        .produce_rows::<Bill>(|reads, id, rows| {
            let price = reads.field(id, Line::PRICE)?;
            rows.put(Ordinal(0), NewCharge { total: price * 2 })?;
            Ok(price * 2)
        })
        .produce::<Tax>(|reads, id| {
            let total = reads.field(id, Charge::TOTAL)?;
            if total == 0 {
                return Err(Untaxed::ZeroCharge.into());
            }
            Ok(total / 10)
        })
        .recipe::<Summary>(|r, taxed| Ok(r.produced::<Tax, _>(taxed.charge)?.unwrap()))
        .open()
        .unwrap()
        .0
}

fn start(disk: &RamDisk) -> (Home<Billing>, Session<Billing>, EntityRef<Invoice>) {
    let home = open(disk);
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let (id, _) = session
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Invoice {
                quantity: 2,
                price: 10,
                offset: 0,
                revision: 0,
            })
        })
        .and_then(Acted::executed)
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

fn change<const I: u16>(
    session: &Session<Billing>,
    id: EntityRef<Invoice>,
    field: worth_query_decl::FieldRef<Invoice, u64, I>,
    value: u64,
) -> Result<Committed, Error>
where
    Invoice: worth_query_decl::WritableField<I>,
    Edit: worth_query_decl::WritesField<Invoice, I>,
{
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |d| {
            d.set(id, field, value)
        })
        .and_then(Acted::executed)
        .map(|(_, receipt)| receipt)
}

#[test]
fn complete_sets_create_and_retract_descendants_in_the_same_commit() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    let fees = charges(&s);
    assert_eq!((ids.len(), fees.len()), (2, 2));
    let pin = s.pin().unwrap();
    assert_eq!(pin.produced::<Bill>(ids[0]).unwrap(), Some(20));
    assert_eq!(pin.produced::<Tax>(fees[1]).unwrap(), Some(4));
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    assert_eq!(charges(&s), &fees[..1]);
    assert!(!s.pin().unwrap().exists(ids[1]).unwrap());
    assert!(!s.pin().unwrap().exists(fees[1]).unwrap());
    change(&s, invoice, Invoice::QUANTITY, 2).unwrap();
    assert_ne!(lines(&s)[1], ids[1]);
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| d.delete(invoice))
        .and_then(Acted::executed)
        .unwrap();
    assert!(lines(&s).is_empty() && charges(&s).is_empty());
    assert_eq!(pin.produced::<Tax>(fees[1]).unwrap(), Some(4));
}

#[test]
fn stable_keys_cut_off_equal_sets_and_write_only_changed_fields() {
    let (home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    let fees = charges(&s);
    let before = s.pin().unwrap();
    let diagnostics = home.diagnostics();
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
    let (other, _) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Invoice {
                quantity: 1,
                price: 30,
                offset: 5,
                revision: 0,
            })
        })
        .and_then(Acted::executed)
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
        Err(Error::ProducerDefect {
            defect: ProducerDefect::InvalidEmission,
            ..
        })
    ));
    check();
    assert!(change(&s, other, Invoice::OFFSET, 1).is_err());
    check();
    assert!(
        matches!(change(&s, invoice, Invoice::PRICE, 0), Err(Error::ProducerRefused(refused)) if refused.of::<Tax>().unwrap().unwrap() == Untaxed::ZeroCharge)
    );
    check();
    change(&s, other, Invoice::OFFSET, 6).unwrap();
}

#[test]
fn undo_redo_fork_and_reopen_keep_each_branchs_ownership() {
    let disk = RamDisk::new();
    let (home, s, invoice) = start(&disk);
    let who = s.principal();
    let ids = lines(&s);
    let fees = charges(&s);
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    s.undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(lines(&s), ids);
    s.redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    let fork = s.branches().create("alternative").unwrap();
    s.branches().switch(fork).unwrap();
    change(&s, invoice, Invoice::QUANTITY, 2).unwrap();
    let fork_ids = lines(&s);
    assert_ne!(fork_ids[1], ids[1]);
    s.branches().switch(MAIN).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    home.checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    change(&s, invoice, Invoice::PRICE, 11).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    assert_eq!(charges(&s), &fees[..1]);
    s.branches().switch(fork).unwrap();
    change(&s, invoice, Invoice::PRICE, 12).unwrap();
    assert_eq!(lines(&s), fork_ids);
    assert_eq!(s.pin().unwrap().row(fork_ids[0]).unwrap().price, 12);
}

#[test]
fn replay_without_a_checkpoint_restores_keys_before_the_next_edit() {
    let disk = RamDisk::new();
    let (home, s, invoice) = start(&disk);
    let who = s.principal();
    let ids = lines(&s);
    let fees = charges(&s);
    drop(s);
    drop(home);
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    assert_eq!(charges(&s), &fees[..1]);
    change(&s, invoice, Invoice::PRICE, 15).unwrap();
    assert_eq!(s.pin().unwrap().produced::<Tax>(fees[0]).unwrap(), Some(3));
}

#[test]
fn replacing_the_subject_releases_claims_but_never_reuses_its_keys() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    let fees = charges(&s);
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.delete(invoice)?;
        d.insert(Invoice {
            quantity: 2,
            price: 15,
            offset: 0,
            revision: 0,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(lines(&s).len(), 2);
    assert_eq!(charges(&s).len(), 2);
    assert!(lines(&s).iter().all(|id| !ids.contains(id)));
    assert!(charges(&s).iter().all(|id| !fees.contains(id)));
}
