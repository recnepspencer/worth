use super::*;

#[test]
fn nine_full_answers_fit_a_larger_budget_and_the_last_survives_reopen() {
    use super::super::*;
    use worth_query_open::{RamDisk, RamMedia};
    let disk = RamDisk::new();
    let max = worth_relational::MAX_READING_UNITS;
    assert!(MemoBudget::default().reading_units(max + 1).is_none());
    let budget = MemoBudget::default()
        .resident_units(9 * max)
        .reading_units(max)
        .unwrap();
    let home = open_on(RamMedia::new(&disk), config().memo_budget(budget));
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    parts(&editor, 1);
    let units = u64::try_from(max).unwrap();
    let slots = |tag| Count::Slots(10, 10 + units).tagged(tag);
    let pin = editor.pin().unwrap();
    for tag in 0..8 {
        assert_eq!(pin.once::<PartCount>(slots(tag)).unwrap(), 0);
    }
    assert_eq!(home.save::<PartCount>(&pin, slots(8)).unwrap(), 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
        9 * max
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .evictions,
        0
    );
    drop((pin, editor));
    home.close().unwrap();
    drop(home);

    // A narrower admission setting cannot redefine the durable format.
    let narrow = budget.reading_units(max - 1).unwrap();
    let home = open_on(RamMedia::new(&disk), config().memo_budget(narrow));
    let pin = home.session(actor).unwrap().pin().unwrap();
    let ran = |tag| {
        let ask = || home.save::<PartCount>(&pin, slots(tag)).unwrap();
        runs::<_, PartCount, _>(&home, &pin, ask).1
    };
    assert_eq!(ran(8), 0, "lost durable answer");
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert_eq!([ran(9), ran(9)], [1, 1], "nothing wider is admitted");
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
        0
    );
}

#[test]
fn one_graph_and_one_position_force_comparison_then_branch_eviction() {
    use super::super::*;
    use worth_query_open::{RamDisk, RamMedia};
    let budget = MemoBudget::default().graph_retention(NonZeroUsize::MIN, NonZeroUsize::MIN);
    let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ids = parts(&editor, 2);
    let first = editor.pin().unwrap();
    assert_eq!(readings(&home, &first, &ids[..1]), [(0, Memo::Produced)]);
    let change = |n| {
        editor
            .act(Run::fresh(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::SetPartX { part: ids[1], x: n }],
                },
            }))
            .and_then(Acted::executed)
            .unwrap()
    };
    change(3);
    let old = editor.pin().unwrap();
    change(4);
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    let before = diag.reading_stats().compared;
    assert_eq!(readings(&home, &old, &ids[..1]), [(0, Memo::Reused)]);
    assert_eq!(diag.reading_stats().compared - before, 1);
    let branch = editor.branches().create("draft").unwrap();
    let fork = editor
        .pin_at(worth_query_host::PinTarget::Branch(branch))
        .unwrap();
    assert_eq!(readings(&home, &fork, &ids[..1]), [(0, Memo::Produced)]);
    assert_eq!(diag.reading_stats().nodes, 1);
}

#[test]
fn reopening_with_a_different_implicit_page_size_recomputes_a_persisted_query() {
    use super::super::*;
    use worth_query_open::{QueryPolicy, RamDisk, RamMedia};
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let actor = principal(&home, "editor", EDITOR);
    parts(&home.session(actor).unwrap(), 3);
    let read = |home: &Home<Cad>| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        home.save::<PartCount>(&pin, Count::Costly).unwrap()
    };
    assert_eq!(read(&home), 3);
    home.close().unwrap();
    drop(home);
    let policy = QueryPolicy {
        default_page_size: std::num::NonZeroU32::MIN,
        ..Default::default()
    };
    let home = open_on(RamMedia::new(&disk), config().query_policy(policy));
    assert_eq!(read(&home), 1);
}
