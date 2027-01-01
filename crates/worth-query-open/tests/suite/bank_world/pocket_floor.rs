//! The same bank with a floor activated. The original signed-measure
//! program remains available for pre-activation and negative read tests.
mod disclosure;
use super::super::fixture::{clock, grant, text, HOME};
use super::program::*;
use crate::suite::bank_world::program::Pockets;
use std::sync::{Arc, Mutex, OnceLock};
use worth_query_decl::{worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{Draft, Error, GrantTarget, Home, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

#[derive(Clone, Default)]
pub struct FloorHooks {
    pub home: Arc<OnceLock<Home<Bank>>>,
    pub actor: Arc<OnceLock<worth_query_decl::EntityId>>,
    pub attempts: Arc<Mutex<usize>>,
}

#[worth_query_host::action(
    name = "bank.floor.blind_rival_hold",
    subject = left,
    writes(Allocation::USD_CENTS),
    with = FloorHooks
)]
pub fn blind_rival_hold(
    w: &mut Draft<'_, Bank, BlindRivalHold>,
    hooks: &FloorHooks,
    left: EntityRef<Allocation>,
    right: EntityRef<Allocation>,
    right_cents: i64,
) -> Result<(), Error> {
    let mut attempts = hooks.attempts.lock().unwrap();
    *attempts += 1;
    let first = *attempts == 1;
    drop(attempts);
    w.set(left, Allocation::USD_CENTS, -60)?;
    if first {
        let other = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.actor.get().unwrap())?;
        replace_hold(&other, right, right_cents)?;
    }
    Ok(())
}

