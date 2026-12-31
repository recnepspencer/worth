//! A memoized risk report reads accounts field by field: declaring the
//! fields it may read limits access. Both declarations record only actual
//! reads, so a relabel leaves both reports valid.

use crate::suite::one_job::{AskOnce, SaveOnce};
use worth_query_decl::lowering::{NoRefusal, WorthRecipe};
use worth_query_decl::EntityRef;
use worth_query_host::PinnedSnapshot;

use super::super::fixture::text;
use super::program::{
    act_teller, home, member, open_account, open_hub, Account, Bank, BankHooks, BankOp, Beyond,
    Headroom, HeadroomAnyField, Overreach, NORTH, TELLER,
};

/// The report over `accounts`, one question per account.
fn report<W: WorthRecipe<Question = EntityRef<Account>, Output = i64, Refusal = NoRefusal>>(
    pinned: &PinnedSnapshot<Bank>,
    accounts: &[EntityRef<Account>],
) -> Vec<i64>
where
    Bank: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Producer, W>,
{
    (accounts.iter())
        .map(|account| pinned.once::<W>(*account).unwrap())
        .collect()
}

#[test]
fn a_field_footprint_memo_is_moved_only_by_its_fields() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let (ada, bea) = (
        open_account(&teller, NORTH, hub, "ada").account,
        open_account(&teller, NORTH, hub, "bea").account,
    );
    let accounts = [ada, bea];
    assert_eq!(
        report::<Headroom>(&teller.pin().unwrap(), &accounts),
        [400, 400]
    );
    assert_eq!(
        report::<HeadroomAnyField>(&teller.pin().unwrap(), &accounts),
        [400, 400]
    );

    act_teller(
        &teller,
        [BankOp::SetAccountLabel {
            account: ada,
            label: text("ada prime"),
        }],
    )
    .unwrap();
    let before = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(
        report::<Headroom>(&teller.pin().unwrap(), &accounts),
        [400, 400]
    );
    let after = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(
        (after.hits - before.hits, after.misses - before.misses),
        (2, 0),
        "a relabel invalidates no reading of a balance-and-limit footprint"
    );
    // The twin observes the same fields without a permission ceiling.
    let before = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    report::<HeadroomAnyField>(&teller.pin().unwrap(), &accounts);
    let after = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(
        (after.hits - before.hits, after.misses - before.misses),
        (2, 0)
    );

    act_teller(
        &teller,
        [BankOp::SetAccountCreditLimit {
            account: bea,
            credit_limit: 900,
        }],
    )
    .unwrap();
    let before = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(
        report::<Headroom>(&teller.pin().unwrap(), &accounts),
        [400, 800]
    );
    let after = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(
        (after.hits - before.hits, after.misses - before.misses),
        (1, 1),
        "a limit change re-runs exactly that account's reading"
    );
    act_teller(
        &teller,
        [BankOp::AddAccountBalance {
            account: ada,
            delta: 50,
        }],
    )
    .unwrap();
    assert_eq!(
        report::<Headroom>(&teller.pin().unwrap(), &accounts),
        [350, 800]
    );
}

#[test]
fn a_field_footprint_memo_reads_nothing_beyond_its_fields() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let ada = open_account(&teller, NORTH, hub, "ada").account;
    let pinned = teller.pin().unwrap();
    let label = pinned.once::<Overreach>(Beyond::Label(ada));
    assert!(
        matches!(label, Err(ref e) if e.code() == "HOST_OUTSIDE_FOOTPRINT"),
        "{label:?}"
    );
    let whole = pinned.once::<Overreach>(Beyond::Whole(ada));
    assert!(
        matches!(whole, Err(ref e) if e.code() == "HOST_OUTSIDE_FOOTPRINT"),
        "{whole:?}"
    );
}

#[test]
fn persisted_headroom_survives_reopen_and_only_reuses_unchanged_disclosed_fields() {
    use super::super::fixture::{clock, HOME};
    use worth_query_host::Home;
    use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

    let disk = RamDisk::new();
    let open = || {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
            RamMedia::new(&disk),
            config,
        ))
        .provide(BankHooks::default())
        .open()
        .unwrap()
        .0
    };
    let home = open();
    let teller = member(&home, "teller", TELLER);
    let who = teller.principal();
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "ada").account;
    let headroom = |home: &Home<Bank>, teller: &worth_query_host::Session<Bank>| {
        let pin = teller.pin().unwrap();
        home.save::<Headroom>(&pin, account).unwrap()
    };
    let result = headroom(&home, &teller);
    assert_eq!(result, 400);
    drop(teller);
    home.close().unwrap();
    drop(home);

    let home = open();
    let teller = home.session(who).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    let stats = |selection| {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<Headroom>(&teller.pin().unwrap(), selection)
            .unwrap()
    };
    let before = stats(Some(&account));
    let all = stats(None);
    for label in ["ada", "renamed"] {
        if label != "ada" {
            act_teller(
                &teller,
                [BankOp::SetAccountLabel {
                    account,
                    label: text(label),
                }],
            )
            .unwrap();
        }
        let result = headroom(&home, &teller);
        assert_eq!(result, 400);
    }
    let hits = stats(Some(&account)).since(before).unwrap();
    assert_eq!(
        (
            hits.settlement.executions,
            hits.memo_hits,
            hits.settlement.footprint_skips
        ),
        (0, 2, 1)
    );
    assert_eq!(stats(None).since(all).unwrap(), hits);
    for limit in [900, 700, 500] {
        act_teller(
            &teller,
            [BankOp::SetAccountCreditLimit {
                account,
                credit_limit: limit,
            }],
        )
        .unwrap();
        let result = headroom(&home, &teller);
        assert_eq!(result, limit - 100);
    }
    // Restoring the initial limit of 500 reuses the reopened variant.
    let changes = stats(Some(&account))
        .since(before)
        .unwrap()
        .since(hits)
        .unwrap();
    assert_eq!(
        (
            changes.settlement.executions,
            changes.memo_misses,
            changes.memo_hits
        ),
        (2, 2, 1)
    );
    let other = home
        .session(super::super::fixture::entrant(&home, "other"))
        .unwrap();
    let hidden = headroom(&home, &other);
    assert_eq!(hidden, 0, "no memo may cross principals");
    let pin = teller.pin().unwrap();
    home.govern(|tx| {
        tx.revoke(
            worth_query_host::GrantTarget::Scope(NORTH),
            worth_query_host::grant_named(b"teller@10"),
        )
    })
    .unwrap();
    let revoked = home.save::<Headroom>(&pin, account).unwrap();
    assert_eq!(revoked, 0, "a retained pin must respect revocation");
}
