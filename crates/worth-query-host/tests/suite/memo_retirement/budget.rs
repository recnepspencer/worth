//! Durable rows past the budget age out, a bounded step at a time.

use super::*;

fn budgeted(disk: &RamDisk, rows: u64) -> Home<Press> {
    open(
        disk,
        config().memo_budget(MemoBudget::default().durable_rows(rows)),
    )
}

/// `count` plates, each persisted by its own write, the smallest first.
fn persisted(home: &Home<Press>, ran: &Ran, count: i64) -> Vec<Id> {
    let presser = session(home);
    let ids = plates(&presser, count);
    ran.persist(home, &presser.pin().unwrap(), &ids);
    ran.take();
    ids
}

#[test]
fn rows_past_the_durable_budget_retire_oldest_saved_first() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = budgeted(&disk, 3);
    let ids = persisted(&home, &ran, 8);
    assert_eq!(retire(&home, WHOLE), step(8, 5));
    assert_eq!(
        retire(&home, WHOLE),
        step(3, 0),
        "within budget nothing ages"
    );

    let home: Home<Press> = cold(&disk, home);
    let presser = session(&home);
    assert_eq!(
        ran.weights(&presser.pin().unwrap(), &ids),
        (0..8).collect::<Vec<_>>()
    );
    assert_eq!(ran.take(), [0, 1, 2, 3, 4]);
    assert_eq!(sizes(&presser, &ids), (0..8).collect::<Vec<_>>());
}

#[test]
fn a_superseded_row_retires_before_any_usable_one_ages() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    persisted(&budgeted(&disk, 4), &ran, 4);
    let budget = MemoBudget::default().durable_rows(4);
    let home: Home<NextPress> = open(&disk, config().memo_budget(budget));
    let presser = session(&home);
    let ids = plates(&presser, 4);
    ran.persist(&home, &presser.pin().unwrap(), &ids);
    assert_eq!(retire(&home, WHOLE), step(8, 4));
    assert_eq!(retire(&home, WHOLE), step(4, 0));
}

#[test]
fn each_step_examines_its_limit_and_the_next_resumes_until_the_budget_holds() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = budgeted(&disk, 10);
    persisted(&home, &ran, 60);
    let limits = MemoSweepLimits::new(7, 64);
    let (mut examined, mut retired) = (0, 0);
    loop {
        let step = retire(&home, limits);
        assert!(step.rows_examined <= 7, "{step:?}");
        examined += step.rows_examined;
        retired += step.rows_retired;
        if !step.more_remaining {
            break;
        }
        assert_eq!(step.rows_examined, 7);
        assert!(examined < 60, "a step started over");
    }
    assert_eq!(examined, 60, "one pass examines each row once");
    assert!(retired >= 40, "each step retires its share: {retired}");
    let left = 60 - retired;
    assert!(left >= 10, "never past the budget: {left}");
    assert_eq!(retire(&home, WHOLE), step(left, left - 10));
}

#[test]
fn a_step_costs_the_same_over_ten_times_the_rows() {
    let reads = |rows: i64| {
        let disk = RamDisk::new();
        let home = budgeted(&disk, 1 << 16);
        persisted(&home, &Ran::default(), rows);
        home.checkpoint().unwrap();
        let home: Home<Press> = cold(&disk, home);
        let before = home.media_counters();
        let step = retire(&home, MemoSweepLimits::new(16, 16));
        assert_eq!((step.rows_examined, step.rows_retired), (16, 0));
        assert!(step.more_remaining);
        let spent = home.media_counters().since(&before);
        assert_eq!(
            spent.writes, 0,
            "a step that retires nothing writes nothing"
        );
        spent.read_bytes
    };
    let (one, ten) = (reads(100), reads(1000));
    assert!(ten <= one * 2, "{one} bytes over 100 rows, {ten} over 1000");
}
