use super::program::*;
use crate::suite::fixture::{principal, EDITOR, VIEWER};
use std::sync::Arc;
use worth_query_host::{RamDisk, Reading, SharedOutputs};

#[test]
fn shared_answers_decode_once_per_admission_across_pins_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk, workers(2));
    let who = principal(&home, "editor", EDITOR);
    let viewer = principal(&home, "viewer", VIEWER);
    let s = home.session(who).unwrap();
    let board = Board::new(&s);
    let id = board.ids[4];
    let rows = [id.id()];
    let reading = Reading::for_rows(b"shared", &rows).with_queries();
    let outputs = SharedOutputs::default();
    let pin = s.pin().unwrap();
    let compute = |c: &worth_query_host::Confined<'_, Assembly>| {
        Ok(Handed(
            u64::try_from(c.probe::<Areas>(&region())?.len()).unwrap(),
        ))
    };
    assert_eq!(
        home.produce_persisted::<Handoff>(&pin, reading, compute)
            .unwrap()
            .0,
        1
    );
    DECODES.set(0);
    for _ in 0..8 {
        assert_eq!(pin.produce::<Handoff>(reading, |_| panic!()).unwrap().0, 1);
    }
    assert_eq!(DECODES.get(), 8);
    DECODES.set(0);
    let first = pin
        .produce_shared::<Handoff>(&outputs, reading, |_| panic!())
        .unwrap();
    for _ in 1..8 {
        let hit = s
            .pin()
            .unwrap()
            .produce_shared::<Handoff>(&outputs, reading, |_| panic!())
            .unwrap();
        assert!(Arc::ptr_eq(&first, &hit));
    }
    assert_eq!(DECODES.get(), 1);
    let other = home.session(viewer).unwrap().pin().unwrap();
    assert_eq!(
        other
            .produce_shared::<Handoff>(&outputs, reading, compute)
            .unwrap()
            .0,
        0
    );
    assert_eq!(
        other
            .produce_shared::<Handoff>(&outputs, reading, |_| panic!())
            .unwrap()
            .0,
        0
    );
    drop((pin, other, s));
    home.close().unwrap();
    drop(home);
    let home = open(&disk, workers(2));
    let s = home.session(who).unwrap();
    let old = s.pin().unwrap();
    let reopened = old
        .produce_shared::<Handoff>(&outputs, reading, |_| panic!())
        .unwrap();
    assert!(!Arc::ptr_eq(&first, &reopened));
    assert_eq!(
        worth_query_decl::encode_atomic(&*first).unwrap(),
        worth_query_decl::encode_atomic(&*reopened).unwrap()
    );
    let branch = s.branches().create("trial").unwrap();
    s.branches().switch(branch).unwrap();
    let fork = s
        .pin()
        .unwrap()
        .produce_shared::<Handoff>(&outputs, reading, compute)
        .unwrap();
    assert_eq!(fork.0, first.0);
    assert!(!Arc::ptr_eq(&fork, &reopened));
    s.branches().switch(worth_query_host::MAIN).unwrap();
    board.touch(&s, Kind::Probe);
    let new = s
        .pin()
        .unwrap()
        .produce_shared::<Handoff>(&outputs, reading, compute)
        .unwrap();
    assert_eq!((reopened.0, new.0), (1, 0));
    assert_eq!(
        old.produce_shared::<Handoff>(&outputs, reading, compute)
            .unwrap()
            .0,
        1
    );
}

#[test]
fn prepared_hits_and_completed_misses_keep_sequential_order_and_dependencies() {
    let (_, oracle) = assembly(workers(0));
    let reference = Board::new(&oracle);
    let sequential = || {
        request(&oracle, |ctx| {
            ctx.snapshot()
                .produce::<Report>(report(), |c| reference.fan(c, By::Loop(ctx.work())))
        })
        .unwrap()
    };
    let (home, s) = assembly(workers(4));
    let board = Board::new(&s);
    let actual = |missing: &[usize]| {
        request(&s, |ctx| {
            home.produce_persisted::<Report>(ctx.snapshot(), report(), |c| {
                let work = ctx.work();
                let batch = c.prepare_ordered::<Measure, _>(&board.demands, Demand::reading)?;
                assert_eq!(
                    batch
                        .missing()
                        .map(|(i, d)| {
                            assert_eq!(i, d.at);
                            i
                        })
                        .collect::<Vec<_>>(),
                    missing
                );
                for (i, hit) in batch.hits().iter().enumerate() {
                    assert_eq!(hit.is_some(), !missing.contains(&i));
                }
                let answers = batch.complete_ordered(work, |c, w, d| board.child(c, w, d))?;
                Ok(answers.into_iter().fold(0, |sum, v| sum * 100 + v))
            })
        })
        .unwrap()
    };
    request(&s, |ctx| {
        for i in [0, 2, 4, 6] {
            let d = &board.demands[i];
            ctx.snapshot()
                .produce::<Measure>(d.reading(), |c| board.child(c, ctx.work(), d))?;
        }
        Ok(())
    })
    .unwrap();
    board.runs();
    assert_eq!(actual(&[1, 3, 5, 7]), sequential());
    assert_eq!(board.runs(), [0, 1, 0, 1, 0, 1, 0, 1, 1, 1]);
    board.touch(&s, Kind::Row);
    reference.touch(&oracle, Kind::Row);
    assert_eq!(actual(&[0]), sequential());
    assert_eq!(board.runs(), [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn abandoned_misses_leave_no_flight_or_failed_callback_and_warm_batches_do_no_work() {
    let (home, s) = assembly(workers(2));
    let board = Board::new(&s);
    request(&s, |ctx| {
        ctx.snapshot().produce::<Report>(report(), |c| {
            let demands = &board.demands[..2];
            let prepare = || c.prepare_ordered::<Measure, _>(demands, Demand::reading);
            let before = home.memo_stats()?.misses;
            assert_eq!(prepare()?.missing().count(), 2);
            assert_eq!(home.memo_stats()?.misses, before);
            let cold = prepare()?.complete_ordered(ctx.work(), |c, w, d| board.child(c, w, d))?;
            assert_eq!(home.memo_stats()?.misses, before + 2);
            let warm = prepare()?;
            assert_eq!(warm.missing().count(), 0);
            assert_eq!(cold, warm.complete_ordered(ctx.work(), |_, _, _| panic!())?);
            Ok(cold[0])
        })
    })
    .unwrap();
    assert_eq!(board.runs(), [1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
}
