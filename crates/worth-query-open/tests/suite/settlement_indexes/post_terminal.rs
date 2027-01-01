//! A booking publishes a ranked span. Once every rank has settled, each
//! span cuts a piece. Later stages cap every piece and sort the pieces of
//! all spans into the fixed buckets of separately authored tiles.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::OnceLock;
use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, WorthRelation,
};
use worth_query_host::Draft;
use worth_query_open::{
    advanced_naming::NamePlan, HomeBuilder, ProducerReads, ProducerStop, RowSet, Unproduced,
};

#[derive(WorthEntity)]
#[worth(name ="tiling.tile",disclosed_with=Track)]
pub struct Tile {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
}

// Preserve the authored occurrence across both stages. Neither the piece's
// emitted id nor its mutable start time identifies a cap's birth.
#[derive(WorthEntity)]
#[worth(name = "tiling.span", disclosed_with = Track, via = track, local_key = Ordinal)]
pub struct Span {
    pub track: EntityRef<Track>,
    #[worth(weak_ref = "authored booking that produced this span")]
    pub booking: EntityRef<Booking>,
    pub start: i64,
    pub end: i64,
    pub label: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name ="tiling.piece",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Piece {
    #[worth(weak_ref = "authored occurrence of this cut")]
    pub booking: EntityRef<Booking>,
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name ="tiling.cap",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Cap {
    pub track: EntityRef<Track>,
    pub time: i64,
}

#[derive(WorthEntity)]
#[worth(name ="tiling.bucket",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Bucket {
    pub track: EntityRef<Track>,
    pub time: i64,
    pub pieces: u64,
    pub length: i64,
}

#[derive(WorthEntity)]
#[worth(name ="tiling.summary",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Summary {
    pub track: EntityRef<Track>,
    pub length: i64,
}

#[derive(WorthRelation)]
#[worth(name ="tiling.capped",from=Piece,to=Cap)]
pub struct Capped;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "tiling.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(WorthNamingScheme)]
#[worth(name ="tiling.names",entity=Cap,role=Role)]
pub struct Names;

#[derive(WorthIndex)]
#[worth(name ="tiling.piece_windows",on=Piece,interval(start,end))]
pub struct PieceWindows;
#[derive(WorthIndex)]
#[worth(name ="tiling.piece_starts",on=Piece,ordered(start))]
pub struct PieceStarts;
#[derive(WorthIndex)]
#[worth(name ="tiling.piece_areas",on=Piece,spatial(area))]
pub struct PieceAreas;
#[derive(WorthIndex)]
#[worth(name ="tiling.bucket_times",on=Bucket,ordered(time))]
pub struct BucketTimes;

#[worth_query_decl::settle_inputs(
    probes(PieceWindows, PieceStarts, PieceAreas, BucketTimes),
    names(Names),
    outgoing(Capped),
    incoming(Capped),
    reads(Cap::TIME),
    uses(Seal)
)]
pub struct AttemptReadsClaims;
type AttemptReads = crate::suite::Unlisted<AttemptReadsClaims>;

