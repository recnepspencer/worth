use super::*;
use worth_query_host::SnapshotRead;

// A fresh calculation from the authored layout. Check every emitted row,
// every point lookup and a covering scan (including any orphaned postings).
fn check(s: &Session<Shop>, ids: &[Id]) {
    let pin = s.pin().unwrap();
    let stock = pin.row(ids[0]).unwrap();
    let all = SpatialBox::new([-30., -1.], [140., 140.]).unwrap();
    assert_eq!(pin.probe::<Areas>(all).unwrap().len(), ids.len());
    let offsets = if stock.start == 4 {
        [0., 4., 36., 48., 60., 72., 84., 96., 108.]
    } else {
        [10., 0., 42., 54., 66., 78., 90., 102., 114.]
    };
    for &id in ids {
        let row = pin.row(id).unwrap();
        let (b, label) = if row.position == 0 {
            let height = if stock.marker { 2. } else { 1. };
            (
                SpatialBox::new([-20., 0.], [-20. + stock.start as f64, height]).unwrap(),
                stock.start as u64 + 100 * u64::from(stock.marker),
            )
        } else {
            let x = offsets[row.start as usize - 1];
            let b = if stock.marker {
                SpatialBox::new([0.1, x], [0.2, x + 0.1]).unwrap()
            } else {
                area(x)
            };
            (b, row.position + row.end as u64)
        };
        assert_eq!(pin.output::<Place>(id).unwrap(), Some(b));
        assert_eq!(pin.output::<Machine>(id).unwrap(), Some(label));
        let hits = pin.probe::<Areas>(b).unwrap();
        assert_eq!(hits.len(), 1);
        let span = hits[0].decode().unwrap();
        assert_eq!((span.label, span.area), (label, b));
    }
}

fn sequence(workers: usize, seed: usize) -> Vec<Vec<u8>> {
    let disk = RamDisk::new();
    let log = Arc::<TrackWork>::default();
    let mut home = open_shop(&disk, workers, false, log.clone());
    let (mut s, mut ids, _) = start(&home);
    let who = s.principal();
    let track = s.pin().unwrap().row(ids[0]).unwrap().track;
    let mut pages = vec![];
    let (mut wide, mut turn) = (false, false);
    // Rotate the operation order and the crash boundary independently.
    // Rank 9 is added or removed on alternating passes.
    for step in 0..10 {
        let op = (seed + step) % 5;
        let a = 1 + (seed + step) % 6;
        let mut ops = Vec::new();
        let mut insert_nine = false;
        match op {
            0 => {
                wide = !wide;
                ops.push(TimetableOp::SetBookingStart {
                    booking: ids[0],
                    start: if wide { 10 } else { 4 },
                });
            }
            1 => {
                turn = !turn;
                ops.push(TimetableOp::SetBookingMarker {
                    booking: ids[0],
                    marker: turn,
                });
            }
            2 if ids.len() == 9 => {
                insert_nine = true;
                ops.push(booking_op(track, 9, 9, 0, 0.));
            }
            2 => ops.push(TimetableOp::DeleteBooking {
                booking: ids.pop().unwrap(),
            }),
            3 => {
                ops.push(TimetableOp::SetBookingPosition {
                    booking: ids[a],
                    position: a as u64 + 1,
                });
                ops.push(TimetableOp::SetBookingPosition {
                    booking: ids[a + 1],
                    position: a as u64,
                });
                ids.swap(a, a + 1);
            }
            _ => {
                for &id in &ids[1..=2] {
                    ops.push(TimetableOp::SetBookingEnd {
                        booking: id,
                        end: (step + 1) as i64,
                    });
                }
            }
        }
        let (out, receipt) = s
            .observe_publication(|session| session.act(Edit::ops(ops)))
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        if insert_nine {
            ids.push(out.bookings[0]);
        }
        if op == 4 {
            // A retiring image must not survive into a later label-only edit.
            assert_eq!(receipt.derived().dag_waves, 1);
        }
        check(&s, &ids);
        if (step + seed * 2).is_multiple_of(3) {
            // Lose volatile state before the checkpoint, forcing WAL replay.
            disk.crash();
            drop(s);
            drop(home);
            home = open_shop(&disk, workers, false, log.clone());
            s = home.session(who).unwrap();
            check(&s, &ids);
        }
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        pages.push(disk.contents("pages/slots.dat").unwrap());
    }
    drop(s);
    drop(home);
    let home = open_shop(&disk, workers, false, log);
    check(&home.session(who).unwrap(), &ids);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    pages.push(disk.contents("pages/slots.dat").unwrap());
    pages
}

#[test]
fn stock_edits_reordering_and_crashes_preserve_exact_postings_across_worker_counts() {
    for seed in 0..5 {
        let serial = sequence(1, seed);
        let parallel = sequence(4, seed);
        for (step, (a, b)) in serial.iter().zip(&parallel).enumerate() {
            assert!(a == b, "seed {seed}, step {step}");
        }
    }
}
