//! What one consumer may touch of an account, field by field: an action
//! declaring two fields writes exactly those, a statement projection
//! reads only its own fields' aspects (never the sensitive tax id), and a
//! draft reads its own writes back, refusing a field its writer may not
//! observe.

use worth_query_decl::Counter;
use worth_query_host::{Ability, Error};

use super::super::fixture::text;
use super::program::{
    act, home, member, open_account, open_hub, Account, AccountSummary, Relabel, Teller, CLERK,
    NORTH, TELLER,
};

#[test]
fn an_action_declaring_two_fields_writes_them() {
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
        let balance = w.field(north, Account::BALANCE)?.unwrap();
        let account = w.row(north)?;
        let label = format!("{} ({})", account.label.as_str(), balance.total());
        w.set(north, Account::LABEL, text(&label))?;
        w.field(north, Account::LABEL)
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
    let label = act::<Teller, _>(&writer, |w| w.field(north, Account::LABEL)).unwrap();
    assert_eq!(label, Some(text("north")));
    let tax_id = act::<Teller, _>(&writer, |w| w.field(north, Account::TAX_ID));
    assert!(
        matches!(tax_id, Err(Error::Withheld { field: "tax_id" })),
        "{tax_id:?}"
    );
    let whole = act::<Teller, _>(&writer, |w| w.row(north).map(drop));
    assert!(matches!(whole, Err(Error::Withheld { .. })), "{whole:?}");
}

#[test]
fn a_rule_refusal_names_the_field_that_witnesses_it() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let refused = act::<Teller, _>(&teller, |w| w.set(north, Account::CREDIT_LIMIT, -1));
    let Err(Error::Invariant { rule, message }) = refused else {
        panic!("refused by the rule: {refused:?}");
    };
    assert_eq!(rule, "bank.credit_floor");
    assert!(message.contains("bank.account.credit_limit"), "{message}");
    assert_eq!(teller.pin().unwrap().view(north).unwrap().credit_limit, 500);
}

#[test]
fn clearing_a_required_field_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/clear_required_field.rs");
}