#[derive(WorthProducer)]
#[worth(includes(AttemptReads), name ="tiling.place", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, END, POSITION, START, TRACK}))]
pub struct Place;
#[derive(WorthProducer)]
#[worth(includes(AttemptReads), name ="tiling.cut", subject = Span, output=u64, emits(Piece), reads(Span::{AREA, BOOKING, END, START, TRACK}))]
pub struct Cut;
#[derive(WorthProducer)]
#[worth(includes(AttemptReads), name ="tiling.seal", subject = Piece, output=u64, emits(Cap,Capped), reads(Piece::{BOOKING, END, START, TRACK}))]
pub struct Seal;
/// Pieces overlapping the tile, then the first start from its left edge.
#[derive(WorthProducer)]
#[worth(includes(AttemptReads), name ="tiling.fill", subject = Tile, output=Vec<u64>, emits(Bucket), reads(Tile::{AREA, END, START, TRACK}, Piece::{END, START}, Bucket::{LENGTH, PIECES, TIME}), probes(PieceWindows, PieceStarts, PieceAreas))]
pub struct Fill;
#[derive(WorthProducer)]
#[worth(names(Names), includes(AttemptReads), name ="tiling.roll", subject = Track, output=i64, uses(Seal), outgoing(Capped), incoming(Capped), emits(Summary), reads(Piece::{BOOKING, END, START, TRACK}, Cap::TIME, Bucket::{LENGTH, TIME}), probes(BucketTimes, PieceStarts))]
pub struct Roll;
#[derive(WorthProducer)]
#[worth(name ="tiling.caps", subject = Piece, output=i64, reads(Cap::TIME), outgoing(Capped))]
pub struct Caps;
#[derive(WorthProducer)]
#[worth(name ="tiling.counted", subject = Track, output=u64, reads(Bucket::{PIECES, TIME}), probes(BucketTimes))]
pub struct Counted;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "tiling.op")]
#[repr(u8)]
pub enum TilingOp {
    InsertTrack {
        calendar: u64,
        support: u64,
    } = 1,
    DeleteTrack {
        track: EntityRef<Track>,
    } = 2,
    InsertTile {
        track: EntityRef<Track>,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
    } = 3,
    InsertTileOnLastTrack {
        start: i64,
        end: i64,
        area: SpatialBox<2>,
    } = 4,
    DeleteTile {
        tile: EntityRef<Tile>,
    } = 5,
    SetTileStart {
        tile: EntityRef<Tile>,
        start: i64,
    } = 6,
    InsertBooking {
        track: EntityRef<Track>,
        position: u64,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
    } = 7,
    InsertBookingOnLastTrack {
        position: u64,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
    } = 8,
    SetBookingStart {
        booking: EntityRef<Booking>,
        start: i64,
    } = 9,
    SetBookingEnd {
        booking: EntityRef<Booking>,
        end: i64,
    } = 10,
    SetBookingPosition {
        booking: EntityRef<Booking>,
        position: u64,
    } = 11,
    SetBookingArea {
        booking: EntityRef<Booking>,
        area: SpatialBox<2>,
    } = 12,
    DeleteBooking {
        booking: EntityRef<Booking>,
    } = 13,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.tiling_out",version=1,life=owner)]
pub struct TilingOut {
    pub tracks: worth_query_decl::BoundedVec<EntityRef<Track>, 4096>,
    pub tiles: worth_query_decl::BoundedVec<EntityRef<Tile>, 4096>,
    pub bookings: worth_query_decl::BoundedVec<EntityRef<Booking>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "tiling.arrange", writes(Booking, Track, Tile))]
pub struct Arrange {
    pub ops: worth_query_decl::BoundedVec<TilingOp, 4096>,
}

impl worth_query_host::InstalledAction<Tiling> for Arrange {
    type Made = TilingOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, Tiling, Self>,
        input: Self,
        _resources: &<Tiling as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = TilingOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                TilingOp::InsertTrack { calendar, support } => {
                    out.tracks
                        .try_push(d.insert(Track { calendar, support })?)?;
                }
                TilingOp::DeleteTrack { track } => d.delete(track)?,
                TilingOp::InsertTile {
                    track,
                    start,
                    end,
                    area,
                } => {
                    out.tiles.try_push(d.insert(Tile {
                        track,
                        start,
                        end,
                        area,
                    })?)?;
                }
                TilingOp::InsertTileOnLastTrack { start, end, area } => {
                    let track = *out.tracks.last().unwrap();
                    out.tiles.try_push(d.insert(Tile {
                        track,
                        start,
                        end,
                        area,
                    })?)?;
                }
                TilingOp::DeleteTile { tile } => d.delete(tile)?,
                TilingOp::SetTileStart { tile, start } => d.set(tile, Tile::START, start)?,
                TilingOp::InsertBooking {
                    track,
                    position,
                    start,
                    end,
                    area,
                } => {
                    out.bookings.try_push(d.insert(Booking {
                        track,
                        position,
                        start,
                        end,
                        area,
                        marker: false,
                    })?)?;
                }
                TilingOp::InsertBookingOnLastTrack {
                    position,
                    start,
                    end,
                    area,
                } => {
                    let track = *out.tracks.last().unwrap();
                    out.bookings.try_push(d.insert(Booking {
                        track,
                        position,
                        start,
                        end,
                        area,
                        marker: false,
                    })?)?;
                }
                TilingOp::SetBookingStart { booking, start } => {
                    d.set(booking, Booking::START, start)?;
                }
                TilingOp::SetBookingEnd { booking, end } => d.set(booking, Booking::END, end)?,
                TilingOp::SetBookingPosition { booking, position } => {
                    d.set(booking, Booking::POSITION, position)?;
                }
                TilingOp::SetBookingArea { booking, area } => {
                    d.set(booking, Booking::AREA, area)?;
                }
                TilingOp::DeleteBooking { booking } => d.delete(booking)?,
            }
        }
        Ok(out)
    }
}
#[worth_query_decl::listing(name ="tiling.pieces",from=Piece,public,order_by(start))]
pub struct Pieces;
#[worth_query_decl::listing(name ="tiling.all_caps",from=Cap,public,order_by(time))]
pub struct AllCaps;
#[worth_query_decl::listing(name ="tiling.buckets",from=Bucket,public,order_by(time))]
pub struct Buckets;

