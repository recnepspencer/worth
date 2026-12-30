//! A terminal stage reads only ranked rows and strictly earlier stages.
use super::*;

fn pieces(r: &mut ProducerReads<'_, '_, '_>, track: EntityRef<Track>) {
    let _caught = r.probe_owned::<PieceWindows>(track, &IndexProbe::Stab(Value::Int(10)));
}
fn first_piece(r: &mut ProducerReads<'_, '_, '_>, track: EntityRef<Track>) {
    let _caught = r.probe_owned_first::<PieceStarts>(track, &IndexProbe::succ([Value::Int(0)]));
}
fn near_pieces(r: &mut ProducerReads<'_, '_, '_>, track: EntityRef<Track>) {
    let area = IndexProbe::overlapping(area(0.1)).unwrap();
    let _caught = r.probe_owned::<PieceAreas>(track, &area);
}
fn first_bucket(r: &mut ProducerReads<'_, '_, '_>, track: EntityRef<Track>) {
    let _caught = r.probe_owned_first::<BucketTimes>(track, &IndexProbe::succ([Value::Int(0)]));
}
fn all_buckets(r: &mut ProducerReads<'_, '_, '_>, track: EntityRef<Track>) {
    let _caught = r.probe_owned::<BucketTimes>(track, &IndexProbe::succ([Value::Int(0)]));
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
            arrange(&s, |d| {
                let calendar = 1;
                let track = d.insert(Track { calendar, support })?;
                if populated {
                    d.insert(tile(track, 0, 0.1))?;
                    d.insert(booking(track, 1, 5, 35, 0.1))?;
                }
                Ok(track)
            })
        };
        if let Some(kept) = foreign {
            let hidden = change(1, false).unwrap();
            if !kept {
                arrange(&s, |d| d.delete(hidden)).unwrap();
            }
            assert!(plan.foreign.set(hidden).is_ok());
        }
        let before = s.pin().unwrap().commit();
        let result = change(2, true);
        assert!(
            matches!(&result, Err(Error::ProducerRefused { reason }) if reason.contains("strict predecessor order")),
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

#[test]
fn a_caught_probe_of_a_later_terminal_stage_still_refuses() {
    for attempt in [all_buckets as Attempt, first_bucket] {
        refused(&Plan::staged(), (Writer::Place, attempt));
    }
    for attempt in [pieces as Attempt, first_piece, near_pieces] {
        refused(&Plan::staged(), (Writer::Place, attempt));
    }
}

/// Follows the caps of one piece by link, output, row and back again.
fn walk_caps(
    r: &mut ProducerReads<'_, '_, '_>,
    track: EntityRef<Track>,
) -> Result<Vec<i64>, Unproduced> {
    let mut times = Vec::new();
    let next = IndexProbe::succ([Value::Int(0)]);
    if let Some(piece) = r.probe_owned_first::<PieceStarts>(track, &next)? {
        for cap in r.neighbors::<Capped>(piece)? {
            assert_eq!(r.neighbors_in::<Capped>(cap)?, [piece]);
            times.push(r.field(cap, Cap::TIME)?);
        }
        assert_eq!(r.produced::<Seal, _>(piece)?, Some(times.len() as u64));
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
    let caught: Attempt = |r, track| {
        let _caught = walk_caps(r, track);
    };
    for (writer, attempt) in [(Writer::Roll, legal), (Writer::Seal, caught)] {
        let plan = Plan {
            attempt: Some((writer, attempt)),
            ..Plan::staged()
        };
        let home = tiling(&RamDisk::new(), 1, &plan).unwrap();
        let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let track = track(&s, 1);
        let before = s.pin().unwrap().commit();
        let result = arrange(&s, |d| {
            d.insert(tile(track, 0, 0.1))?;
            d.insert(booking(track, 1, 5, 35, 0.1))
        });
        if writer == Writer::Roll {
            result.unwrap();
            continue;
        }
        assert!(
            matches!(&result, Err(Error::ProducerRefused { reason }) if reason.contains("strict predecessor order")),
            "{writer:?}: {result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}

fn schema_refusal<T>(opened: Result<T, Error>) -> &'static str {
    let Some(Error::Relational(inner)) = opened.err() else {
        panic!("the schema did not refuse the program");
    };
    let worth_relational::Error::Schema(reason) = *inner else {
        panic!("{inner:?}");
    };
    reason
}

#[test]
fn a_writer_on_a_terminal_row_needs_a_strictly_later_stage() {
    let plan = Plan::staged();
    let capped = plan.clone();
    let unstaged = terminals(ranked(&RamDisk::new(), 1, &plan), &plan)
        .produce_rows::<Seal, Piece>(move |r, id, rows| seal(&capped, r, id, rows))
        .open();
    assert_eq!(
        schema_refusal(unstaged),
        "a writer on a terminal row requires a later terminal stage"
    );
}

#[derive(WorthProducer)]
#[worth(producer="loop.forward",evaluation=fresh,output=u64,reads(Piece),required,emits(Cap))]
pub struct Forward;
#[derive(WorthProducer)]
#[worth(producer="loop.back",evaluation=fresh,output=u64,reads(Cap),required,emits(Piece))]
pub struct Back;
#[derive(WorthAction)]
#[worth(action = "loop.edit", writes(Track))]
pub struct Reshape {}
worth_program! {
    pub struct Loop;
    name:"loop",
    entities:[Track,Piece,Cap],
    actions:[Reshape],
    producers:[Forward,Back],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn stages_cannot_order_two_writers_that_emit_each_others_subjects() {
    let opened = Home::<Loop>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_terminal_rows::<Forward, Piece>(|_, _, _| Ok(0))
        .produce_terminal_rows::<Back, Cap>(|_, _, _| Ok(0))
        .open();
    assert!(matches!(opened, Err(Error::ProducerStageCycle)));
}

#[derive(WorthProducer)]
#[worth(producer="loop.pieces",evaluation=fresh,output=u64,reads(Track,Cap),required,emits(Piece))]
pub struct MakePieces;
#[derive(WorthProducer)]
#[worth(producer="loop.caps",evaluation=fresh,output=u64,reads(Track),required,emits(Cap),after(MakePieces))]
pub struct MakeCaps;
worth_program! {
    pub struct Feedback;
    name:"loop.feedback",
    entities:[Track,Piece,Cap],
    actions:[Reshape],
    producers:[MakeCaps,MakePieces],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_explicit_edge_cannot_reverse_an_emitted_table_read() {
    let opened = Home::<Feedback>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_terminal_rows::<MakePieces, Track>(|_, _, _| unreachable!())
        .produce_terminal_rows::<MakeCaps, Track>(|_, _, _| unreachable!())
        .open();
    assert!(matches!(opened, Err(Error::ProducerStageCycle)));
}
