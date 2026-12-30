//! A memoized risk report reads accounts field by field: declaring the
//! fields it may read limits access. Both declarations record only actual
//! reads, so a relabel leaves both reports valid.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::{EntityRef, NoRefusal, WorthProducer};
use worth_query_host::{Confined, Disclosed, Error, PinnedSnapshot, Reading};

use super::super::fixture::text;
use super::program::{
    act, home, member, open_account, open_hub, Account, Bank, Headroom, HeadroomAnyField, Teller,
    NORTH, TELLER,
};

/// An account's credit limit less its balance, as the reader is disclosed
/// them, read one field at a time.
fn headroom(reads: &Confined<'_, Bank>, account: EntityRef<Account>) -> Result<i64, Error> {
    let limit = match reads.field(account, Account::CREDIT_LIMIT)? {
        Disclosed::Present(limit) => limit,
        Disclosed::Absent | Disclosed::Withheld => 0,
    };
    let balance = match reads.field(account, Account::BALANCE)? {
        Disclosed::Present(balance) => balance.total(),
        Disclosed::Absent | Disclosed::Withheld => 0,
    };
    Ok(limit - balance)
}

/// The report over `accounts`, one reading per account.
fn report<W: WorthProducer<Output = i64, Refusal = NoRefusal>>(
    pinned: &PinnedSnapshot<Bank>,
    accounts: &[EntityRef<Account>],
) -> Vec<i64>
where
    Bank: worth_query_decl::Declares<worth_query_decl::Producer, W>,
{
    (accounts.iter())
        .map(|account| {
            let rows = [account.id()];
            let reading = Reading::for_rows(b"headroom", &rows);
            pinned
                .ask_once::<W>(reading, |reads, _| Ok(headroom(reads, *account)?))
                .unwrap()
        })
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

    act::<Teller, _>(&teller, |w| w.set(ada, Account::LABEL, text("ada prime"))).unwrap();
    let before = home.memo_stats().unwrap();
    assert_eq!(
        report::<Headroom>(&teller.pin().unwrap(), &accounts),
        [400, 400]
    );
    let after = home.memo_stats().unwrap();
    assert_eq!(
        (after.hits - before.hits, after.misses - before.misses),
        (2, 0),
        "a relabel invalidates no reading of a balance-and-limit footprint"
    );
    // The twin observes the same fields without a permission ceiling.
    let before = home.memo_stats().unwrap();
    report::<HeadroomAnyField>(&teller.pin().unwrap(), &accounts);
    let after = home.memo_stats().unwrap();
    assert_eq!(
        (after.hits - before.hits, after.misses - before.misses),
        (2, 0)
    );

    act::<Teller, _>(&teller, |w| w.set(bea, Account::CREDIT_LIMIT, 900)).unwrap();
    let before = home.memo_stats().unwrap();
    assert_eq!(
        report::<Headroom>(&teller.pin().unwrap(), &accounts),
        [400, 800]
    );
    let after = home.memo_stats().unwrap();
    assert_eq!(
        (after.hits - before.hits, after.misses - before.misses),
        (1, 1),
        "a limit change re-runs exactly that account's reading"
    );
    act::<Teller, _>(&teller, |w| w.add(ada, Account::BALANCE, 50)).unwrap();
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
    let rows = [ada.id()];
    let label = pinned.ask_once::<Headroom>(Reading::for_rows(b"label", &rows), |reads, _| {
        Ok(reads.field(ada, Account::LABEL).map(|_| 0)?)
    });
    assert!(
        matches!(label, Err(Error::OutsideFootprint { .. })),
        "{label:?}"
    );
    let whole = pinned.ask_once::<Headroom>(Reading::for_rows(b"whole", &rows), |reads, _| {
        Ok(reads.view(ada).map(|_| 0)?)
    });
    assert!(
        matches!(whole, Err(Error::OutsideFootprint { .. })),
        "{whole:?}"
    );
}

#[test]
fn persisted_headroom_survives_reopen_and_only_reuses_unchanged_disclosed_fields() {
    use super::super::fixture::{clock, HOME};
    use worth_query_host::{CursorKey, Home, HomeConfig, RamDisk, RamMedia};

    let disk = RamDisk::new();
    let open = || {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        super::program::pricing(Home::<Bank>::builder(RamMedia::new(&disk), config))
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let teller = member(&home, "teller", TELLER);
    let who = teller.principal();
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "ada").account;
    let rows = [account.id()];
    let reading = Reading::for_rows(b"headroom", &rows);
    let result = home
        .save::<Headroom>(&teller.pin().unwrap(), reading, |r, _| {
            Ok(headroom(r, account)?)
        })
        .unwrap();
    assert_eq!(result, 400);
    drop(teller);
    home.close().unwrap();
    drop(home);

    let home = open();
    let teller = home.session(who).unwrap();
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    // The builder's persisted entry must survive a switch to the row constructor.
    let reading = Reading::for_rows(b"headroom", &rows);
    let stats = |selection| {
        home.reading_stats::<Headroom>(&teller.pin().unwrap(), selection)
            .unwrap()
    };
    let before = stats(Some(reading));
    let all = stats(None);
    for label in ["ada", "renamed"] {
        if label != "ada" {
            act::<Teller, _>(&teller, |w| w.set(account, Account::LABEL, text(label))).unwrap();
        }
        let result = home
            .save::<Headroom>(&teller.pin().unwrap(), reading, |_, _| {
                panic!("recomputed unchanged fields")
            })
            .unwrap();
        assert_eq!(result, 400);
    }
    let hits = stats(Some(reading)).since(before).unwrap();
    assert_eq!(
        (hits.executions, hits.memo_hits, hits.footprint_skips),
        (0, 2, 1)
    );
    assert_eq!(stats(None).since(all).unwrap(), hits);
    for limit in [900, 700, 500] {
        act::<Teller, _>(&teller, |w| w.set(account, Account::CREDIT_LIMIT, limit)).unwrap();
        let result = home
            .save::<Headroom>(&teller.pin().unwrap(), reading, |r, _| {
                Ok(headroom(r, account)?)
            })
            .unwrap();
        assert_eq!(result, limit - 100);
    }
    // Restoring the initial limit of 500 reuses the reopened variant.
    let changes = stats(Some(reading))
        .since(before)
        .unwrap()
        .since(hits)
        .unwrap();
    assert_eq!(
        (changes.executions, changes.memo_misses, changes.memo_hits),
        (2, 2, 1)
    );
    let other = home
        .session(super::super::fixture::entrant(&home, "other"))
        .unwrap();
    let hidden = home
        .save::<Headroom>(&other.pin().unwrap(), reading, |r, _| {
            Ok(headroom(r, account)?)
        })
        .unwrap();
    assert_eq!(hidden, 0, "no memo may cross principals");
    let pin = teller.pin().unwrap();
    let governance = home.governance();
    governance
        .revoke(
            worth_query_host::GrantTarget::Scope(NORTH),
            governance.grant_id(b"teller@10"),
        )
        .unwrap();
    let revoked = home
        .save::<Headroom>(&pin, reading, |r, _| Ok(headroom(r, account)?))
        .unwrap();
    assert_eq!(revoked, 0, "a retained pin must respect revocation");
}
