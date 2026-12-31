//! A required producer reads the emitted summary of another owner's
//! definition, and what it places settles into its spatial and ordered
//! indexes in the revision that moved the summary, on every movement.

use super::*;
use worth_query_host::SnapshotRead;

#[test]
fn placed_volumes_and_readiness_settle_with_the_summary_they_follow() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let s = engineer(&home);
    let who = s.principal();
    let assembly = assembly(&s);
    let (bolt, plate, first) = edit(&s, |w| {
        let bolt = define(w, Some(2))?;
        let plate = define(w, None)?;
        let first = instantiate(w, assembly, 1, bolt)?;
        instantiate(w, assembly, 2, plate)?;
        Ok((bolt, plate, first))
    })
    .unwrap();
    // An unsolved definition has no summary, so its occurrence no volume.
    assert_eq!(meeting(&s, 0.0, 500.0), [1]);
    assert_eq!(s.pin().unwrap().output::<Place>(first).unwrap(), Some(true));

    // The first summary of a definition reaches the occurrence already there.
    resize(&s, plate, Some(1)).unwrap();
    assert_eq!((placed(&s, true), placed(&s, false)), (vec![1], vec![2]));
    assert_eq!(meeting(&s, 200.5, 1.0), [2]);

    // A grown summary moves the placed volume with it.
    assert!(meeting(&s, 103.0, 1.0).is_empty());
    resize(&s, bolt, Some(5)).unwrap();
    assert_eq!(meeting(&s, 103.0, 1.0), [1]);

    // Another definition's summary replaces it, and a retired one leaves none.
    edit(&s, |w| {
        w.unrelate::<Instantiates>(first, bolt)?;
        w.relate::<Instantiates>(first, plate)
    })
    .unwrap();
    assert_eq!((placed(&s, true), placed(&s, false)), (vec![], vec![1, 2]));
    let retargeted = s.pin().unwrap().commit();
    resize(&s, plate, None).unwrap();
    assert!(meeting(&s, 0.0, 500.0).is_empty());

    // A cold home answers alike, and still follows the summaries.
    drop((s, home));
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    assert!(meeting(&s, 0.0, 500.0).is_empty());
    resize(&s, plate, Some(3)).unwrap();
    assert_eq!(placed(&s, true), [1, 2]);
    s.branches().revert_commit(retargeted).unwrap();
    assert_eq!(
        (meeting(&s, 104.0, 0.5), meeting(&s, 202.0, 0.5)),
        (vec![1], vec![2])
    );
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((s, home));
    disk.crash();
    let s = open(&disk).session(who).unwrap();
    assert_eq!(
        (meeting(&s, 104.0, 0.5), placed(&s, true)),
        (vec![1], vec![1, 2])
    );
}

#[test]
fn a_reader_of_a_summary_never_judges_the_one_being_replaced() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let s = engineer(&home);
    let who = s.principal();
    let assembly = assembly(&s);
    // One commit writes every row of the chain, its last reader first.
    let (bolt, sheet) = edit(&s, |w| {
        let sheet = w.in_scope(SCOPE).insert(Sheet { ready: 1 })?;
        let bolt = define(w, Some(2))?;
        let occurrence = instantiate(w, assembly, 1, bolt)?;
        w.relate::<Shows>(sheet, occurrence)?;
        Ok((bolt, sheet))
    })
    .unwrap();
    let drawn = |s: &Session<Fleet>| s.pin().unwrap().output::<Draw>(sheet).unwrap();
    let redraw = |s: &Session<Fleet>, size, ready| {
        edit(s, |w| {
            w.set(sheet, Sheet::READY, ready)?;
            w.set(bolt, Definition::SIZE, Some(size))
        })
    };
    // The sheet agrees with the summary each commit settles, and with none
    // that it replaces.
    for (size, ready) in [(1, 0), (4, 1), (1, 0), (3, 1)] {
        redraw(&s, size, ready).unwrap();
        assert_eq!(drawn(&s), Some(ready == 1));
    }
    // Where either end of the chain fails, none of it moves.
    let before = s.pin().unwrap().commit();
    for (size, author) in [(0, Solve::PRODUCER.name()), (1, Draw::PRODUCER.name())] {
        let refused = resize(&s, bolt, Some(size)).unwrap_err();
        assert!(
            matches!(&refused, __e if __e.producer_refusal_meta().map(|(p, _)| p) == Some(author)),
            "{refused:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
        assert_eq!((drawn(&s), meeting(&s, 102.0, 0.5)), (Some(true), vec![1]));
    }
    drop((s, home));
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    redraw(&s, 1, 0).unwrap();
    assert_eq!((drawn(&s), placed(&s, false)), (Some(false), vec![1]));
}

#[test]
fn a_merge_places_occurrences_by_the_summary_it_brings() {
    let home = open(&RamDisk::new());
    let s = engineer(&home);
    let assembly = assembly(&s);
    let bolt = edit(&s, |w| define(w, Some(2))).unwrap();
    let fork = s.branches().create("resized").unwrap();
    s.branches().switch(fork).unwrap();
    resize(&s, bolt, Some(9)).unwrap();
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| instantiate(w, assembly, 1, bolt)).unwrap();
    assert!(meeting(&s, 108.0, 0.5).is_empty());
    // Neither side held the occurrence at the size the merge gives it.
    s.branches().merge_branch(fork, None, None).unwrap();
    assert_eq!(meeting(&s, 108.0, 0.5), [1]);
}
