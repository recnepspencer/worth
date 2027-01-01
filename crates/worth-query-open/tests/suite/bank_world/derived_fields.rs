//! Derived fields settle in the commit that changes what they read, and
//! only then: an account's available credit follows its limit and
//! balance, and a relabel evaluates nothing. A sub-account's interest
//! reads its account's rate through the field naming the account, to the
//! cent, so an edit moving it by less than half a cent stops at the field.

use worth_query_decl::lowering::WorthAction;
use worth_query_decl::{Ability, Decimal, EntityRef, Rights};
use worth_query_host::{DerivedReport, Draft, Error, Grant, GrantTarget, Session};

use worth_query_ops::OpsReadExt;

use super::super::fixture::text;
use super::program::{
    account, act_teller, decimal, home, member, open_account, open_hub, Account, Bank, BankOp,
    ClearingHub, Customer, Relabel, RelabelOp, SubAccount, Teller, NORTH, SOUTH, TELLER,
};

#[worth_query_host::action(
    ephemeral,
    name = "bank.check_derived_draft_reads",
    writes(Account, SubAccount)
)]
pub fn check_derived_draft_reads(
    w: &mut Draft<'_, Bank, CheckDerivedDraftReads>,
    customer: EntityRef<Customer>,
    hub: EntityRef<ClearingHub>,
    ada_account: EntityRef<Account>,
) -> Result<(i64, Option<i64>, Decimal, i64), Error> {
    w.in_scope(NORTH);
    let id = w.insert(account(customer, hub, "bo"))?;
    let inserted = w.get_row(id)?.unwrap().available_credit;
    w.set(id, Account::CREDIT_LIMIT, 900)?;
    w.add(id, Account::BALANCE, 50)?;
    let edited = w.read_field(id, Account::AVAILABLE_CREDIT)?;
    let sub = w.insert(SubAccount {
        parent: id,
        principal: decimal("1000"),
        interest: decimal("0"),
    })?;
    w.set(id, Account::RATE, decimal("0.07"))?;
    let interest = w.get_row(sub)?.unwrap().interest;
    w.set(ada_account, Account::CREDIT_LIMIT, 1000)?;
    let stored = w.get_row(ada_account)?.unwrap().available_credit;
    Ok((inserted, edited, interest, stored))
}

/// Runs `A` once and answers what its commit's settlement did.
fn settled<A>(session: &Session<Bank>, action: A) -> DerivedReport
where
    A: worth_query_host::InstalledAction<Bank, Refusal = Error>
        + WorthAction<Basis = worth_query_decl::lowering::Latest>,
    Bank: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
{
    let (_, committed) = session.observe_publication(|s| s.act(action)).unwrap();
    let committed = committed.unwrap();
    committed.derived()
}

fn sub_account(teller: &Session<Bank>, parent: EntityRef<Account>) -> EntityRef<SubAccount> {
    act_teller(
        teller,
        [BankOp::InsertSubAccount {
            parent,
            principal: decimal("1000"),
        }],
    )
    .unwrap()
    .subs[0]
}

#[test]
fn available_credit_follows_its_limit_and_balance_and_nothing_else() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "ada").account;
    let available = || {
        teller
            .pin()
            .unwrap()
            .view(account)
            .unwrap()
            .available_credit
    };
    // Inserted with a placeholder: the commit computed it.
    assert_eq!(available(), 400);

    let report = settled(
        &teller,
        Teller::ops([BankOp::SetAccountCreditLimit {
            account,
            credit_limit: 900,
        }]),
    );
    assert_eq!(available(), 800);
    assert_eq!(report.evaluated, 1, "{report:?}");
    let report = settled(
        &teller,
        Teller::ops([BankOp::AddAccountBalance { account, delta: 50 }]),
    );
    assert_eq!(available(), 750);
    assert_eq!(report.evaluated, 1, "{report:?}");

    let report = settled(
        &teller,
        Relabel::ops([RelabelOp::SetLabel {
            account,
            label: text("ada prime"),
        }]),
    );
    assert_eq!(
        report.evaluated, 0,
        "a relabel reads into no derived field: {report:?}"
    );
    assert_eq!(available(), 750);
}

