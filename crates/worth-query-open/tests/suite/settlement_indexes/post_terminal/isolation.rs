//! A staged writer learns nothing from a partition it may not see.
use super::*;
use worth_query_decl::lowering::NoRefusal;

/// What a tile learns when its writer also probes another owner.
fn foreign_view(populated: bool, existing: bool) -> (Vec<u64>, usize) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, plan) = (seen.clone(), Plan::staged());
    let (tiles, capped) = (plan.clone(), plan.clone());
    let home = terminals_with(&plan, move |r, id, rows| {
        let track = r.read_field(id, Tile::TRACK)?;
        let at = r.read_field(id, Tile::START)?;
        tiles.run(Writer::Fill, r, (track, at));
        let result = fill(r, (id, track), rows)?;
        let hidden = *tiles.foreign.get().unwrap();
        if at == 0 && hidden != track {
            let all = r.probe::<PieceWindows>(hidden, 10);
            let next = worth_query_host::OrderedProbe::succ(0);
            let first = r.probe_first::<PieceStarts>(hidden, next);
            let area = area(0.1);
            let near = r.probe::<PieceAreas>(hidden, area);
            let found = [all.is_err(), first.is_err(), near.is_err()];
            log.lock().unwrap().extend(found.map(|n| n as u64));
        }
        Ok(result)
    })
    .bind_row_producer::<Seal>(move |r, id, rows| Ok(seal(&capped, r, id, rows)?))
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "editor", super::super::super::fixture::OWNER);
    let s = home.session(who).unwrap();
    let (own, hidden) = (track(&s, 1), track(&s, 2));
    assert!(plan.foreign.set(hidden).is_ok());
    if populated {
        arrange(&s, [booking_tiling_op(hidden, 1, 5, 20, 0.1)]).unwrap();
    }
    if !existing {
        arrange(&s, [TilingOp::DeleteTrack { track: hidden }]).unwrap();
    }
    let before = s.pin().unwrap().commit();
    let refused = arrange(
        &s,
        [tile_op(own, 0, 0.1), booking_tiling_op(own, 1, 5, 20, 0.1)],
    )
    .unwrap_err();
    crate::suite::fixture::assert_outside_class(&refused);
    assert_eq!(s.pin().unwrap().commit(), before);
    plan.woken();
    if existing {
        arrange(&s, [booking_tiling_op(hidden, 2, 8, 20, 0.1)]).unwrap();
    }
    let wakes = plan.woken();
    let wakes = wakes.iter().filter(|(writer, _)| *writer == Writer::Fill);
    let learned = seen.lock().unwrap().clone();
    (learned, wakes.count())
}

fn terminals_with(
    plan: &Plan,
    fill: impl Fn(
            &mut ProducerReads<'_, Fill>,
            EntityRef<Tile>,
            &mut RowSet<Fill>,
        ) -> Result<Vec<u64>, Unproduced<NoRefusal>>
        + Send
        + Sync
        + 'static,
) -> HomeBuilder<Tiling> {
    ranked(&RamDisk::new(), 1, plan)
        .bind_row_producer::<Cut>(|r, id, rows| {
            let piece = NewPiece {
                booking: r.read_field(id, Span::BOOKING)?,
                start: r.read_field(id, Span::START)?,
                end: r.read_field(id, Span::END)?,
                area: r.read_field(id, Span::AREA)?,
            };
            rows.put(Ordinal(0), piece)?;
            Ok(1)
        })
        .bind_row_producer::<Roll>(|_, _, _| Ok(0))
        .bind_row_producer::<Fill>(fill)
}

#[test]
fn another_owners_pieces_look_the_same_as_an_absent_owner() {
    let absent = foreign_view(false, false);
    assert!(!absent.0.is_empty());
    assert!(absent.0.iter().all(|&found| found == 1));
    assert_eq!(absent.1, 0);
    assert_eq!(foreign_view(false, true), absent);
    assert_eq!(foreign_view(true, true), absent);
    assert_eq!(foreign_view(true, false), absent);
}
