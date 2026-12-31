//! A track elects one booking without depending on the rest of its ties.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthIndex)]
#[worth(name="booking.starts",on=Booking,ordered(start))]
pub struct ByStart;
#[derive(WorthProducer)]
#[worth(name="booking.elect", subject = Track, output=u64, reads(Booking::TRACK), probes(ByStart))]
pub struct Elect;

worth_program! {
    pub struct Schedule;
    name:"booking",



    declare: [ByStart, Track,Booking, Elect, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn election(predecessor: bool, workers: usize, tracks: u64) -> Vec<u8> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let open = || {
        let calls = calls.clone();
        let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
        worth_query_open::HomeBuilder::<Schedule>::new(
            RamMedia::new(&disk),
            config().workers(policy),
        )
        .bind_producer::<Elect>(move |reads, track| {
            let probe = if predecessor {
                worth_query_decl::lowering::OrderedProbe::pred(20).bounded_below(10)
            } else {
                worth_query_decl::lowering::OrderedProbe::succ(0).bounded_above(10)
            };
            let hit = reads.probe_first::<ByStart>(track, probe)?;
            let winner = hit.map_or(0, |row| row.id().slot());
            calls.lock().unwrap().push(winner);
            Ok(winner)
        })
        .open()
        .unwrap()
        .0
    };
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    // Exercise both the inline checkpoint and the reverse posting tree.
    for support in 2..=tracks {
        ops.push(TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support,
        });
    }
    for rank in 1..=8 {
        ops.push(booking_on_op(0, rank, 30, 40, 0.1));
    }
    let (out, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let (track, mut rows) = (out.tracks[0], out.bookings);
    rows.sort_unstable_by_key(|row| row.id());
    let slot = |i: usize| rows[i].id().slot();
    let answer = |s: &Session<Schedule>| s.pin().unwrap().output::<Elect>(track).unwrap().unwrap();
    let take = || std::mem::take(&mut *calls.lock().unwrap());
    assert_eq!(take(), vec![0; tracks as usize]);
    assert_eq!(answer(&s), 0);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    let change = |indices: &[usize], time| {
        let ops = indices
            .iter()
            .map(|&i| TimetableOp::SetBookingStart {
                booking: rows[i],
                start: time,
            })
            .collect();
        s.act(Run::fresh(Edit::ops(ops)))
            .and_then(Acted::executed)
            .unwrap();
    };
    change(&[0], if predecessor { 20 } else { 0 });
    change(&[1], if predecessor { 9 } else { 11 });
    assert!(take().is_empty());
    change(&[2, 3, 4, 5, 6], 10);
    assert_eq!(take(), [slot(2)]);
    assert_eq!(answer(&s), slot(2));
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let pages = disk.contents("pages/slots.dat").unwrap();
    drop(s);
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    let move_row = |i: usize, time| {
        s.act(Run::fresh(Edit::one(TimetableOp::SetBookingStart {
            booking: rows[i],
            start: time,
        })))
        .and_then(Acted::executed)
        .unwrap();
    };
    move_row(7, 10);
    assert!(take().is_empty());
    s.act(Run::fresh(Edit::one(TimetableOp::DeleteBooking {
        booking: rows[6],
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert!(take().is_empty());
    assert_eq!(answer(&s), slot(2));
    move_row(1, 10);
    assert_eq!(take(), [slot(1)]);
    assert_eq!(answer(&s), slot(1));
    s.act(Run::fresh(Edit::one(TimetableOp::DeleteBooking {
        booking: rows[1],
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(take(), [slot(2)]);
    assert_eq!(answer(&s), slot(2));
    move_row(7, if predecessor { 15 } else { 5 });
    assert_eq!(take(), [slot(7)]);
    assert_eq!(answer(&s), slot(7));
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), slot(2));
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), slot(7));
    pages
}

#[test]
fn empty_gaps_and_minimum_ties_wake_only_for_better_or_removed_winners() {
    for predecessor in [false, true] {
        for tracks in [1, 12] {
            assert!(election(predecessor, 1, tracks) == election(predecessor, 8, tracks));
        }
    }
}