worth_program! {
    pub struct Tiling;
    name:"tiling",




    declare: [PieceWindows,PieceStarts,PieceAreas,BucketTimes, Track,Booking,Span,Tile,Piece,Cap,Bucket,Summary, Place,Cut,Seal,Fill,Roll,Caps,Counted, Arrange, Names, Pieces,AllCaps,Buckets, Capped],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Attempt = fn(&mut ProducerReads<'_, AttemptReads>, EntityRef<Track>);
type Runs = Arc<Mutex<Vec<(Writer, i64)>>>;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Writer {
    Place,
    Cut,
    Seal,
    Fill,
    Roll,
}

/// The terminal stage of every writer, and the runs each world records.
#[derive(Clone)]
struct Plan {
    runs: Runs,
    /// A read whose refusal the named writer swallows.
    attempt: Option<(Writer, Attempt)>,
    /// The owner that attempt probes in place of the writer's own.
    foreign: Arc<OnceLock<EntityRef<Track>>>,
    /// Once set, each piece's seal retires its start cap's name.
    retire: Arc<AtomicBool>,
}

impl Plan {
    fn staged() -> Self {
        Self {
            runs: Runs::default(),
            attempt: None,
            foreign: Arc::default(),
            retire: Arc::default(),
        }
    }

    fn run<C: worth_query_decl::lowering::Includes<AttemptReads>>(
        &self,
        writer: Writer,
        reads: &mut ProducerReads<'_, C>,
        (track, at): (EntityRef<Track>, i64),
    ) {
        self.runs.lock().unwrap().push((writer, at));
        if let Some((named, attempt)) = self.attempt
            && named == writer
        {
            attempt(
                &mut reads.scoped(),
                self.foreign.get().copied().unwrap_or(track),
            );
        }
    }

    /// Every writer that ran since the last call, in order.
    fn woken(&self) -> Vec<(Writer, i64)> {
        let mut runs = std::mem::take(&mut *self.runs.lock().unwrap());
        runs.sort_unstable();
        runs
    }
}

fn fill(
    r: &mut ProducerReads<'_, Fill>,
    (id, track): (EntityRef<Tile>, EntityRef<Track>),
    rows: &mut RowSet<Fill>,
) -> Result<Vec<u64>, ProducerStop> {
    let (start, end) = (r.read_field(id, Tile::START)?, r.read_field(id, Tile::END)?);
    let half = (end - start) / 2;
    for (key, time) in [(Ordinal(0), start), (Ordinal(1), start + half)] {
        let middle = time + half / 2;
        let hits = r.probe::<PieceWindows>(track, middle)?;
        let mut length = 0;
        for &piece in &hits {
            length += r.read_field(piece, Piece::END)? - r.read_field(piece, Piece::START)?;
        }
        rows.put(
            key,
            NewBucket {
                time,
                pieces: hits.len() as u64,
                length,
            },
        )?;
    }
    let overlap = r.read_field(id, Tile::AREA)?;
    let next = worth_query_host::OrderedProbe::succ(start - 1);
    let first = match r.probe_first::<PieceStarts>(track, next)? {
        Some(piece) => r.read_field(piece, Piece::START)?,
        None => 0,
    };
    let overlapping = r.probe::<PieceAreas>(track, overlap)?.len();
    Ok(vec![overlapping as u64, first as u64])
}

fn buckets<
    C: worth_query_decl::lowering::ReadsField<
            Bucket,
            <Bucket as worth_query_decl::lowering::GroupField<{ Bucket::TIME.position() }>>::Marker,
        > + worth_query_decl::lowering::Probes<BucketTimes>,
>(
    r: &mut ProducerReads<'_, C>,
    track: EntityRef<Track>,
) -> Result<Vec<EntityRef<Bucket>>, ProducerStop> {
    let mut all = Vec::new();
    let mut after = i64::MIN;
    // One bucket per time, so each strict successor is the next bucket.
    while let Some(bucket) =
        r.probe_first::<BucketTimes>(track, worth_query_host::OrderedProbe::succ(after))?
    {
        after = r.read_field(bucket, Bucket::TIME)?;
        all.push(bucket);
    }
    Ok(all)
}

fn ranked(disk: &RamDisk, workers: usize, plan: &Plan) -> HomeBuilder<Tiling> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let plan = plan.clone();
    worth_query_open::HomeBuilder::<Tiling>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_row_producer::<Place>(move |r, id, rows| {
            let track = r.read_field(id, Booking::TRACK)?;
            let start = r.read_field(id, Booking::START)?;
            plan.run(Writer::Place, r, (track, start));
            let span = NewSpan {
                booking: id,
                start,
                end: r.read_field(id, Booking::END)?,
                label: r.read_field(id, Booking::POSITION)?,
                area: r.read_field(id, Booking::AREA)?,
            };
            rows.put(Ordinal(0), span)?;
            Ok(0)
        })
        .bind_producer::<Caps>(|r, id| {
            let mut total = 0;
            for cap in r.outgoing::<Capped>(id)? {
                total += r.read_field(cap, Cap::TIME)?;
            }
            Ok(total)
        })
        .bind_producer::<Counted>(|r, id| {
            let mut pieces = 0;
            for bucket in buckets(r, id)? {
                pieces += r.read_field(bucket, Bucket::PIECES)?;
            }
            Ok(pieces)
        })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name = "tiling.cap_birth", version = 1)]
