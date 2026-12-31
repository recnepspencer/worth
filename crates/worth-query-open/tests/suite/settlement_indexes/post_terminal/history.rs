//! What the staged writers publish, and that only affected ones run again.
use super::Writer::{Cut as CutW, Fill as FillW, Place as PlaceW, Roll as RollW, Seal as SealW};
use super::*;
use worth_query_host::{NameSelection, ResolvedName, SnapshotRead};
use worth_query_ops::OpsReadExt;

/// Each piece's start, with its caps found by link, row and exact name.
fn caps(s: &Session<Tiling>) -> Vec<(i64, Vec<i64>)> {
    let pin = s.pin().unwrap();
    let caps = pin.query(AllCaps).unwrap();
    let caps: Vec<_> = caps
        .rows()
        .iter()
        .map(|row| (row.id().unwrap(), row.decode().unwrap().time))
        .collect();
    for (id, _) in &caps {
        let name = pin.name_of(id.id()).unwrap().unwrap();
        assert_eq!(
            pin.resolve_name(name, NameSelection::Exact).unwrap(),
            ResolvedName::Exact(id.id())
        );
    }
    let pieces = pin.query(Pieces).unwrap();
    let pieces = pieces.rows().iter().map(|row| {
        let piece = row.id().unwrap();
        let owned: Vec<_> = caps
            .iter()
            .filter(|(cap, _)| pin.edge::<Capped>(piece, *cap).unwrap())
            .map(|(_, time)| *time)
            .collect();
        assert_eq!(pin.output::<Seal>(piece).unwrap(), Some(2));
        assert_eq!(pin.output::<Caps>(piece).unwrap(), Some(owned.iter().sum()));
        (row.decode().unwrap().start, owned)
    });
    let pieces: Vec<_> = pieces.collect();
    assert_eq!(caps.len(), pieces.len() * 2);
    pieces
}

fn rolled(s: &Session<Tiling>, track: EntityRef<Track>) -> (i64, u64) {
    let pin = s.pin().unwrap();
    (
        pin.output::<Roll>(track).unwrap().unwrap(),
        pin.output::<Counted>(track).unwrap().unwrap(),
    )
}

fn pages_after_a_journey(workers: usize) -> Vec<u8> {
    let disk = RamDisk::new();
    let plan = Plan::staged();
    let home = tiling(&disk, workers, &plan).unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let track = track(&s, 1);
    let seeded = arrange(
        &s,
        [
            tile_op(track, 0, 0.1),
            tile_op(track, 100, 0.5),
            // Three independent subjects meet in the first tile.
            booking_tiling_op(track, 9, 5, 35, 0.1),
            booking_tiling_op(track, 4, 8, 12, 0.1),
            booking_tiling_op(track, 1, 25, 31, 0.5),
        ],
    )
    .unwrap();
    let tiles = [seeded.tiles[0], seeded.tiles[1]];
    let late = seeded.bookings[2];
    let overlaps = |at: usize| {
        let pin = s.pin().unwrap();
        pin.output::<Fill>(tiles[at]).unwrap().unwrap()
    };
    let first = [(0, 2, 34), (20, 2, 36), (100, 0, 0), (120, 0, 0)];
    assert_eq!(filled(&s), first);
    assert_eq!((overlaps(0), overlaps(1)), (vec![2, 5], vec![1, 0]));
    assert_eq!(rolled(&s, track), (70, 4));
    let all = [(5, vec![5, 35]), (8, vec![8, 12]), (25, vec![25, 31])];
    assert_eq!(caps(&s), all);
    arrange(
        &s,
        [
            TilingOp::SetBookingStart {
                booking: late,
                start: 108,
            },
            TilingOp::SetBookingEnd {
                booking: late,
                end: 112,
            },
        ],
    )
    .unwrap();
    let moved = [(0, 2, 34), (20, 1, 30), (100, 1, 4), (120, 0, 0)];
    assert_eq!(filled(&s), moved);
    assert_eq!((overlaps(0), overlaps(1)), (vec![2, 5], vec![1, 108]));
    assert_eq!(rolled(&s, track), (68, 4));
    arrange(&s, [TilingOp::DeleteBooking { booking: late }]).unwrap();
    assert_eq!(caps(&s), all[..2]);
    assert_eq!(rolled(&s, track), (64, 3));
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(filled(&s), moved);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(filled(&s), first);
    assert_eq!(caps(&s), all);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(filled(&s), moved);
    assert_eq!(rolled(&s, track), (68, 4));
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    disk.contents("pages/slots.dat").unwrap()
}