worth_program! {
    pub struct Bank;
    name: "bank",
    version: 2,
    resources: [FloorHooks],
    declare: [
        CreditFloor,
        nonnegative(ByPocket, "bank.pocket_floor"),
        ByCreditLimit,
        CreditAlias,
        Customer,
        ClearingHub,
        Account,
        SubAccount,
        Allocation,
        Regulator,
        Assessment,
        Teller,
        super::program::DailyTeller,
        Relabel,
        Draw,
        Reprice,
        Reserve,
        BlindRivalHold,
        ByPocket,
        ByMemo,
        Dashboard,
        Accounts,
        Headroom,
        HeadroomAnyField,
        Overreach,
        Guarantees,
        BankNotice,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn session(
    home: &Home<Bank>,
    name: &str,
    scopes: &[worth_query_decl::ScopeKey],
    rights: &[Ability],
) -> Session<Bank> {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    for scope in scopes {
        grant(
            home,
            (&format!("{name}@{}", scope.get()), who),
            rights,
            GrantTarget::Scope(*scope),
        );
    }
    grant(
        home,
        (&format!("{name}@main"), who),
        rights,
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

fn bank() -> (Home<Bank>, Session<Bank>) {
    let (home, teller, _) = bank_with_hooks();
    (home, teller)
}

fn bank_with_hooks() -> (Home<Bank>, Session<Bank>, FloorHooks) {
    let hooks = FloorHooks::default();
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key());
    let home = pricing(worth_query_open::HomeBuilder::<Bank>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .provide(hooks.clone())
    .open()
    .unwrap()
    .0;
    let _ = hooks.home.set(home.clone());
    let teller = session(&home, "teller", &[NORTH, SOUTH, HUB], TELLER);
    let _ = hooks.actor.set(teller.principal());
    (home, teller, hooks)
}

struct Pocket {
    owner: EntityRef<Account>,
    credit: EntityRef<Allocation>,
    left: EntityRef<Allocation>,
    right: EntityRef<Allocation>,
}

fn pocket(teller: &Session<Bank>, scope: worth_query_decl::ScopeKey, cents: i64) -> Pocket {
    let hub = teller
        .act(Teller::ops([
            BankOp::InScope { scope: HUB },
            BankOp::InsertHub { code: text("CHX") },
        ]))
        .unwrap()
        .hubs[0];
    let out = teller
        .act(Teller::ops([
            BankOp::InScope { scope },
            BankOp::InsertCustomer {
                name: text("customer"),
            },
            BankOp::InsertAccountOnLastCustomer {
                hub,
                label: text("account"),
                region: text("north"),
                balance: 100,
                credit_limit: 500,
                keyed: None,
            },
            BankOp::InsertAllocationOnLastAccount {
                pocket: 7,
                usd_cents: cents,
            },
            BankOp::InsertAllocationOnLastAccount {
                pocket: 7,
                usd_cents: 0,
            },
            BankOp::InsertAllocationOnLastAccount {
                pocket: 7,
                usd_cents: 0,
            },
        ]))
        .unwrap();
    Pocket {
        owner: out.accounts[0],
        credit: out.allocations[0],
        left: out.allocations[1],
        right: out.allocations[2],
    }
}

fn replace_hold(
    teller: &Session<Bank>,
    hold: EntityRef<Allocation>,
    cents: i64,
) -> Result<BankOut, worth_query_host::Refused> {
    teller.act(Teller::ops([BankOp::SetAllocationCents {
        allocation: hold,
        usd_cents: cents,
    }]))
}

fn floor<T>(answer: Result<T, impl Into<Error>>) {
    match answer.map_err(Into::into) {
        Err(ref e)
            if e.invariant()
                .is_some_and(|v| v.rule() == "bank.pocket_floor") =>
        {
            assert_eq!(
                e.invariant().unwrap().message(),
                "the group total would be negative"
            )
        }
        Err(e) => panic!("wrong refusal {e:?}"),
        Ok(_) => panic!("overdraft accepted"),
    }
}

fn sum(result: worth_query_decl::lowering::Whole<worth_query_decl::ExactSum<i64>>) -> i128 {
    let worth_query_decl::lowering::Whole::Known(s) = result else {
        panic!("missing pocket")
    };
    s.total().unwrap().1
}
fn total(teller: &Session<Bank>, p: &Pocket) -> i128 {
    sum(teller
        .pin()
        .unwrap()
        .reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
            p.owner,
            (7,),
        ))
        .unwrap())
}

#[test]
fn check_limit_refuses_a_blind_overdraft_and_accepts_zero() {
    let (_home, teller) = bank();
    let p = pocket(&teller, NORTH, 100);
    let before = teller.pin().unwrap();
    floor(replace_hold(&teller, p.left, -101));
    assert_eq!(before.commit(), teller.pin().unwrap().commit());
    assert_eq!(total(&teller, &p), 100);
    replace_hold(&teller, p.left, -100).unwrap();
    assert_eq!(total(&teller, &p), 0);
}

#[test]
fn departure_and_last_positive_removal_check_the_old_group() {
    let (_home, teller) = bank();
    let p = pocket(&teller, NORTH, 100);
    replace_hold(&teller, p.left, -80).unwrap();
    floor(
        teller
            .act(Teller::ops([
                BankOp::SetAllocationPocket {
                    allocation: p.credit,
                    pocket: 8,
                },
                BankOp::SetAllocationCents {
                    allocation: p.credit,
                    usd_cents: 90,
                },
            ]))
            .map_err(worth_query_host::Error::from),
    );
    floor(
        teller
            .act(Teller::ops([BankOp::DeleteAllocation {
                allocation: p.credit,
            }]))
            .map_err(worth_query_host::Error::from),
    );
    assert_eq!(total(&teller, &p), 20);
    teller
        .act(Teller::ops([
            BankOp::DeleteAllocation {
                allocation: p.credit,
            },
            BankOp::DeleteAllocation { allocation: p.left },
            BankOp::DeleteAllocation {
                allocation: p.right,
            },
        ]))
        .unwrap();
    assert_eq!(total(&teller, &p), 0);
}

#[test]
fn merged_invariants_decide_the_resolved_holds_once() {
    for right in [-60, -40] {
        let (_home, teller) = bank();
        let p = pocket(&teller, NORTH, 100);
        let branches = teller.branches();
        let fork = branches.create("other").unwrap();
        branches.switch(fork).unwrap();
        replace_hold(&teller, p.right, right).unwrap();
        branches.switch(MAIN).unwrap();
        replace_hold(&teller, p.left, -60).unwrap();
        let before = teller.pin().unwrap().commit();
        let review = branches.review(worth_query_host::ReviewTarget::Merge(fork));
        if right == -60 {
            floor(review);
            floor(branches.merge_branch(fork, None, None));
            assert_eq!(before, teller.pin().unwrap().commit());
            assert_eq!(total(&teller, &p), 40);
        } else {
            branches
                .merge_branch(fork, Some(review.unwrap().digest().unwrap()), None)
                .unwrap();
            assert_eq!(total(&teller, &p), 0);
        }
    }
}

#[test]
fn blind_rivals_retry_against_the_published_pocket() {
    for right in [-60, -40] {
        let (_home, teller, hooks) = bank_with_hooks();
        let p = pocket(&teller, NORTH, 100);
        let result = teller.act(BlindRivalHold {
            left: p.left,
            right: p.right,
            right_cents: right,
        });
        assert_eq!(*hooks.attempts.lock().unwrap(), 2);
        if right == -60 {
            floor(result);
            assert_eq!(total(&teller, &p), 40);
        } else {
            result.unwrap();
            assert_eq!(total(&teller, &p), 0);
        }
    }
}

#[test]
fn resolved_credit_is_checked_before_preview_or_landing() {
    use worth_query_host::Side;
    let (_home, teller) = bank();
    let p = pocket(&teller, NORTH, 100);
    let branches = teller.branches();
    let fork = branches.create("other").unwrap();
    branches.switch(fork).unwrap();
    replace_hold(&teller, p.credit, 40).unwrap();
    branches.switch(MAIN).unwrap();
    replace_hold(&teller, p.credit, 90).unwrap();
    replace_hold(&teller, p.left, -60).unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let mut choices = review.clone_merge().unwrap();
    assert_eq!(
        review
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        1
    );
    choices
        .resolve(
            review
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    floor(choices.digest());
    floor(choices.proposal());
    floor(choices.readiness());
    floor(choices.clone_merge().unwrap().refresh());
    floor(
        branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None),
    );
    choices
        .resolve(
            review
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Target,
        )
        .unwrap();
    let reviewed = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert!(reviewed
        .conflicts()
        .iter()
        .all(|c| !matches!(c, worth_query_host::Conflict::Field { .. })));
    branches
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .unwrap();
    assert_eq!(total(&teller, &p), 30);
}

#[test]
fn cold_reopen_preserves_only_the_lawful_keyed_hold() {
    use super::super::directory_open::in_directory;
    use std::{
        fs,
        path::Path,
        process::{self, Command},
    };
    use worth_query_decl::EntityId;
    use worth_query_host::IdempotencyKey;
    use worth_query_open::DirectoryMode;
    const WRITER: &str = "WORTH_POCKET_FLOOR_WRITER";
    let open = |path: &Path, mode| {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        pricing(worth_query_open::HomeBuilder::<Bank>::directory(
            path, mode, config,
        ))
        .provide(FloorHooks::default())
        .open()
        .unwrap()
    };
    let keyed = |teller: &Session<Bank>, hold: EntityRef<Allocation>| {
        let run = Some(IdempotencyKey::unbounded([7; 32]));
        {
            let request = Teller::ops([BankOp::SetAllocationCents {
                allocation: hold,
                usd_cents: -60,
            }]);
            match run {
                Some(key) => teller.act_keyed(key, request),
                None => teller.act(request),
            }
        }
    };
    if let Some(path) = std::env::var_os(WRITER) {
        let path = Path::new(&path);
        let (home, _) = open(path, DirectoryMode::CreateOnly);
        let teller = session(&home, "teller", &[NORTH, SOUTH, HUB], TELLER);
        let p = pocket(&teller, NORTH, 100);
        fs::write(path.with_extension("row"), p.left.id().to_le_bytes()).unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        keyed(&teller, p.left).unwrap();
        floor(replace_hold(&teller, p.left, -101));
        process::exit(41);
    }
    in_directory("pocket-floor", |path| {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "suite::bank_world::pocket_floor::cold_reopen_preserves_only_the_lawful_keyed_hold",
            ])
            .env(WRITER, path)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(41));
        let hold = EntityRef::<Allocation>::new(EntityId::from_le_bytes(
            fs::read(path.with_extension("row"))
                .unwrap()
                .try_into()
                .unwrap(),
        ))
        .unwrap();
        let (home, report) = open(path, DirectoryMode::ExistingOnly);
        assert!(report.from_checkpoint && report.replayed > 0);
        let who = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"teller")
            .unwrap()
            .0;
        let teller = home.session(who).unwrap();
        let pin = teller.pin().unwrap();
        let owner = pin.row(hold).unwrap().account;
        assert_eq!(
            sum(pin
                .reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
                    owner,
                    (7,)
                ))
                .unwrap()),
            40
        );
        let (_, receipt) = teller.observe_publication(|s| keyed(s, hold)).unwrap();
        assert!(receipt.is_none());
        floor(replace_hold(&teller, hold, -101));
    });
}

