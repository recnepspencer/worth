//! Durable rows past the budget age out, a bounded step at a time, until
//! the home is within it.

use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

fn budgeted(disk: &RamDisk, ran: &Ran, rows: u64) -> Home<Press> {
    ran.open(
        disk,
        config().memo_budget(MemoBudget::default().durable_rows(rows)),
    )
}

/// `count` plates, each persisted by its own write, the smallest first.
fn persisted(home: &Home<Press>, ran: &Ran, count: i64) -> Vec<Id> {
    let presser = session(home);
    let ids = plates(&presser, count);
    persist(home, &presser.pin().unwrap(), &ids);
    ran.take();
    ids
}

#[test]
fn rows_past_the_durable_budget_retire_oldest_saved_first() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = budgeted(&disk, &ran, 3);
    let ids = persisted(&home, &ran, 8);
    assert_eq!(retire(&home, WHOLE), step(8, 5));
    assert_eq!(
        retire(&home, WHOLE),
        step(3, 0),
        "within budget nothing ages"
    );

    let home: Home<Press> = ran.cold(&disk, home);
    let presser = session(&home);
    assert_eq!(
        weights(&presser.pin().unwrap(), &ids),
        (0..8).collect::<Vec<_>>()
    );
    assert_eq!(ran.take(), [0, 1, 2, 3, 4]);
    assert_eq!(sizes(&presser, &ids), (0..8).collect::<Vec<_>>());
}

#[test]
fn a_superseded_row_retires_before_any_usable_one_ages() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    persisted(&budgeted(&disk, &ran, 4), &ran, 4);
    let budget = MemoBudget::default().durable_rows(4);
    let home: Home<NextPress> = ran.open(&disk, config().memo_budget(budget));
    let presser = session(&home);
    let ids = plates(&presser, 4);
    persist(&home, &presser.pin().unwrap(), &ids);
    assert_eq!(retire(&home, WHOLE), step(8, 4));
    assert_eq!(retire(&home, WHOLE), step(4, 0));
}

#[test]
fn bounded_steps_alone_bring_the_home_to_its_budget_and_no_further() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = budgeted(&disk, &ran, 10);
    persisted(&home, &ran, 60);
    let limits = MemoSweepLimits::new(7, 64);
    let mut steps = Vec::new();
    while steps
        .last()
        .is_none_or(|step: &MemoRetirement| step.more_remaining)
    {
        steps.push(retire(&home, limits));
        assert!(steps.len() <= 20, "the sweep does not settle: {steps:?}");
    }
    assert!(steps.iter().all(|step| step.rows_examined <= 7));
    // The first pass resumes step by step and examines each row once.
    let first: Vec<_> = steps[..9].iter().map(|step| step.rows_examined).collect();
    assert_eq!(first, [7, 7, 7, 7, 7, 7, 7, 7, 4]);
    let retired: usize = steps.iter().map(|step| step.rows_retired).sum();
    assert_eq!(retired, 50, "{steps:?}");
    assert_eq!(retire(&home, WHOLE), step(10, 0));
}

#[test]
fn a_step_costs_the_same_over_ten_times_the_rows() {
    let reads = |rows: i64| {
        let disk = RamDisk::new();
        let ran = Ran::default();
        let home = budgeted(&disk, &ran, 1 << 16);
        persisted(&home, &ran, rows);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let home: Home<Press> = cold(&disk, home);
        let before = worth_query_ops::OpsHome::new(&home).media_counters();
        let step = retire(&home, MemoSweepLimits::new(16, 16));
        assert_eq!((step.rows_examined, step.rows_retired), (16, 0));
        assert!(step.more_remaining);
        let spent = worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before);
        assert_eq!(
            spent.writes, 0,
            "a step that retires nothing writes nothing"
        );
        spent.read_bytes
    };
    let (one, ten) = (reads(100), reads(1000));
    assert!(ten <= one * 2, "{one} bytes over 100 rows, {ten} over 1000");
}

#[test]
fn a_resident_hit_replaces_a_retired_durable_row() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = budgeted(&disk, &ran, 0);
    let ids = persisted(&home, &ran, 1);
    assert_eq!(retire(&home, WHOLE).rows_retired, 1);
    persist(&home, &session(&home).pin().unwrap(), &ids);
    assert!(ran.take().is_empty());
    let home: Home<Press> = ran.cold(&disk, home);
    assert_eq!(weights(&session(&home).pin().unwrap(), &ids), [0]);
    assert!(ran.take().is_empty());
}

#[test]
fn retiring_a_wide_memo_removes_every_input_posting_and_its_output() {
    use worth_query_ops::CausalBudget;
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = budgeted(&disk, &ran, 0);
    let s = session(&home);
    let ids = plates(&s, 761);
    let (output, sources) = ids.split_first().unwrap();
    let rows: Vec<_> = sources.iter().map(|id| id.id()).collect();
    let pin = s.pin().unwrap();
    let asked = Totalling {
        shown_on: *output,
        of: Plates::Sizes(1, 761),
    };
    assert_eq!(
        home.save::<Total>(&pin, asked).unwrap(),
        (1..761).sum::<i64>()
    );
    drop((pin, s));
    home.close().unwrap();
    drop(home);
    let home = budgeted(&disk, &ran, 0);
    let pin = session(&home).pin().unwrap();
    let budget = CausalBudget {
        max_depth: 1,
        max_nodes: 1,
    };
    let inspect = || {
        let start = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .causal_memos;
        let impact = pin
            .impact_many(
                &rows
                    .iter()
                    .map(|&id| (id, Plate::SIZE.id()))
                    .collect::<Vec<_>>(),
                budget,
            )
            .unwrap();
        let why = pin.why_derived(*output, Plate::SIZE, budget).unwrap();
        let visits = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .causal_memos
            - start;
        (impact, why, visits)
    };
    let (impact, why, visits) = inspect();
    assert!(impact
        .iter()
        .all(|r| r.derived == [(output.id(), Plate::SIZE.id())]));
    assert!(why.unwrap().truncated);
    assert_eq!(visits, 2);
    assert_eq!(retire(&home, WHOLE), step(1, 1));
    let (impact, why, visits) = inspect();
    assert!(impact.iter().all(|r| r.derived.is_empty()));
    assert!(why.is_none());
    assert_eq!(visits, 0);
}
