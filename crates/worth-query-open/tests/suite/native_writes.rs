//! The same part runs in two programs. Its handlers use only local declarations.
use super::fixture::config;
use worth_query_decl::{
    self as worth, worth_program, BranchAuthorization, EntityRef, Principal, RebacPolicy,
};
use worth_query_host::{batch, Error, Tx};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};

#[worth::entity(
    name = "native.invoice",
    key(number),
    placed_in = "invoices",
    edits(insert, delete, set(amount, units, discount))
)]
pub struct Invoice {
    pub number: u64,
    pub amount: i64,
    pub units: i64,
    pub discount: Option<i64>,
    #[worth(derived = "amount * units")]
    pub total: i64,
    #[worth(initial=actor,written_by(Issue))]
    pub author: Principal,
}

#[worth::entity(name = "native.supplier", scope = home, edits(insert, set(code), delete))]
pub struct Supplier {
    pub code: u64,
    pub tier: u64,
}

#[worth::part(entities(Invoice, Supplier))]
impl Invoices {
    #[action(name = "native.issue", writes(Invoice))]
    pub fn issue(
        tx: &Tx<'_, Invoices, Issue>,
        number: u64,
        author: Principal,
    ) -> Result<(), Error> {
        tx.insert(Invoice {
            number,
            amount: 1,
            units: 1,
            discount: None,
            total: 0,
            author,
        })?;
        Ok(())
    }
    #[action(name = "native.adjust", writes(Invoice::AMOUNT))]
    pub fn adjust(tx: &Tx<'_, Invoices, Adjust>, id: EntityRef<Invoice>) -> Result<(), Error> {
        let first = tx.row(id);
        let second = first;
        let amount = first
            .get(Invoice::AMOUNT)?
            .ok_or_else(|| Error::unsupported("invoice", "missing"))?;
        second.set(Invoice::AMOUNT, amount + 1)?;
        let next = first
            .get(Invoice::AMOUNT)?
            .ok_or_else(|| Error::unsupported("invoice", "missing"))?;
        first.set(Invoice::AMOUNT, next + 1)
    }
    #[action(name = "native.repeat_units", writes(Invoice::AMOUNT))]
    pub fn repeat_units(
        tx: &Tx<'_, Invoices, RepeatUnits>,
        id: EntityRef<Invoice>,
    ) -> Result<(), Error> {
        tx.set(id, Invoice::UNITS, 4)
    }
    #[action(name = "native.renumber", writes(Invoice))]
    pub fn renumber(tx: &Tx<'_, Invoices, Renumber>, id: EntityRef<Invoice>) -> Result<(), Error> {
        tx.set(id, worth::lowering::FieldRef::<Invoice, u64>::new(0), 2)
    }
    #[action(name = "native.abort", writes(Invoice))]
    pub fn abort(tx: &Tx<'_, Invoices, Abort>, id: EntityRef<Invoice>) -> Result<(), Error> {
        tx.row(id).set(Invoice::AMOUNT, 999)?;
        Err(Error::unsupported("abort", "declined after writing"))
    }
}
#[worth::role(
    name = "native.clerk",
    main(Enter, Commit, Read, Write),
    Invoice(Read, Write, Delete)
)]
pub struct Clerk;
worth_program! {
    pub struct Billing;
    name:"native.billing",
    parts:[Invoices],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
worth_program! {
    pub struct Archive;
    name:"native.archive",
    parts:[Invoices],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn input(number: u64) -> NewInvoice {
    NewInvoice {
        number,
        amount: 3,
        units: 4,
        discount: Some(2),
    }
}
#[test]
fn actor_stamp_placement_and_cursors_survive_part_projection() {
    let home = HomeBuilder::<Billing>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let actor = home.enroll("author", Clerk).unwrap();
    let other = home.enroll("other", Clerk).unwrap();
    assert!(home.govern_read(|g| g.has_role(actor, &Clerk)).unwrap());
    let s = home.session(actor).unwrap();
    let id = s.act(input(1)).unwrap();
    assert_eq!(id, Invoice::at(1).unwrap());
    let invoice = s.pin().unwrap().row(id).unwrap();
    assert_eq!(invoice.author.id(), actor);
    assert_eq!(invoice.total, 12);
    s.act(Adjust { id }).unwrap();
    assert_eq!(s.pin().unwrap().row(id).unwrap().total, 20);
    let before = s.branch_head().unwrap();
    assert!(s
        .act(Issue {
            number: 2,
            author: Principal::new(other).unwrap()
        })
        .is_err());
    assert_eq!(before, s.branch_head().unwrap());
    assert!(s.pin().unwrap().row(Invoice::at(2).unwrap()).is_err());
}

#[test]
fn refusal_reports_its_index_and_rolls_back_births_and_prior_changes() {
    let home = HomeBuilder::<Archive>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let s = home.session(home.enroll("author", Clerk).unwrap()).unwrap();
    let id = Invoice::at(1).unwrap();
    let born = s
        .batch(batch![
            Invoice::insert(input(1)),
            Invoice::edit(id).amount(7).units(8),
            Adjust { id }
        ])
        .unwrap();
    assert_eq!(born, [id.id()]);
    assert_eq!(s.pin().unwrap().row(id).unwrap().total, 72);
    assert_eq!(s.pin().unwrap().row(id).unwrap().discount, Some(2));
    s.batch(batch![Invoice::edit(id).discount(None)]).unwrap();
    assert_eq!(s.pin().unwrap().row(id).unwrap().discount, None);
    let head = s.branch_head().unwrap();
    let failed = s
        .batch(batch![
            Invoice::edit(id).amount(5),
            Invoice::insert(input(2)),
            Abort { id },
            Invoice::delete(id)
        ])
        .err()
        .unwrap();
    let (index, source) = failed.batch_item().unwrap();
    assert_eq!(index, 2);
    assert!(source.to_string().contains("declined after writing"));
    assert_eq!(head, s.branch_head().unwrap());
    assert_eq!(s.pin().unwrap().row(id).unwrap().total, 72);
    assert!(s.pin().unwrap().row(Invoice::at(2).unwrap()).is_err());
}

// An inaccurate handwritten proof cannot exempt an attempted no-op from
// the same runtime slot check as a change. Input 4 is already stored.
impl worth::lowering::WritesField<Invoice, InvoiceUnitsField> for RepeatUnits {}

#[test]
fn idempotent_undeclared_assignment_refuses_the_batch() {
    let home = HomeBuilder::<Billing>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let s = home.session(home.enroll("author", Clerk).unwrap()).unwrap();
    let id = s.act(Invoice::insert(input(1))).unwrap();
    let head = s.branch_head().unwrap();
    let failure = s
        .batch(batch![Invoice::edit(id).amount(8), RepeatUnits { id }])
        .err()
        .unwrap();
    let (index, cause) = failure.batch_item().unwrap();
    assert_eq!((index, cause.code()), (1, "HOST_UNDECLARED_WRITE"));
    let violation = cause.write_violation().unwrap();
    assert_eq!(violation.action, "native.repeat_units");
    assert_eq!(violation.entity, "native.invoice");
    assert_eq!(violation.field, Some("units"));
    assert_eq!(violation.reason, worth_query_host::WriteReason::Undeclared);
    assert!(std::error::Error::source(&failure).is_some());
    assert_eq!(s.branch_head().unwrap(), head);
    assert_eq!(s.pin().unwrap().row(id).unwrap().amount, 3);
}

#[test]
fn home_edits_commit_only_the_declared_verb_and_slot() {
    use worth_query_ops::OpsSessionExt;

    let home = HomeBuilder::<Billing>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let s = home.session(home.enroll("clerk", Clerk).unwrap()).unwrap();
    let id = s
        .act(Supplier::insert(NewSupplier { code: 7, tier: 2 }))
        .unwrap();
    let inserted = s.home_row(id).unwrap().decode().unwrap();
    assert_eq!((inserted.code, inserted.tier), (7, 2));
    s.act(Supplier::edit(id).code(9)).unwrap();
    let edited = s.home_row(id).unwrap().decode().unwrap();
    assert_eq!((edited.code, edited.tier), (9, 2));
    s.act(Supplier::delete(id)).unwrap();
    assert_eq!(s.home_row(id).err().unwrap().code(), "HOST_NOT_FOUND");
}

#[test]
fn a_second_distinct_retry_key_cannot_retarget_a_plan() {
    use worth_query_host::{IdempotencyKey, RetryPolicy};
    let home = HomeBuilder::<Billing>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let session = home.session(home.enroll("writer", Clerk).unwrap()).unwrap();
    let plan = session.plan(input(5)).unwrap();
    assert_eq!(plan.branch(), session.current_branch().unwrap());
    assert!(plan.reviewed_head().is_none());
    assert_eq!(plan.retry_policy(), RetryPolicy::Fresh);
    let first = IdempotencyKey::unbounded([1; 32]);
    let second = IdempotencyKey::unbounded([2; 32]);
    let plan = plan.keyed(first).keyed(first);
    assert_eq!(plan.retry_policy(), RetryPolicy::Replayable);
    let refused = plan.keyed(second).keyed(first);
    assert_eq!(refused.retry_policy(), RetryPolicy::ConflictingKeys);
    let before = session.branch_head().unwrap();
    assert!(matches!(
        session
            .execute(&refused, None)
            .map_err(worth_query_host::Refused::from),
        Err(worth_query_host::Refused::IdempotencyConflict {})
    ));
    assert_eq!(session.branch_head().unwrap(), before);
}

#[test]
fn batch_observes_first_publication_and_home_birth_order() {
    let home = HomeBuilder::<Billing>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let s = home.session(home.enroll("author", Clerk).unwrap()).unwrap();
    let (born, receipt) = s
        .observe_publication(|s| {
            s.batch(batch![
                Supplier::insert(NewSupplier { code: 7, tier: 2 }),
                Invoice::insert(input(1))
            ])
        })
        .unwrap();
    assert!(receipt.unwrap().changed());
    assert_eq!(born.len(), 2);
    assert_eq!(born[1], Invoice::at(1).unwrap().id());
}

impl worth::lowering::AuthoredField<()> for Invoice {}
impl worth::lowering::FieldWriter<(), Renumber> for Invoice {}
#[test]
fn handwritten_authority_cannot_renumber_a_keyed_row() {
    let home = HomeBuilder::<Billing>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let s = home.session(home.enroll("author", Clerk).unwrap()).unwrap();
    let id = s.act(Invoice::insert(input(1))).unwrap();
    assert!(s.act(Renumber { id }).is_err());
    assert_eq!(s.pin().unwrap().row(id).unwrap().number, 1);
}