#[test]
fn later_stages_cap_each_piece_and_fill_buckets_from_every_subject() {
    assert!(pages_after_a_journey(1) == pages_after_a_journey(8));
}

#[test]
fn one_changed_piece_wakes_only_its_own_caps_and_the_tiles_it_touches() {
    let plan = Plan::staged();
    let home = tiling(&RamDisk::new(), 8, &plan).unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (track, other) = (track(&s, 1), track(&s, 2));
    let mut ops = Vec::new();
    for start in [0, 100, 200, 300] {
        ops.push(tile_op(track, start, start as f64));
    }
    ops.push(tile_op(other, 0, 0.0));
    for start in [5, 205, 305] {
        ops.push(booking_tiling_op(
            track,
            start as u64,
            start,
            start + 30,
            0.0,
        ));
    }
    ops.push(booking_tiling_op(track, 1, 105, 135, 100.0));
    ops.push(tile_op(track, 900, 900.0));
    let seeded = arrange(&s, ops).unwrap();
    let (mover, far) = (seeded.bookings[3], seeded.tiles[5]);
    plan.woken();
    // Both ends stay inside the same buckets, whose lengths still change.
    arrange(
        &s,
        [TilingOp::SetBookingEnd {
            booking: mover,
            end: 136,
        }],
    )
    .unwrap();
    let local = [
        (PlaceW, 105),
        (CutW, 105),
        (SealW, 105),
        (FillW, 100),
        (RollW, 0),
    ];
    assert_eq!(plan.woken(), local);
    // The other owner's tile covers the same time and area.
    arrange(&s, [booking_tiling_op(other, 1, 5, 35, 0.0)]).unwrap();
    assert_eq!(
        plan.woken(),
        [(PlaceW, 5), (CutW, 5), (SealW, 5), (FillW, 0), (RollW, 0)]
    );
    // Hits sort by rank, so a reorder reaches the one tile that holds this
    // piece. Its buckets come out equal and stop there.
    arrange(
        &s,
        [TilingOp::SetBookingPosition {
            booking: mover,
            position: 800,
        }],
    )
    .unwrap();
    assert_eq!(plan.woken(), local[..4]);
    // Leaving one tile for another wakes the two, not those between.
    arrange(
        &s,
        [
            TilingOp::SetBookingArea {
                booking: mover,
                area: area(300.0),
            },
            TilingOp::SetBookingStart {
                booking: mover,
                start: 306,
            },
            TilingOp::SetBookingEnd {
                booking: mover,
                end: 334,
            },
        ],
    )
    .unwrap();
    let tiles: Vec<_> = plan
        .woken()
        .into_iter()
        .filter(|(writer, _)| *writer == FillW)
        .collect();
    assert_eq!(tiles, [(FillW, 100), (FillW, 300)]);
    arrange(&s, [TilingOp::DeleteTile { tile: far }]).unwrap();
    assert_eq!(plan.woken(), [(RollW, 0)]);
}

#[test]
fn staged_rows_and_their_gaps_survive_a_checkpoint_and_a_crash() {
    for crash in [false, true] {
        let disk = RamDisk::new();
        let plan = Plan::staged();
        let home = tiling(&disk, 1, &plan).unwrap();
        let who = principal(&home, "editor", EDITOR);
        let s = home.session(who).unwrap();
        let track = track(&s, 1);
        arrange(
            &s,
            [
                tile_op(track, 0, 0.1),
                tile_op(track, 100, 0.5),
                booking_tiling_op(track, 2, 5, 35, 0.1),
            ],
        )
        .unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        // This commit is only in the log.
        arrange(&s, [booking_tiling_op(track, 1, 8, 12, 0.1)]).unwrap();
        let before = (filled(&s), caps(&s), rolled(&s, track));
        assert_eq!(before.2, (64, 3));
        drop(s);
        if crash {
            disk.crash();
        }
        drop(home);
        plan.woken();
        let home = tiling(&disk, 1, &plan).unwrap();
        let s = home.session(who).unwrap();
        assert_eq!((filled(&s), caps(&s), rolled(&s, track)), before);
        assert!(plan.woken().is_empty());
        // The empty tile kept its gap, and the filled one did not wake.
        arrange(&s, [booking_tiling_op(track, 3, 125, 135, 0.5)]).unwrap();
        let woken = plan.woken();
        assert!(woken.contains(&(FillW, 100)) && !woken.contains(&(FillW, 0)));
        assert_eq!(rolled(&s, track), (74, 4));
    }
}
