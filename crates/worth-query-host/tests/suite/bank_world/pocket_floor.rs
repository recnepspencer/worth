//! The same bank with a floor activated. The original signed-measure
//! program remains available for pre-activation and negative read tests.
use super::super::fixture::{clock, grant, text, HOME};
use super::pocket_totals::allocation;
use super::program::*;
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{
    Ability, Acted, CursorKey, Error, GrantTarget, Home, HomeConfig, RamDisk, RamMedia,
    Resolutions, Run, Session, MAIN,
};

worth_program! {
    pub struct Bank;
    name: "bank",
    version: 2,
    entities: [Customer, ClearingHub, Account, SubAccount, Allocation, Regulator, Assessment],
    relations: [Guarantees],
    indexes: [ByCreditLimit, CreditAlias, ByPocket, ByMemo],
    queries: [Dashboard, Accounts],
    rules: [CreditFloor, nonnegative(ByPocket, "bank.pocket_floor")],
    actions: [Teller, Relabel, Draw, Reprice, Reserve],
    producers: [Headroom, HeadroomAnyField],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn session(
    home: &Home<Bank>,
    name: &str,
    scopes: &[worth_query_host::ScopeKey],
    rights: &[Ability],
) -> Session<Bank> {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .unwrap();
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
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    let home = Home::<Bank>::open(RamMedia::new(&RamDisk::new()), config)
        .unwrap()
        .0;
    let teller = session(&home, "teller", &[NORTH, SOUTH, HUB], TELLER);
    (home, teller)
}

struct Pocket {
    owner: EntityRef<Account>,
    credit: EntityRef<Allocation>,
    left: EntityRef<Allocation>,
    right: EntityRef<Allocation>,
}

fn pocket(teller: &Session<Bank>, scope: worth_query_host::ScopeKey, cents: i64) -> Pocket {
    teller
        .act::<Teller, _>(Run::Fresh, teller.principal(), None, |w| {
            w.in_scope(HUB);
            let hub = w.insert(ClearingHub { code: text("CHX") })?;
            w.in_scope(scope);
            let customer = w.insert(Customer {
                name: text("customer"),
            })?;
            let owner = w.insert(account(customer, hub, "account"))?;
            Ok(Pocket {
                owner,
                credit: w.insert(allocation(owner, 7, cents))?,
                left: w.insert(allocation(owner, 7, 0))?,
                right: w.insert(allocation(owner, 7, 0))?,
            })
        })
        .unwrap()
        .executed()
        .unwrap()
        .0
}

fn replace_hold(
    teller: &Session<Bank>,
    hold: EntityRef<Allocation>,
    cents: i64,
) -> Result<Acted<()>, Error> {
    teller.act::<Teller, _>(Run::Fresh, hold.id(), None, |w| {
        w.set(hold, Allocation::USD_CENTS, cents)
    })
}

fn floor<T>(answer: Result<T, Error>) {
    match answer {
        Err(Error::Invariant {
            rule: "bank.pocket_floor",
            message,
        }) => assert_eq!(&*message, "the group total would be negative"),
        Err(e) => panic!("wrong refusal {e:?}"),
        Ok(_) => panic!("overdraft accepted"),
    }
}

fn total(teller: &Session<Bank>, p: &Pocket) -> i128 {
    teller
        .pin()
        .unwrap()
        .group_total::<ByPocket>(p.owner, 7)
        .unwrap()
        .sum()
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
        teller.act::<Teller, _>(Run::Fresh, p.credit.id(), None, |w| {
            w.set(p.credit, Allocation::POCKET, 8)?;
            w.set(p.credit, Allocation::USD_CENTS, 90)
        }),
    );
    floor(teller.act::<Teller, _>(Run::Fresh, p.credit.id(), None, |w| w.delete(p.credit)));
    assert_eq!(total(&teller, &p), 20);
    teller
        .act::<Teller, _>(Run::Fresh, p.credit.id(), None, |w| {
            w.delete(p.credit)?;
            w.delete(p.left)?;
            w.delete(p.right)
        })
        .unwrap();
    assert_eq!(total(&teller, &p), 0);
}

#[test]
fn write_only_twins_never_get_a_balance_oracle_even_on_an_equal_write() {
    for cents in [40, 100] {
        let (home, teller) = bank();
        let p = pocket(&teller, NORTH, cents);
        let blind = session(&home, "blind", &[NORTH], &[Ability::Write]);
        for amount in [0, -60] {
            assert!(matches!(
                replace_hold(&blind, p.left, amount),
                Err(Error::NotFound(_))
            ));
        }
        assert_eq!(total(&teller, &p), i128::from(cents));
        let result = replace_hold(&teller, p.left, -60);
        if cents == 40 {
            floor(result);
        } else {
            result.unwrap();
        }
    }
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
        let choices = Resolutions::new();
        let review = branches.preview_merge(fork, &choices);
        if right == -60 {
            floor(review);
            floor(branches.merge_branch(fork, &choices, None, None));
            assert_eq!(before, teller.pin().unwrap().commit());
            assert_eq!(total(&teller, &p), 40);
        } else {
            branches
                .merge_branch(fork, &choices, Some(review.unwrap().digest()), None)
                .unwrap();
            assert_eq!(total(&teller, &p), 0);
        }
    }
}

