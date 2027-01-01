use super::*;
use stages::{Add, Amount, CopyAmount, SharedRank, StageAddOp};
use worth_query_host::SnapshotRead;

fn mixed(disk: &RamDisk) -> Home<SharedRank> {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    worth_query_open::HomeBuilder::<SharedRank>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_producer::<Amount>(|r, id| Ok(r.read_field(id, Booking::END)? as u64))
        .bind_producer::<CopyAmount>(|_, _| Ok(0))
        .open()
        .unwrap()
        .0
}

fn barrier(replay: bool, undo: bool, redo: bool) -> Vec<u8> {
    let disk = RamDisk::new();
    let home = mixed(&disk);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let seeded = s
        .act(Add::ops([
            StageAddOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            StageAddOp::InsertBookingOnLastTrack {
                position: 1,
                start: 0,
                end: 10,
                area: area(1.),
            },
            StageAddOp::InsertBookingOnLastTrack {
                position: 3,
                start: 0,
                end: 10,
                area: area(3.),
            },
        ]))
        .unwrap();
    let (track, left, right) = (seeded.tracks[0], seeded.bookings[0], seeded.bookings[1]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let (_, added) = s
        .observe_publication(|session| {
            session.act(Add::ops([StageAddOp::InsertReader {
                track,
                source: left,
                position: 2,
            }]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(added.derived().dag_waves, 1);
    if undo {
        s.history().undo(&s.branch_head().unwrap()).unwrap();
    }
    if redo {
        s.history().redo(&s.branch_head().unwrap()).unwrap();
    }
    // All history records must be authored in the same incarnation.
    // Only then reopen to replay the complete suffix.
    drop(s);
    let home = if replay {
        drop(home);
        mixed(&disk)
    } else {
        home
    };
    let s = home.session(who).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let bytes = disk.contents("pages/slots.dat").unwrap();
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Add::ops([
                StageAddOp::SetBookingEnd {
                    booking: left,
                    end: 11,
                },
                StageAddOp::SetBookingEnd {
                    booking: right,
                    end: 12,
                },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(
        receipt.derived().dag_waves,
        if undo && !redo { 1 } else { 2 }
    );
    assert_eq!(receipt.derived().footprint_updates, 2);
    bytes
}

// Opening the WAL advances the home and main branch incarnations.
// Compare every page byte, including the entire derived header, allowing
// exactly these two increments and the containing manifest's checksum.
pub(crate) fn checkpoint_parity(live: Vec<u8>, mut replay: Vec<u8>) {
    const HEADER: usize = 16;
    const SLOT: usize = worth_store::MAX_PAGE_BYTES + HEADER;
    assert_eq!(live.len(), replay.len());
    let manifest = (live.len() - 1) / SLOT * SLOT;
    // Page header, link framing, column tag, program and layout digests,
    // producer count, declared tables, then the relation inventory.
    let tables = manifest + HEADER + 8 + 8 + 2 * 32 + 8;
    let count = u32::from_le_bytes(live[tables..tables + 4].try_into().unwrap());
    let relations = tables + 4 + count as usize * 4;
    let count = live[relations..relations + 4].try_into().unwrap();
    let home = relations + 4 + 3 * 4 * u32::from_le_bytes(count) as usize;
    // Incarnation, next branch, clock, branch count, branch id, live bit.
    let branch = home + 5 * 8 + 1;
    for at in [home, branch] {
        let number = |bytes: &[u8]| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        assert_eq!(number(&replay), number(&live) + 1);
        replay[at..at + 8].copy_from_slice(&live[at..at + 8]);
    }
    let crc = manifest + 12..manifest + HEADER;
    replay[crc.clone()].copy_from_slice(&live[crc]);
    assert_eq!(live.iter().zip(replay).position(|(a, b)| *a != b), None);
}

#[test]
fn an_opaque_rank_between_disjoint_bookings_survives_replay_and_history_moves() {
    checkpoint_parity(barrier(false, false, false), barrier(true, false, false));
    checkpoint_parity(barrier(false, true, false), barrier(true, true, false));
    checkpoint_parity(barrier(false, true, true), barrier(true, true, true));
}

fn intervals(disk: &RamDisk) -> Home<Model> {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    worth_query_open::HomeBuilder::<Model>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::START, 1, |x| Footprint::Interval {
            low: x,
            high: if x > 10 { 10 } else { x + 1 },
        })
        .bind_row_producer::<Pocket>(|r, id, _| Ok(r.read_field(id, Booking::END)? as u64))
        .open()
        .unwrap()
        .0
}

fn unused_field(cold: bool) -> Vec<u64> {
    let disk = RamDisk::new();
    let home = intervals(&disk);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let seeded = s
        .act(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 1,
                end: 20,
                area: area(1.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start: 6,
                end: 20,
                area: area(6.),
                marker: false,
            },
        ]))
        .unwrap();
    let (left, right) = (seeded.bookings[0], seeded.bookings[1]);
    drop(s);
    let home = if cold {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop(home);
        intervals(&disk)
    } else {
        home
    };
    let s = home.session(who).unwrap();
    let result = s.act(Edit::one(TimetableOp::SetBookingStart {
        booking: left,
        start: 11,
    }));
    assert!(
        matches!(result, Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("inverted footprint interval"))
    );
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::one(TimetableOp::SetBookingStart {
                booking: left,
                start: 5,
            }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(receipt.derived().footprint_updates, 1);
    assert_eq!(receipt.derived().dag_nodes_executed, 0);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = intervals(&disk);
    let s = home.session(who).unwrap();
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::ops(vec![
                // Only the persisted former interval [5,6] reaches [6,7].
                // Both the birth and the next value are disjoint.
                TimetableOp::SetBookingStart {
                    booking: left,
                    start: 1,
                },
                TimetableOp::SetBookingEnd {
                    booking: left,
                    end: 21,
                },
                TimetableOp::SetBookingEnd {
                    booking: right,
                    end: 22,
                },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(receipt.derived().dag_waves, 2);
    assert_eq!(receipt.derived().footprint_updates, 2);
    let pin = s.pin().unwrap();
    [left, right]
        .into_iter()
        .map(|id| pin.output::<Pocket>(id).unwrap().unwrap())
        .collect()
}

#[test]
fn unread_scheduling_fields_validate_and_update_on_live_and_cold_heads() {
    let live = unused_field(false);
    assert_eq!(live, [21, 22]);
    assert_eq!(live, unused_field(true));
}

#[test]
fn forked_box_images_share_pages_beyond_the_manifest_item_budget() {
    let disk = RamDisk::new();
    let counts = Arc::<Counts>::default();
    let home = model(&disk, 8, Mode::Boxes, counts.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for rank in 10..1509 {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: rank as i64,
            end: 2000,
            area: area(rank as f64),
            marker: false,
        });
    }
    ops.push(TimetableOp::InsertBookingOnLastTrack {
        position: 1509,
        start: 1509,
        end: 2000,
        area: area(1509.),
        marker: false,
    });
    let seeded = s.act(Edit::ops(ops)).unwrap();
    let last = *seeded.bookings.last().unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let initial = disk.contents("pages/slots.dat").unwrap().len();
    // Each inline box cost one sequence item and six coordinates.
    // 100 heads * 1,500 images * 7 items exceeds 2^20.
    let mut fork = MAIN;
    for n in 1..100 {
        fork = s.branches().create(&format!("fork-{n}")).unwrap();
    }
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert!(disk.contents("pages/slots.dat").unwrap().len() < initial * 2);
    drop(s);
    drop(home);
    counts.layers.store(0, SeqCst);
    let home = model(&disk, 8, Mode::Boxes, counts.clone());
    let s = home.session(who).unwrap();
    s.branches().switch(fork).unwrap();
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::one(TimetableOp::SetBookingEnd {
                booking: last,
                end: 2001,
            }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(receipt.derived().footprint_updates, 1);
    assert_eq!(counts.layers.load(SeqCst), 1);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    s.branches().switch(MAIN).unwrap();
    assert_eq!(s.pin().unwrap().get_row(last).unwrap().unwrap().end, 2000);
}