/// An attempt reads a derived field as its own writes leave what it
/// reads, on a row it creates and on one it edits, through the owner too.
#[test]
fn an_attempt_reads_derived_fields_as_its_writes_leave_them() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let ada = open_account(&teller, NORTH, hub, "ada");
    let read = teller.act_ephemeral(CheckDerivedDraftReads {
        customer: ada.customer,
        hub,
        ada_account: ada.account,
    });
    assert_eq!(read.unwrap(), (400, Some(750), decimal("70.00"), 900));
}

#[test]
fn interest_reads_the_accounts_rate_and_stops_at_the_cent() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "ada").account;
    let sub = sub_account(&teller, account);
    let interest = || teller.pin().unwrap().view(sub).unwrap().interest;
    assert_eq!(interest(), decimal("50.00"));

    // 1000.004 * 0.05 = 50.0002, to the cent 50.00: evaluated, unchanged.
    let report = settled(
        &teller,
        Teller::ops([BankOp::SetSubAccountPrincipal {
            sub,
            principal: decimal("1000.004"),
        }]),
    );
    assert_eq!((report.evaluated, report.cut_off), (1, 1), "{report:?}");
    assert_eq!(interest(), decimal("50.00"));

    // The account's rate is read across the class, through `parent`.
    let report = settled(
        &teller,
        Teller::ops([BankOp::SetAccountRate {
            account,
            rate: decimal("0.06"),
        }]),
    );
    assert_eq!(interest(), decimal("60.00"));
    assert_eq!((report.evaluated, report.cut_off), (1, 0), "{report:?}");

    // Its account's label is no operand of the interest, nor of the
    // account's own derived field.
    let report = settled(
        &teller,
        Relabel::ops([RelabelOp::SetLabel {
            account,
            label: text("ada two"),
        }]),
    );
    assert_eq!(report.evaluated, 0, "{report:?}");
}

/// What a reader granted only `ada`'s account observes, in a world where
/// another bank's hidden account accrues at `hidden_rate`.
fn observed_by_ada(hidden_rate: &str) -> Vec<String> {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let ada = open_account(&teller, NORTH, hub, "ada").account;
    let bea = open_account(&teller, SOUTH, hub, "bea").account;
    let (mine, _) = (sub_account(&teller, ada), sub_account(&teller, bea));
    let before = teller.pin().unwrap().commit();
    let (_, receipt) = teller
        .observe_publication(|session| {
            session.act(Teller::ops([BankOp::SetAccountRate {
                account: bea,
                rate: decimal(hidden_rate),
            }]))
        })
        .unwrap();
    assert_eq!(receipt.is_some(), hidden_rate != "0.05");
    assert_eq!(teller.pin().unwrap().commit() != before, receipt.is_some());
    let reader = member(&home, "reader", &[]);
    let id = worth_query_host::grant_named(b"reader@ada");
    let read = Rights::of(&[Ability::Read]);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            id,
            reader.principal(),
            read,
            GrantTarget::Entity(ada.id()),
        ))
    })
    .unwrap();
    let pin = reader.pin().unwrap();
    let row = pin.view(mine).unwrap();
    let account = pin.view(ada).unwrap();
    let south = pin.partition::<SubAccount>(SOUTH).unwrap().len();
    vec![
        row.interest.to_string(),
        account.available_credit.to_string(),
        format!("{south} {}", pin.exists(bea).unwrap()),
    ]
}

#[test]
fn a_derived_value_never_carries_what_a_hidden_row_holds() {
    assert_eq!(observed_by_ada("0.05"), observed_by_ada("0.25"));
    assert_eq!(observed_by_ada("0.05")[0], decimal("50.00").to_string());
}
