//! C1, cross-branch aggregate conservation: two branches each debit one
//! account within its ceiling on their own; whatever lands on the target,
//! by merge or by picking the other branch's debits one at a time, keeps
//! the account within the ceiling (G7), and a combination past it is
//! refused atomically, landing nothing.

use dst_court::{Matrix, Rng, Trace};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, BranchId, CommitId, EntityId, Error, Home, RamDisk, Resolutions, Run, Session, MAIN,
};

use super::super::governed_home::{
    self, administer, administrator, Account, Debit, Edit, Gov, SetClock, CEILING, START,
};
use super::super::matrix_run::run_matrix;

pub const MATRIX: Matrix = Matrix::new("merged_debits_never_exceed_the_account_ceiling", 24, 1);

#[test]
fn merged_debits_never_exceed_the_account_ceiling() {
    run_matrix(&MATRIX, |seed, _, trace| conserve(seed, trace));
}

fn conserve(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let clock = std::sync::Arc::new(SetClock::at(START));
    let home = governed_home::open(&RamDisk::new(), &clock);
    let admin = administrator(&home, MAIN);
    let main = home.session(admin).expect("a session opens");
    let (account, _) = main
        .act::<Edit, _>(Run::Fresh, main.principal(), None, |w| {
            w.insert(Account { label: 1 })
        })
        .and_then(Acted::executed)
        .expect("the account lands");
    let feature = main.branches().create("feature").expect("forks");
    administer(&home, admin, feature);
    let (ours, theirs) = (within_ceiling(&mut rng), within_ceiling(&mut rng));
    trace.op(
        0,
        format!("main debits {ours:?}, feature debits {theirs:?}"),
    );
    let on_main = debit(&home, admin, (MAIN, account), (1, &ours));
    let on_feature = debit(&home, admin, (feature, account), (50, &theirs));
    let before = (
        main.pin().expect("pins").commit(),
        total(&main, &on_main, &on_feature),
    );
    let combined = ours.iter().sum::<i64>() + theirs.iter().sum::<i64>();
    let merged = (main.branches()).merge_branch(feature, &Resolutions::new(), None, None);
    trace.note(format!(
        "combined {combined}: {:?}",
        merged.as_ref().map(drop).map_err(|error| error.spec().code)
    ));
    match combined <= CEILING {
        true => {
            merged.expect("a merge within the ceiling lands");
            assert_eq!(
                total(&main, &on_main, &on_feature),
                combined,
                "every debit landed"
            );
        }
        false => {
            over_ceiling(merged.map(drop));
            let after = (
                main.pin().expect("pins").commit(),
                total(&main, &on_main, &on_feature),
            );
            assert_eq!(after, before, "a refused merge lands nothing");
            pick_one_at_a_time(&main, &on_feature, ours.iter().sum(), trace);
        }
    }
}

/// Picks the feature's debits onto main in order: each lands exactly when
/// the running total stays within the ceiling.
fn pick_one_at_a_time(
    main: &Session<Gov>,
    theirs: &[(EntityRef<Debit>, CommitId, i64)],
    ours: i64,
    trace: &mut Trace,
) {
    let mut running = ours;
    for (debit, commit, amount) in theirs {
        let picked = main.branches().cherry_pick(*commit);
        trace.note(format!(
            "pick {amount} onto {running}: {:?}",
            picked.as_ref().map(drop).map_err(|error| error.spec().code)
        ));
        if running + amount <= CEILING {
            picked.expect("a pick within the ceiling lands");
            running += amount;
        } else {
            over_ceiling(picked.map(drop));
            assert!(
                !main.pin().expect("pins").exists(*debit).expect("reads"),
                "a refused pick lands nothing"
            );
        }
    }
}

/// One to three debits that sum to at most the ceiling.
fn within_ceiling(rng: &mut Rng) -> Vec<i64> {
    let mut left = rng.range(1, CEILING as u64) as i64;
    let mut debits = Vec::new();
    for _ in 0..rng.range(1, 3) {
        let amount = rng.range(1, left.max(1) as u64) as i64;
        debits.push(amount.min(left));
        left -= amount.min(left);
        if left == 0 {
            break;
        }
    }
    debits
}

/// Debits `account` on `branch` once per amount, each in its own commit,
/// slots counting from `first`.
fn debit(
    home: &Home<Gov>,
    admin: EntityId,
    (branch, account): (BranchId, EntityRef<Account>),
    (first, amounts): (u16, &[i64]),
) -> Vec<(EntityRef<Debit>, CommitId, i64)> {
    let session = home.session(admin).expect("a session opens");
    session.branches().switch(branch).expect("switches");
    (amounts.iter().zip(first..))
        .map(|(amount, slot)| {
            let (debit, committed) = session
                .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
                    w.insert_owned(
                        account,
                        Debit {
                            slot,
                            amount: *amount,
                        },
                    )
                })
                .and_then(Acted::executed)
                .expect("a debit within the ceiling lands");
            (debit, committed.commit().expect("commits"), *amount)
        })
        .collect()
}

/// The total of every known debit `session` sees.
fn total(
    session: &Session<Gov>,
    ours: &[(EntityRef<Debit>, CommitId, i64)],
    theirs: &[(EntityRef<Debit>, CommitId, i64)],
) -> i64 {
    (ours.iter().chain(theirs))
        .filter(|(debit, ..)| session.pin().expect("pins").exists(*debit).expect("reads"))
        .map(|(debit, ..)| {
            session
                .pin()
                .expect("pins")
                .get(*debit)
                .expect("reads")
                .amount
        })
        .sum()
}

fn over_ceiling(refused: Result<(), Error>) {
    match refused {
        Err(Error::Invariant { rule, .. }) => assert_eq!(rule, "gov.debit_ceiling"),
        other => panic!("expected the debit ceiling to refuse, got {other:?}"),
    }
}