pub struct CapBirth {
    booking: EntityRef<Booking>,
    side: Ordinal,
}

use capping::{seal, terminals};

fn tiling(disk: &RamDisk, workers: usize, plan: &Plan) -> Result<Home<Tiling>, Error> {
    let capped = plan.clone();
    terminals(ranked(disk, workers, plan), plan)
        .bind_row_producer::<Seal>(move |r, id, rows| Ok(seal(&capped, r, id, rows)?))
        .open()
        .map(|(home, _)| home)
}

fn arrange(s: &Session<Tiling>, ops: impl Into<Vec<TilingOp>>) -> Result<TilingOut, Error> {
    s.act(Arrange {
        ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
    })
    .map_err(worth_query_host::Error::from)
}

fn track(s: &Session<Tiling>, support: u64) -> EntityRef<Track> {
    arrange(
        s,
        [TilingOp::InsertTrack {
            calendar: 1,
            support,
        }],
    )
    .unwrap()
    .tracks[0]
}

fn tile_op(track: EntityRef<Track>, start: i64, x: f64) -> TilingOp {
    TilingOp::InsertTile {
        track,
        start,
        end: start + 40,
        area: area(x),
    }
}

fn booking_tiling_op(
    track: EntityRef<Track>,
    position: u64,
    start: i64,
    end: i64,
    x: f64,
) -> TilingOp {
    TilingOp::InsertBooking {
        track,
        position,
        start,
        end,
        area: area(x),
    }
}

/// The pieces and total length of each bucket, by time.
fn filled(s: &Session<Tiling>) -> Vec<(i64, u64, i64)> {
    let pin = s.pin().unwrap();
    let rows = pin.query(Buckets).unwrap();
    let rows = rows.rows().iter().map(|row| row.decode().unwrap());
    rows.map(|b| (b.time, b.pieces, b.length)).collect()
}

mod capping;
mod history;
mod isolation;
mod names;
mod refusals;
