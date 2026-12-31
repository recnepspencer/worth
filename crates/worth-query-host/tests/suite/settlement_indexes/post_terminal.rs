//! A booking publishes a ranked span. Once every rank has settled, each
//! span cuts a piece. Later stages cap every piece and sort the pieces of
//! all spans into the fixed buckets of separately authored tiles.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::OnceLock;
use worth_query_decl::{WorthNameRole, WorthNamingScheme};
use worth_query_host::{
    Draft, HomeBuilder, NamePlan, ProducerReads, ProducerStop, RowSet, SnapshotRead, Unproduced,
};

#[derive(WorthSchema)]
#[worth(entity="tiling.tile",disclosed_with=Track)]
pub struct Tile {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
}

// Preserve the authored occurrence across both stages. Neither the piece's
// emitted id nor its mutable start time identifies a cap's birth.
#[derive(WorthSchema)]
#[worth(entity = "tiling.span", disclosed_with = Track, via = track, local_key = Ordinal)]
pub struct Span {
    pub track: EntityRef<Track>,
    #[worth(weak_ref = "authored booking that produced this span")]
    pub booking: EntityRef<Booking>,
    pub start: i64,
    pub end: i64,
    pub label: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthSchema)]
#[worth(entity="tiling.piece",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Piece {
    #[worth(weak_ref = "authored occurrence of this cut")]
    pub booking: EntityRef<Booking>,
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
}

#[derive(WorthSchema)]
#[worth(entity="tiling.cap",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Cap {
    pub track: EntityRef<Track>,
    pub time: i64,
}

#[derive(WorthSchema)]
#[worth(entity="tiling.bucket",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Bucket {
    pub track: EntityRef<Track>,
    pub time: i64,
    pub pieces: u64,
    pub length: i64,
}

#[derive(WorthSchema)]
#[worth(entity="tiling.summary",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Summary {
    pub track: EntityRef<Track>,
    pub length: i64,
}

#[derive(WorthSchema)]
#[worth(relation="tiling.capped",from=Piece,to=Cap)]
pub struct Capped;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "tiling.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(WorthNamingScheme)]
#[worth(scheme="tiling.names",entity=Cap,role=Role)]
pub struct Names;

#[derive(WorthManagedIndex)]
#[worth(index="tiling.piece_windows",on=Piece,interval(start,end))]
pub struct PieceWindows;
#[derive(WorthManagedIndex)]
#[worth(index="tiling.piece_starts",on=Piece,ordered(start))]
pub struct PieceStarts;
#[derive(WorthMultikeyIndex)]
#[worth(index="tiling.piece_areas",on=Piece,spatial(area))]
pub struct PieceAreas;
#[derive(WorthManagedIndex)]
#[worth(index="tiling.bucket_times",on=Bucket,ordered(time))]
pub struct BucketTimes;

#[derive(worth_query_decl::WorthReads)]
#[worth(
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
#[worth(includes(AttemptReads), producer="tiling.place", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, END, POSITION, START, TRACK}))]
pub struct Place;
#[derive(WorthProducer)]
#[worth(includes(AttemptReads), producer="tiling.cut", subject = Span, output=u64, emits(Piece), reads(Span::{AREA, BOOKING, END, START, TRACK}))]
pub struct Cut;
#[derive(WorthProducer)]
#[worth(includes(AttemptReads), producer="tiling.seal", subject = Piece, output=u64, emits(Cap,Capped), reads(Piece::{BOOKING, END, START, TRACK}))]
pub struct Seal;
/// Pieces overlapping the tile, then the first start from its left edge.
#[derive(WorthProducer)]
#[worth(includes(AttemptReads), producer="tiling.fill", subject = Tile, output=Vec<u64>, emits(Bucket), reads(Tile::{AREA, END, START, TRACK}, Piece::{END, START}, Bucket::{LENGTH, PIECES, TIME}), probes(PieceWindows, PieceStarts, PieceAreas))]
pub struct Fill;
#[derive(WorthProducer)]
#[worth(names(Names), includes(AttemptReads), producer="tiling.roll", subject = Track, output=i64, uses(Seal), outgoing(Capped), incoming(Capped), emits(Summary), reads(Piece::{BOOKING, END, START, TRACK}, Cap::TIME, Bucket::{LENGTH, TIME}), probes(BucketTimes, PieceStarts))]
pub struct Roll;
#[derive(WorthProducer)]
#[worth(producer="tiling.caps", subject = Piece, output=i64, reads(Cap::TIME), outgoing(Capped))]
pub struct Caps;
#[derive(WorthProducer)]
#[worth(producer="tiling.counted", subject = Track, output=u64, reads(Bucket::{PIECES, TIME}), probes(BucketTimes))]
pub struct Counted;

