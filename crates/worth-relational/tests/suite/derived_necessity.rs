//! Only what a commit changed is evaluated: across a thousand accounts, a
//! write to a field no output reads evaluates nothing, and a change that an
//! output absorbs stops there, evaluating nothing below it.

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Home, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{clock, open, SCOPE};

const ACCOUNT: TableId = TableId::new(32);
const LABEL: SchemaAspectId = SchemaAspectId::new(1);
const BALANCE: SchemaAspectId = SchemaAspectId::new(2);
const LIMIT: SchemaAspectId = SchemaAspectId::new(3);
/// Derived: balance plus credit limit.
const AVAILABLE: SchemaAspectId = SchemaAspectId::new(4);
/// Derived: available credit in whole thousands.
const BAND: SchemaAspectId = SchemaAspectId::new(5);
/// Derived: whether the band is below one.
const ALERT: SchemaAspectId = SchemaAspectId::new(6);

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: Option<&[Value]>) -> i64 {
    match fields.and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn accounts_home() -> Home {
    let open_field = [FieldPolicy::Open];
    let mut builder = Schema::builder().table(ACCOUNT);
    for aspect in [LABEL, BALANCE, LIMIT, AVAILABLE, BAND, ALERT] {
        builder = builder.aspect(AspectDecl::fields(aspect, ACCOUNT, &open_field));
    }
    let schema = builder
        .derived(DerivedDecl::tracked(AVAILABLE, |reads, entity| {
            let balance = int_of(reads.get(entity, BALANCE)?.as_deref());
            let limit = int_of(reads.get(entity, LIMIT)?.as_deref());
            Ok(DerivedOutput::Inline(int(balance + limit)))
        }))
        .derived(DerivedDecl::tracked(BAND, |reads, entity| {
            let available = int_of(reads.get(entity, AVAILABLE)?.as_deref());
            Ok(DerivedOutput::Inline(int(available / 1000)))
        }))
        .derived(DerivedDecl::tracked(ALERT, |reads, entity| {
            let band = int_of(reads.get(entity, BAND)?.as_deref());
            Ok(DerivedOutput::Inline(int(i64::from(band < 1))))
        }))
        .build()
        .expect("the accounts schema is valid");
    open(&RamDisk::new(), schema, &clock())
}

#[test]
fn across_a_thousand_accounts_an_unread_field_evaluates_nothing_and_a_cut_off_stops_below() {
    let home = accounts_home();
    let (accounts, _) = home
        .act(MAIN, |tx| {
            let mut accounts: Vec<EntityId> = Vec::with_capacity(1000);
            for at in 0..1000 {
                let account = tx.create(ACCOUNT, 0, SCOPE)?;
                tx.put(
                    account,
                    LABEL,
                    vec![Value::text(format!("account {at}").as_str())],
                )?;
                tx.put(account, BALANCE, int(2_500))?;
                tx.put(account, LIMIT, int(1_000))?;
                accounts.push(account);
            }
            Ok(accounts)
        })
        .expect("a thousand accounts commit");
    let read = |aspect| {
        home.act(MAIN, |tx| tx.get(accounts[500], aspect))
            .expect("reads")
            .0
    };
    assert_eq!(
        (read(AVAILABLE), read(BAND)),
        (Some(int(3_500)), Some(int(3)))
    );

    let (_, relabelled) = home
        .act(MAIN, |tx| {
            tx.put(accounts[500], LABEL, vec![Value::text("renamed")])
        })
        .expect("a relabel commits");
    assert_eq!(
        relabelled.derived().evaluated,
        0,
        "{:?}",
        relabelled.derived()
    );

    // One dollar moves available credit, not its band: the band recomputes
    // equal and the alert below it is never evaluated.
    let (_, moved) = home
        .act(MAIN, |tx| tx.put(accounts[500], BALANCE, int(2_501)))
        .expect("a transfer commits");
    let report = moved.derived();
    assert_eq!(
        (report.evaluated, report.cut_off, report.phases),
        (2, 1, 1),
        "{report:?}"
    );
    assert_eq!(
        (read(AVAILABLE), read(BAND)),
        (Some(int(3_501)), Some(int(3)))
    );
}
