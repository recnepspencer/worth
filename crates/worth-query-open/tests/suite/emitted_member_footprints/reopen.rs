//! A checkpoint holds the reader's scheduling image from before its stud
//! changed hands. Replaying the suffix after a cold reopen, with or without
//! history moves, lands the image a home that never closed computes.
use super::super::settlement_indexes::footprint::persistence::checkpoint_parity;
use super::*;
use worth_query_ops::OpsCommittedExt;

/// The page bytes after the hand-over, and how many waves the old and the
/// new publisher, each edited with the reader, then take.
fn handed(replay: bool, undo: bool, redo: bool) -> (Vec<u8>, [usize; 2]) {
    let disk = RamDisk::new();
    let w = setup(&disk, &["a:5=s", "", ""]);
    let stud = w.stud("a");
    w.edit(&[(2, Edit::Host(Some(stud))), (2, Edit::Blind(true))])
        .unwrap();
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    w.edit(&[(0, Edit::Plan(""))]).unwrap();
    w.edit(&[(1, Edit::Plan("a:7=s"))]).unwrap();
    if undo {
        w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    }
    if redo {
        w.s.history().redo(&w.s.branch_head().unwrap()).unwrap();
    }
    let World {
        home,
        s,
        frame,
        members,
    } = w;
    let who = s.principal();
    // Every history record is authored in one incarnation; only then
    // reopen, to replay the whole suffix.
    drop(s);
    let home = if replay {
        drop(home);
        open(&disk)
    } else {
        home
    };
    let s = home.session(who).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let bytes = disk.contents("pages/slots.dat").unwrap();
    let w = World {
        home,
        s,
        frame,
        members,
    };
    let old = w.edit(&[(0, Edit::Plan("z:1=z")), (2, Edit::Bias(10))]);
    let new = w.edit(&[(1, Edit::Plan("a:8=s")), (2, Edit::Bias(20))]);
    (bytes, [old, new].map(|r| r.unwrap().derived().dag_waves))
}

#[test]
fn a_replayed_hand_over_reschedules_its_reader_like_a_home_that_never_closed() {
    for (undo, redo, waves) in [
        (false, false, [1, 2]),
        // Undone, the stud stands nowhere: any earlier member may claim it.
        (true, false, [2, 2]),
        (true, true, [1, 2]),
    ] {
        let (live, warm) = handed(false, undo, redo);
        let (replayed, cold) = handed(true, undo, redo);
        assert_eq!(warm, waves);
        assert_eq!(cold, waves);
        checkpoint_parity(live, replayed);
    }
}
