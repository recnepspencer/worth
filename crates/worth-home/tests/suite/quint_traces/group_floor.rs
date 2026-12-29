//! Neither teller explicitly reads the balance. The first attempt must lose
//! at publication, then see a named refusal on retry. A legal repair survives reopen.
use super::super::fixture::unbounded_work;
use super::super::fixture::{clock, open, principal};
use super::super::group_summary::{
    floor::{protected, seeded},
    total, PRICE,
};
use super::{int, itf, same_as_committed, string};
use worth_home::CommitOutcome;
use worth_relational::{ConflictReason, Error, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

#[test]
fn pocket_floor_blind_probe_and_recovery() {
    let disk = RamDisk::new();
    let (home, owner, [_, left, right]) = seeded(&disk);
    let mut states = Vec::new();
    let mut record = |home: &worth_home::Home, op: &str, result: &str| {
        states.push(vec![
            ("op", string(op)),
            ("result", string(result)),
            ("sum7", int(total(home, owner, 7).1.try_into().unwrap())),
            ("sum8", int(total(home, owner, 8).1.try_into().unwrap())),
        ]);
    };
    record(&home, "start", "ok");
    let attempt = |row, cents| {
        let mut tx = home.begin(MAIN, Some(principal(1).into())).unwrap();
        tx.put(row, PRICE, vec![Value::Int(cents)]).unwrap();
        tx
    };
    let mut pending = attempt(left, -60);
    pending.stage(&unbounded_work(), |_| Ok(())).unwrap();
    record(&home, "prepare", "ok");
    assert!(home.commit(attempt(right, -60)).is_committed());
    record(&home, "rival", "ok");
    let result = home.commit(pending);
    assert!(
        matches!(
            result,
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "{result:?}"
    );
    record(&home, "publish", "lost");
    let retry = home.commit(attempt(left, -60));
    assert!(
        matches!(
            retry,
            CommitOutcome::ProvenNoEffect(Error::RuleViolated {
                rule: "bank.pocket_floor",
                ..
            })
        ),
        "{retry:?}"
    );
    record(&home, "retry", "floor");
    assert!(home.commit(attempt(left, -40)).is_committed());
    record(&home, "zero", "ok");
    record(&home, "crash", "ok");
    drop(home);
    disk.crash();
    let reopened = open(&disk, protected(), &clock());
    record(&reopened, "recover", "ok");
    same_as_committed(
        "conformance/group_floor.itf.json",
        include_str!("../../../../../proofs/quint/conformance/group_floor.itf.json"),
        &itf(&states),
    );
}