#[test]
fn a_resurrected_hold_must_fit_the_target_balance() {
    use worth_query_host::Side;
    let (_home, teller) = bank();
    let p = pocket(&teller, NORTH, 100);
    let branches = teller.branches();
    let fork = branches.create("other").unwrap();
    branches.switch(fork).unwrap();
    replace_hold(&teller, p.right, -60).unwrap();
    branches.switch(MAIN).unwrap();
    teller
        .act(Teller::ops([
            BankOp::DeleteAllocation {
                allocation: p.right,
            },
            BankOp::SetAllocationCents {
                allocation: p.left,
                usd_cents: -60,
            },
        ]))
        .unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let mut restore = review.clone_merge().unwrap();
    let mut keep = review.clone_merge().unwrap();
    assert!(!review.conflicts().is_empty());
    for conflict in review.conflicts() {
        assert!(matches!(
            conflict,
            worth_query_host::Conflict::Delete { .. }
        ));
    }
    for conflict in review
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
    {
        restore.resolve(conflict, Side::Source).unwrap();
        keep.resolve(conflict, Side::Target).unwrap();
    }
    floor(restore.clone_merge().unwrap().refresh());
    floor(
        branches
            .ref_transaction()
            .unwrap()
            .land(restore.clone_merge().unwrap(), None),
    );
    branches
        .ref_transaction()
        .unwrap()
        .land(keep.clone_merge().unwrap(), None)
        .unwrap();
    assert_eq!(total(&teller, &p), 40);
}
