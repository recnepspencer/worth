//! A terminal stage reads only ranked rows and strictly earlier stages.
use super::*;
use worth_query_open::ProducerStop;

fn pieces(r: &mut ProducerReads<'_, AttemptReads>, track: EntityRef<Track>) {
    let _caught = r.probe::<PieceWindows>(track, 10);
}
fn first_piece(r: &mut ProducerReads<'_, AttemptReads>, track: EntityRef<Track>) {
    let _caught = r.probe_first::<PieceStarts>(track, worth_query_host::OrderedProbe::succ(0));
}
fn near_pieces(r: &mut ProducerReads<'_, AttemptReads>, track: EntityRef<Track>) {
    let area = area(0.1);
    let _caught = r.probe::<PieceAreas>(track, area);
}
fn first_bucket(r: &mut ProducerReads<'_, AttemptReads>, track: EntityRef<Track>) {
    let _caught = r.probe_first::<BucketTimes>(track, worth_query_host::OrderedProbe::succ(0));
}
fn all_buckets(r: &mut ProducerReads<'_, AttemptReads>, track: EntityRef<Track>) {
    let _caught = r.probe::<BucketTimes>(track, worth_query_host::OrderedProbe::succ(0));
}

/// The first change that runs `writer` must refuse and publish nothing,
/// whether the probed owner is its own, absent or not disclosed to it.
fn refused(plan: &Plan, (writer, attempt): (Writer, Attempt)) {
    for foreign in [None, Some(false), Some(true)] {
        let plan = Plan {
            attempt: Some((writer, attempt)),
            foreign: Arc::default(),
            ..plan.clone()
        };
        let home = tiling(&RamDisk::new(), 1, &plan).unwrap();
        let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let change = |support, populated: bool| {
            let mut ops = vec![TilingOp::InsertTrack {
                calendar: 1,
                support,
            }];
            if populated {
                ops.push(TilingOp::InsertTileOnLastTrack {
                    start: 0,
                    end: 40,
                    area: area(0.1),
                });
                ops.push(TilingOp::InsertBookingOnLastTrack {
                    position: 1,
                    start: 5,
                    end: 35,
                    area: area(0.1),
                });
            }
            arrange(&s, ops).map(|out| out.tracks[0])
        };
        if let Some(kept) = foreign {
            let hidden = change(1, false).unwrap();
            if !kept {
                arrange(&s, [TilingOp::DeleteTrack { track: hidden }]).unwrap();
            }
            assert!(plan.foreign.set(hidden).is_ok());
        }
        let before = s.pin().unwrap().commit();
        let result = change(2, true);
        assert!(
            matches!(
                &result,
                Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
            "{writer:?} {foreign:?}: {result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}

#[test]
fn a_caught_probe_of_the_same_terminal_stage_still_refuses() {
    let plan = Plan::staged();
    for attempt in [pieces as Attempt, first_piece, near_pieces] {
        refused(&plan, (Writer::Cut, attempt));
    }
    for attempt in [all_buckets as Attempt, first_bucket] {
        refused(&plan, (Writer::Fill, attempt));
    }
}

/// Follows the caps of one piece by link, output, row and back again.
fn walk_caps(
    r: &mut ProducerReads<'_, AttemptReads>,
    track: EntityRef<Track>,
) -> Result<Vec<i64>, ProducerStop> {
    let mut times = Vec::new();
    let next = worth_query_host::OrderedProbe::succ(0);
    if let Some(piece) = r.probe_first::<PieceStarts>(track, next)? {
        for cap in r.outgoing::<Capped>(piece)? {
            assert_eq!(r.incoming::<Capped>(cap)?, [piece]);
            times.push(r.read_field(cap, Cap::TIME)?);
        }
        assert_eq!(r.output::<Seal>(piece)?, Some(times.len() as u64));
    }
    times.sort_unstable();
    Ok(times)
}

#[test]
fn links_and_outputs_follow_the_same_stage_order_as_probes() {
    let legal: Attempt = |r, track| {
        let times = walk_caps(r, track).unwrap();
        assert!(times.is_empty() || times == [5, 35], "{times:?}");
    };
    let plan = Plan {
        attempt: Some((Writer::Roll, legal)),
        ..Plan::staged()
    };
    let home = tiling(&RamDisk::new(), 1, &plan).unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let track = track(&s, 1);
    arrange(
        &s,
        [
            tile_op(track, 0, 0.1),
            booking_tiling_op(track, 1, 5, 35, 0.1),
        ],
    )
    .unwrap();
}

#[derive(WorthProducer)]
#[worth(name="loop.forward", subject = Piece, output=u64, emits(Cap))]
pub struct Forward;
#[derive(WorthProducer)]
#[worth(name="loop.back", subject = Cap, output=u64, emits(Piece), reads(Cap::TIME))]
pub struct Back;
#[worth_query_host::action(name = "loop.edit", writes(Track))]
pub fn reshape(_d: &mut worth_query_host::Draft<'_, Loop, Reshape>) -> Result<(), Error> {
    Ok(())
}
worth_program! {
    pub struct Loop;
    name:"loop",



    declare: [Track,Booking,Piece,Cap, Forward,Back, Reshape],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn stages_cannot_order_two_writers_that_emit_each_others_subjects() {
    {
        let opened =
            worth_query_open::HomeBuilder::<Loop>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_row_producer::<Forward>(|_, _, _| Ok(0))
                .bind_row_producer::<Back>(|_, _, _| Ok(0))
                .open();
        assert!(
            matches!(opened.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::ProducerOrder{ref path,..}) if path.len()==2)
        );
    }
}
