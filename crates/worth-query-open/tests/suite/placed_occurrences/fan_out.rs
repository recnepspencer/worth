//! The cost of one summary is that of the occurrences following it, however
//! many follow others, warm and after a cold open.

use super::*;
use worth_query_ops::ProducerStats;

const PARTS: u64 = 120;

fn cost(home: &Home<Fleet>, run: impl FnOnce()) -> (ProducerStats, ProducerStats) {
    let diagnostics = worth_query_ops::OpsHome::new(home).diagnostics();
    let solve = diagnostics.settlement_stats::<Solve>(None).unwrap();
    let place = diagnostics.settlement_stats::<Place>(None).unwrap();
    run();
    (
        (diagnostics.settlement_stats::<Solve>(None).unwrap())
            .since(solve)
            .unwrap(),
        (diagnostics.settlement_stats::<Place>(None).unwrap())
            .since(place)
            .unwrap(),
    )
}

#[test]
fn one_summary_recomputes_only_the_occurrences_following_it() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let s = engineer(&home);
    let who = s.principal();
    let assembly = assembly(&s);
    // Every part has its own definition but the last two, which share one.
    let parts = edit(&s, |w| {
        let mut parts = Vec::new();
        for number in 1..PARTS {
            let part = define(w, Some(2))?;
            instantiate(w, assembly, number, part)?;
            parts.push(part);
        }
        instantiate(w, assembly, PARTS, parts[parts.len() - 1])?;
        Ok(parts)
    })
    .unwrap();
    let everyone: Vec<_> = (1..=PARTS).collect();
    assert_eq!(placed(&s, true), everyone);

    let one = |s: &Session<Fleet>, home: &Home<Fleet>, size| {
        let (solve, place) = cost(home, || resize(s, parts[40], Some(size)).unwrap());
        assert_eq!(
            (solve.settlement.executions, place.settlement.executions),
            (1, 1)
        );
        assert_eq!(meeting(s, 4100.0 + size as f64 - 0.5, 0.25), [41]);
    };
    one(&s, &home, 30);
    let (solve, place) = cost(&home, || {
        resize(&s, parts[parts.len() - 1], Some(1)).unwrap();
    });
    assert_eq!(
        (solve.settlement.executions, place.settlement.executions),
        (1, 2)
    );
    assert_eq!(placed(&s, false), [PARTS - 1, PARTS]);
    // An input the summary does not carry stops at the definition.
    let (solve, place) = cost(&home, || {
        edit(&s, |w| w.set(parts[7], Definition::RECIPE, 8)).unwrap();
    });
    assert_eq!(
        (solve.settlement.executions, place.settlement.executions),
        (1, 0)
    );

    // The dependencies are the store's: a cold home costs no more.
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((s, home));
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    one(&s, &home, 60);
    assert_eq!(placed(&s, false), [PARTS - 1, PARTS]);
    assert_eq!(placed(&s, true).len() as u64, PARTS - 2);
}
