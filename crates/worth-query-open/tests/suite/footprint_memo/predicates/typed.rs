use super::shop::Appraising;
use super::*;
use worth_query_decl::Answer::{Answered, Declined};

const DOWN: TurnedDown = TurnedDown::Because { code: 1 };

fn constant(n: u64) -> Measuring {
    Look::Constant(n).into()
}

#[test]
fn released_typed_descendants_and_resident_hits_survive_reopen() {
    let disk = RamDisk::new();
    let (home, watch) = watched(&disk, config());
    let who = principal(&home, "reader", EDITOR);
    let pin = home.session(who).unwrap().pin().unwrap();
    let (leaf, warm) = (constant(3), constant(2));
    let child = Appraising::Sum(vec![packed(&leaf), packed(&warm)], 0);
    let root = Appraising::Under(packed(&child));
    pin.once::<Measure>(warm.clone()).unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let save = || home.persist::<Appraise>(&pin, &root).unwrap();
    let saved = || {
        watch.hold.during(save, || {
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .memo_stats()
                    .unwrap()
                    .resident,
                1
            );
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .media_counters()
                    .since(&before)
                    .writes,
                0
            );
        })
    };
    // The warm leaf stands and only the other one runs.
    let saved = runs::<_, Measure, _>(&home, &pin, saved);
    assert_eq!(saved, (Answered(6), 1));
    drop(pin);
    home.close().unwrap();
    drop(home);
    drop(watch);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    for (asked, expected) in [(leaf, 3), (warm, 2)] {
        let kept = || pin.once::<Measure>(asked).unwrap();
        assert_eq!(runs::<_, Measure, _>(&home, &pin, kept), (expected, 0));
    }
    for (asked, expected) in [(child, 5), (root, 6)] {
        let kept = || pin.demand::<Appraise>(&asked).unwrap();
        let kept = runs::<_, Appraise, _>(&home, &pin, kept);
        assert_eq!(kept, (Answered(expected), 0));
    }
}

#[test]
fn a_declined_answer_and_all_it_was_given_are_recalled_after_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "reader", EDITOR);
    let leaf = constant(9);
    let inner = Appraising::Declined(1, vec![packed(&leaf)]);
    let root = Appraising::Under(packed(&inner));
    let check = |home: &Home<Shop>, ran: u64| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let ask = || {
            let root = home.persist::<Appraise>(&pin, &root).unwrap();
            let inner = pin.demand::<Appraise>(&inner).unwrap();
            assert_eq!((root, inner), (Answered(0), Declined(DOWN)));
        };
        assert_eq!(runs::<_, Appraise, _>(home, &pin, ask).1, 2 * ran);
        let ask = || pin.once::<Measure>(leaf.clone()).unwrap();
        assert_eq!(runs::<_, Measure, _>(home, &pin, ask), (9, 0));
    };
    check(&home, 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        3
    );
    home.close().unwrap();
    drop(home);
    check(&open(&disk), 0);
}