#[test]
fn disclosure_twins_hide_a_failing_class_without_masking_a_visible_violation() {
    for hidden in [-60, -40] {
        for visible in [-60, -40] {
            let (home, teller) = bank();
            let reviewer = session(&home, "limited", &[NORTH, HUB], TELLER);
            let north = pocket(&teller, NORTH, 100);
            let south = pocket(&teller, SOUTH, 100);
            let branches = teller.branches();
            let fork = branches.create("other").unwrap();
            branches.switch(fork).unwrap();
            replace_hold(&teller, north.right, visible).unwrap();
            replace_hold(&teller, south.right, hidden).unwrap();
            branches.switch(MAIN).unwrap();
            for p in [&north, &south] {
                replace_hold(&teller, p.left, -60).unwrap();
            }
            let choices = Resolutions::new();
            let review = reviewer.branches().preview_merge(fork, &choices);
            if visible == -60 {
                floor(review);
            } else {
                assert!(review.unwrap().conflicts().is_empty());
            }
            let landed = reviewer.branches().merge_branch(fork, &choices, None, None);
            assert!(landed.is_err() && !matches!(landed, Err(Error::Invariant { .. })));
            assert_eq!(total(&teller, &north), 40);
        }
    }
}

#[test]
fn blind_rivals_retry_against_the_published_pocket() {
    for right in [-60, -40] {
        let (home, teller) = bank();
        let p = pocket(&teller, NORTH, 100);
        let other = home.session(teller.principal()).unwrap();
        let mut attempts = 0;
        let result = teller.act::<Teller, _>(Run::Fresh, p.left.id(), None, |w| {
            attempts += 1;
            w.set(p.left, Allocation::USD_CENTS, -60)?;
            if attempts == 1 {
                replace_hold(&other, p.right, right)?;
            }
            Ok(())
        });
        assert_eq!(attempts, 2);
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
    use worth_query_host::{ChooseField, Side};
    let (_home, teller) = bank();
    let p = pocket(&teller, NORTH, 100);
    let branches = teller.branches();
    let fork = branches.create("other").unwrap();
    branches.switch(fork).unwrap();
    replace_hold(&teller, p.credit, 40).unwrap();
    branches.switch(MAIN).unwrap();
    replace_hold(&teller, p.credit, 90).unwrap();
    replace_hold(&teller, p.left, -60).unwrap();
    let mut choices = Resolutions::new();
    let review = branches.preview_merge(fork, &choices).unwrap();
    assert_eq!(review.field_conflicts().len(), 1);
    choices.choose_field(p.credit, Allocation::USD_CENTS, Side::Source);
    floor(branches.preview_merge(fork, &choices));
    floor(branches.merge_branch(fork, &choices, None, None));
    choices.choose_field(p.credit, Allocation::USD_CENTS, Side::Target);
    let reviewed = branches.preview_merge(fork, &choices).unwrap();
    assert!(reviewed.field_conflicts().is_empty());
    branches
        .merge_branch(fork, &choices, Some(reviewed.digest()), None)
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
    use worth_query_host::{DirectoryMode, EntityId, RunKey};
    const WRITER: &str = "WORTH_POCKET_FLOOR_WRITER";
    let open = |path: &Path, mode| {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        Home::<Bank>::directory(path, mode, config).open().unwrap()
    };
    let keyed = |teller: &Session<Bank>, hold: EntityRef<Allocation>| {
        let run = Run::Keyed {
            key: RunKey::unbounded([7; 32]),
            request: [60; 32],
        };
        teller.act::<Teller, _>(run, hold.id(), None, |w| {
            w.set(hold, Allocation::USD_CENTS, -60)
        })
    };
    if let Some(path) = std::env::var_os(WRITER) {
        let path = Path::new(&path);
        let (home, _) = open(path, DirectoryMode::CreateOnly);
        let teller = session(&home, "teller", &[NORTH, SOUTH, HUB], TELLER);
        let p = pocket(&teller, NORTH, 100);
        fs::write(path.with_extension("row"), p.left.id().to_le_bytes()).unwrap();
        home.checkpoint().unwrap();
        keyed(&teller, p.left).unwrap().executed().unwrap();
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
        let who = home.governance().find_principal(b"teller").unwrap().0;
        let teller = home.session(who).unwrap();
        let pin = teller.pin().unwrap();
        let owner = pin.row(hold).unwrap().account;
        assert_eq!(pin.group_total::<ByPocket>(owner, 7).unwrap().sum(), 40);
        assert!(matches!(
            keyed(&teller, hold).unwrap(),
            Acted::Replayed { .. }
        ));
        floor(replace_hold(&teller, hold, -101));
    });
}

#[test]
fn a_resurrected_hold_must_fit_the_target_balance() {
    use worth_query_host::{ConflictKind, Side};
    let (_home, teller) = bank();
    let p = pocket(&teller, NORTH, 100);
    let branches = teller.branches();
    let fork = branches.create("other").unwrap();
    branches.switch(fork).unwrap();
    replace_hold(&teller, p.right, -60).unwrap();
    branches.switch(MAIN).unwrap();
    teller
        .act::<Teller, _>(Run::Fresh, p.right.id(), None, |w| {
            w.delete(p.right)?;
            w.set(p.left, Allocation::USD_CENTS, -60)
        })
        .unwrap();
    let mut restore = Resolutions::new();
    let mut keep = Resolutions::new();
    let review = branches.preview_merge(fork, &restore).unwrap();
    assert!(!review.conflicts().is_empty());
    for conflict in review.conflicts() {
        assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
        restore.choose(conflict, Side::Source);
        keep.choose(conflict, Side::Target);
    }
    floor(branches.preview_merge(fork, &restore));
    floor(branches.merge_branch(fork, &restore, None, None));
    branches.merge_branch(fork, &keep, None, None).unwrap();
    assert_eq!(total(&teller, &p), 40);
}
