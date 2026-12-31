use super::*;

pub(super) fn fill(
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

pub(super) fn buckets<
    C: worth_query_decl::lowering::ReadsField<Bucket, { Bucket::TIME.position() }>
        + worth_query_decl::lowering::Probes<BucketTimes>,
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

pub(super) fn ranked(disk: &RamDisk, workers: usize, plan: &Plan) -> HomeBuilder<Tiling> {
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
