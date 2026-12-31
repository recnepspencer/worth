//! What one consumer may touch of an account, field by field: an action
//! declaring two fields writes exactly those, a statement projection
//! reads only its own fields' aspects (never the sensitive tax id), and a
//! draft reads its own writes back, refusing a field its writer may not
//! observe.

use worth_query_decl::lowering::{WorthAction, Writes};
use worth_query_decl::{
    lowering::ActionWrite, lowering::Reads, lowering::WritesField, Ability, Counter,
};
use worth_query_host::Error;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::super::fixture::text;
use super::program::{
    act, home, member, open_account, open_hub, Account, AccountSummary, Relabel, Teller, CLERK,
    NORTH, TELLER,
};

#[test]
fn an_action_declaring_two_fields_writes_them() {
    assert_eq!(
        Relabel::ACTION.written(),
        [
            ActionWrite::Field(Account::LABEL.id()),
            ActionWrite::Field(Account::NOTE.id()),
        ]
    );
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    act::<Relabel, _>(&teller, |w| {
        w.set(north, Account::LABEL, text("North Prime"))?;
        w.set(north, Account::NOTE, Some(text("renamed")))
    })
    .unwrap();
    let account = teller.pin().unwrap().view(north).unwrap();
    assert_eq!(account.label, text("North Prime"));
    assert_eq!(account.note, Some(text("renamed")));
}

// Deliberately overstate the derived permissions. Runtime confinement must
// still enforce Relabel's two declared fields, including within a batch.
impl WritesField<Account, { Account::CREDIT_LIMIT.position() }> for Relabel {}
impl WritesField<Account, { Account::BALANCE.position() }> for Relabel {}
impl Reads<Account> for Relabel {}
impl Writes<Account> for Relabel {}

#[test]
fn ordered_edits_accept_both_declared_fields() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let id = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    act::<Relabel, _>(&teller, |w| {
        w.edit_ordered(
            &[()],
            |_, _| Ok(()),
            |s, ()| {
                s.set(id, Account::LABEL, text("new"))?;
                s.set(id, Account::NOTE, Some(text("updated")))
            },
        )
    })
    .unwrap();
    let account = teller.pin().unwrap().view(id).unwrap();
    assert_eq!(account.label, text("new"));
    assert_eq!(account.note, Some(text("updated")));
}

fn refused(result: Result<(), Error>) {
    assert!(
        matches!(
            result,
            Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"),
        "{result:?}"
    );
}

#[test]
fn a_sibling_field_is_refused_in_ordinary_and_ordered_writes() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let id = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let head = teller.pin().unwrap().commit();
    for ordered in [true, false] {
        refused(act::<Relabel, _>(&teller, |w| {
            w.set(id, Account::LABEL, text("discard"))?;
            if ordered {
                w.edit_ordered(
                    &[()],
                    |_, _| Ok(()),
                    |s, ()| s.set(id, Account::CREDIT_LIMIT, 900),
                )
            } else {
                w.set(id, Account::CREDIT_LIMIT, 900)
            }
        }));
        assert_eq!(teller.pin().unwrap().commit(), head);
    }
}

#[test]
fn field_access_grants_neither_counter_nor_whole_row_writes() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let opened = open_account(&teller, NORTH, hub, "north");
    let head = teller.pin().unwrap().commit();
    // Even when only the label changes, put requires a whole-row declaration.
    refused(act::<Relabel, _>(&teller, |w| {
        w.put(
            opened.account,
            super::program::account(opened.customer, hub, "new"),
        )
    }));
    refused(act::<Relabel, _>(&teller, |w| {
        w.add(opened.account, Account::BALANCE, 1)
    }));
    assert_eq!(teller.pin().unwrap().commit(), head);
}

#[test]
fn a_projection_reads_only_its_own_fields() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    // A clerk may not observe the tax id, and the projection never asks.
    let clerk = member(&home, "clerk", CLERK);
    let pin = clerk.pin().unwrap();
    let before = pin.aspects_read().unwrap();
    let summary = pin.project::<AccountSummary>(north).unwrap();
    assert_eq!(
        summary,
        AccountSummary {
            label: text("north"),
            balance: Counter::new(100),
        }
    );
    assert_eq!(pin.aspects_read().unwrap() - before, 2);
}

#[test]
fn a_draft_reads_its_own_writes_for_a_read_modify_write() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let seen = act::<Teller, _>(&teller, |w| {
        w.add(north, Account::BALANCE, 25)?;
        let balance = w.read_field(north, Account::BALANCE)?.unwrap();
        let account = w.get_row(north)?.unwrap();
        let label = format!("{} ({})", account.label.as_str(), balance.total());
        w.set(north, Account::LABEL, text(&label))?;
        w.read_field(north, Account::LABEL)
    })
    .unwrap();
    assert_eq!(seen, Some(text("north (125)")));
    assert_eq!(
        teller.pin().unwrap().view(north).unwrap().label,
        text("north (125)")
    );
}

#[test]
fn a_draft_refuses_a_field_its_writer_may_not_observe() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let writer = member(&home, "writer", &[Ability::Read, Ability::Write]);
    let label = act::<Teller, _>(&writer, |w| w.read_field(north, Account::LABEL)).unwrap();
    assert_eq!(label, Some(text("north")));
    let tax_id = act::<Teller, _>(&writer, |w| w.read_field(north, Account::TAX_ID));
    assert!(
        matches!(tax_id, Err(ref __e) if __e.code() == "HOST_WITHHELD"),
        "{tax_id:?}"
    );
    let whole = act::<Teller, _>(&writer, |w| w.get_row(north).map(drop));
    assert!(
        matches!(whole, Err(ref e) if e.code() == "HOST_WITHHELD"),
        "{whole:?}"
    );
}

#[test]
fn a_rule_refusal_names_the_field_that_witnesses_it() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let refused = act::<Teller, _>(&teller, |w| w.set(north, Account::CREDIT_LIMIT, -1));
    let Err(ref err) = refused else {
        panic!("refused by the rule: {refused:?}");
    };
    let inv = err.invariant().expect("invariant violation");
    assert_eq!(inv.rule(), "bank.credit_floor");
    assert!(
        inv.message().contains("bank.account.credit_limit"),
        "{}",
        inv.message()
    );
    assert_eq!(teller.pin().unwrap().view(north).unwrap().credit_limit, 500);
}