#[derive(WorthAction)]
#[worth(action = "tiling.arrange", writes(Booking, Track, Tile))]
pub struct Arrange {}
#[derive(WorthQuery)]
#[worth(query="tiling.pieces",from=Piece,public,order_by(start))]
pub struct Pieces;
#[derive(WorthQuery)]
#[worth(query="tiling.all_caps",from=Cap,public,order_by(time))]
pub struct AllCaps;
#[derive(WorthQuery)]
#[worth(query="tiling.buckets",from=Bucket,public,order_by(time))]
pub struct Buckets;

worth_program! {
    pub struct Tiling;
    name:"tiling",
    entities:[Track,Booking,Span,Tile,Piece,Cap,Bucket,Summary],
    relations:[Capped],
    indexes:[PieceWindows,PieceStarts,PieceAreas,BucketTimes],
    actions:[Arrange],
    producers:[Place,Cut,Seal,Fill,Roll,Caps,Counted],
    queries:[Pieces,AllCaps,Buckets],
    naming:[Names],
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

    fn run<C: worth_query_decl::Includes<AttemptReads>>(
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
    let (start, end) = (r.field(id, Tile::START)?, r.field(id, Tile::END)?);
    let half = (end - start) / 2;
    for (key, time) in [(Ordinal(0), start), (Ordinal(1), start + half)] {
        let middle = IndexProbe::Stab(Value::Int(time + half / 2));
        let hits = r.probe::<PieceWindows>(track, &middle)?;
        let mut length = 0;
        for &piece in &hits {
            length += r.field(piece, Piece::END)? - r.field(piece, Piece::START)?;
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
    let overlap = IndexProbe::overlapping(r.field(id, Tile::AREA)?).unwrap();
    let next = IndexProbe::succ([Value::Int(start - 1)]);
    let first = match r.probe_first::<PieceStarts>(track, &next)? {
        Some(piece) => r.field(piece, Piece::START)?,
        None => 0,
    };
    let overlapping = r.probe::<PieceAreas>(track, &overlap)?.len();
    Ok(vec![overlapping as u64, first as u64])
}

fn buckets<
    C: worth_query_decl::ReadsField<Bucket, { Bucket::TIME.position() }>
        + worth_query_decl::Probes<BucketTimes>,
>(
    r: &mut ProducerReads<'_, C>,
    track: EntityRef<Track>,
) -> Result<Vec<EntityRef<Bucket>>, ProducerStop> {
    let mut all = Vec::new();
    let mut after = i64::MIN;
    // One bucket per time, so each strict successor is the next bucket.
    while let Some(bucket) =
        r.probe_first::<BucketTimes>(track, &IndexProbe::succ([Value::Int(after)]))?
    {
        after = r.field(bucket, Bucket::TIME)?;
        all.push(bucket);
    }
    Ok(all)
}

fn ranked(disk: &RamDisk, workers: usize, plan: &Plan) -> HomeBuilder<Tiling> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let plan = plan.clone();
    Home::<Tiling>::builder(RamMedia::new(disk), config().workers(policy))
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce_rows::<Place>(move |r, id, rows| {
            let track = r.field(id, Booking::TRACK)?;
            let start = r.field(id, Booking::START)?;
            plan.run(Writer::Place, r, (track, start));
            let span = NewSpan {
                booking: id,
                start,
                end: r.field(id, Booking::END)?,
                label: r.field(id, Booking::POSITION)?,
                area: r.field(id, Booking::AREA)?,
            };
            rows.put(Ordinal(0), span)?;
            Ok(0)
        })
        .produce::<Caps>(|r, id| {
            let mut total = 0;
            for cap in r.outgoing::<Capped>(id)? {
                total += r.field(cap, Cap::TIME)?;
            }
            Ok(total)
        })
        .produce::<Counted>(|r, id| {
            let mut pieces = 0;
            for bucket in buckets(r, id)? {
                pieces += r.field(bucket, Bucket::PIECES)?;
            }
            Ok(pieces)
        })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key = "tiling.cap_birth", version = 1)]
pub struct CapBirth {
    booking: EntityRef<Booking>,
    side: Ordinal,
}
fn seal(
    plan: &Plan,
    r: &mut ProducerReads<'_, Seal>,
    id: EntityRef<Piece>,
    rows: &mut RowSet<Seal>,
) -> Result<u64, ProducerStop> {
    let track = r.field(id, Piece::TRACK)?;
    let (start, end) = (r.field(id, Piece::START)?, r.field(id, Piece::END)?);
    plan.run(Writer::Seal, r, (track, start));
    for (key, time) in [(Ordinal(0), start), (Ordinal(1), end)] {
        let cap = rows.put(key, NewCap { time })?;
        rows.link::<Capped>(id.into(), cap.clone().into())?;
        let occurrence = CapBirth {
            booking: r.field(id, Piece::BOOKING)?,
            side: key,
        };
        rows.name(
            cap,
            match key == Ordinal(0) && plan.retire.load(SeqCst) {
                true => NamePlan::retire(),
                false => NamePlan::birth::<Names>(&occurrence),
            },
        )?;
    }
    Ok(2)
}

fn terminals(builder: HomeBuilder<Tiling>, plan: &Plan) -> HomeBuilder<Tiling> {
    let (cut, tiles, roll) = (plan.clone(), plan.clone(), plan.clone());
    builder
        .produce_rows::<Cut>(move |r, id, rows| {
            let track = r.field(id, Span::TRACK)?;
            let (start, end) = (r.field(id, Span::START)?, r.field(id, Span::END)?);
            cut.run(Writer::Cut, r, (track, start));
            let area = r.field(id, Span::AREA)?;
            let piece = NewPiece {
                booking: r.field(id, Span::BOOKING)?,
                start,
                end,
                area,
            };
            rows.put(Ordinal(0), piece)?;
            Ok(1)
        })
        .produce_rows::<Fill>(move |r, id, rows| {
            let track = r.field(id, Tile::TRACK)?;
            let at = (track, r.field(id, Tile::START)?);
            tiles.run(Writer::Fill, r, at);
            Ok(fill(r, (id, track), rows)?)
        })
        .produce_rows::<Roll>(move |r, track, rows| {
            roll.run(Writer::Roll, r, (track, 0));
            let mut length = 0;
            for bucket in buckets(r, track)? {
                length += r.field(bucket, Bucket::LENGTH)?;
            }
            rows.put(Ordinal(0), NewSummary { length })?;
            Ok(length)
        })
}

fn tiling(disk: &RamDisk, workers: usize, plan: &Plan) -> Result<Home<Tiling>, Error> {
    let capped = plan.clone();
    terminals(ranked(disk, workers, plan), plan)
        .produce_rows::<Seal>(move |r, id, rows| Ok(seal(&capped, r, id, rows)?))
        .open()
        .map(|(home, _)| home)
}

fn arrange<T>(
    s: &Session<Tiling>,
    change: impl Fn(&mut Draft<'_, Tiling, Arrange>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act::<Arrange, _>(Run::Fresh, s.principal(), None, |d| change(d))
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

fn track(s: &Session<Tiling>, support: u64) -> EntityRef<Track> {
    arrange(s, |d| {
        d.insert(Track {
            calendar: 1,
            support,
        })
    })
    .unwrap()
}

fn tile(track: EntityRef<Track>, start: i64, x: f64) -> Tile {
    Tile {
        track,
        start,
        end: start + 40,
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

mod history;
mod isolation;
mod names;
mod refusals;
