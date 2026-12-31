//! A fee the bank's staff write as a formula: its source is an ordinary
//! cell that branches and merges, and its value settles in the commit
//! that writes it or anything it reads. A formula that does not admit
//! over the account refuses the write, naming where, and leaves the
//! branch as it was.

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::EntityRef;
use worth_query_host::{Home, Session, SnapshotRead, MAIN};
use worth_query_ops::PinnedSnapshotOpsExt;

use super::program::{
    act_teller, decimal, home, member, merge, open_account, open_hub, Account, Bank, BankOp, NORTH,
    TELLER,
};

fn fee(
    session: &Session<Bank>,
    account: EntityRef<Account>,
) -> Disclosed<worth_query_decl::Decimal> {
    session
        .pin()
        .unwrap()
        .formula_value(account, Account::FEE)
        .unwrap()
}

fn opened() -> (Home<Bank>, Session<Bank>, EntityRef<Account>) {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "ada").account;
    (home, teller, account)
}

#[test]
fn a_formula_settles_with_its_write_and_with_what_it_reads() {
    let (_home, teller, account) = opened();
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("0")));
    act_teller(
        &teller,
        [BankOp::SetAccountFee {
            account,
            source: worth_query_decl::BoundedString::new(r#"=rate * decimal("100")"#).unwrap(),
        }],
    )
    .unwrap();
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("5.00")));
    act_teller(
        &teller,
        [BankOp::SetAccountRate {
            account,
            rate: decimal("0.07"),
        }],
    )
    .unwrap();
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("7.00")));
    let pin = teller.pin().unwrap();
    let budget = worth_query_ops::CausalBudget {
        max_depth: 1,
        max_nodes: 1,
    };
    let tree = pin
        .why_derived(account, Account::FEE, budget)
        .unwrap()
        .unwrap();
    let fee = (account.id(), Account::FEE.id());
    assert_eq!(tree.edges, [(fee, (account.id(), Account::RATE.id()))]);
    assert!(!tree.truncated);
    let source = teller.pin().unwrap().view(account).unwrap().fee;
    assert_eq!(source.source(), r#"=rate * decimal("100")"#);
}

/// The refusal writing `source` meets, and that the branch kept its fee.
fn refused(source: &str) -> (Option<(u32, u32)>, String) {
    let (_home, teller, account) = opened();
    let head = teller.pin().unwrap().commit();
    let error = act_teller(
        &teller,
        [BankOp::SetAccountFee {
            account,
            source: worth_query_decl::BoundedString::new(source).unwrap(),
        }],
    );
    assert_eq!(
        teller.pin().unwrap().commit(),
        head,
        "{source}: the branch moved"
    );
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("0")));
    match error {
        Err(ref err)
            if err
                .formula()
                .is_some_and(|f| f.entity() == "bank.account" && f.field() == "fee") =>
        {
            let f = err.formula().unwrap();
            (f.span(), f.reason().to_owned())
        }
        other => panic!("{source}: {other:?}"),
    }
}

#[test]
fn a_formula_that_does_not_admit_is_refused_where_it_fails() {
    // Spans are byte offsets into the source as written, `=` included.
    let (span, _) = refused("=rate * nope");
    assert_eq!(span, Some((8, 12)), "the unknown field");
    let (span, _) = refused("=rate *");
    assert!(span.is_some(), "a syntax error names where");
    let (_, reason) = refused("=label");
    assert!(
        reason.contains("String") || reason.contains("type"),
        "{reason}"
    );
    // `owner` names a customer, which is no co-disclosure owner of an
    // account: it is out of the formula's scope.
    let (span, _) = refused("=owner.name");
    assert_eq!(span.map(|(start, _)| start), Some(1));
    let (_, reason) = refused("");
    assert!(!reason.is_empty());
}

#[test]
fn a_formula_reading_a_stricter_field_or_itself_is_refused() {
    let (_, reason) =
        refused(r#"=decimal("1") + (tax_id == "TX-1" ? decimal("1") : decimal("0"))"#);
    assert!(reason.starts_with("field policy"), "{reason}");
    let (_, reason) = refused("=fee");
    assert!(reason.starts_with("a cycle"), "{reason}");
}

#[test]
fn a_formula_edit_and_an_operand_edit_merge_and_settle() {
    let (_home, teller, account) = opened();
    let fork = teller.branches().create("fee").unwrap();
    teller.branches().switch(fork).unwrap();
    act_teller(
        &teller,
        [BankOp::SetAccountFee {
            account,
            source: worth_query_decl::BoundedString::new(r#"=rate * decimal("200")"#).unwrap(),
        }],
    )
    .unwrap();
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("10.00")));
    teller.branches().switch(MAIN).unwrap();
    act_teller(
        &teller,
        [BankOp::SetAccountRate {
            account,
            rate: decimal("0.10"),
        }],
    )
    .unwrap();
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("0")));
    merge(&teller, fork, None);
    assert_eq!(fee(&teller, account), Disclosed::Present(decimal("20.00")));
}
