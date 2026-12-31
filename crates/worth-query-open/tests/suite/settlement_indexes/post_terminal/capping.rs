use super::*;

pub(super) fn seal(
    plan: &Plan,
    r: &mut ProducerReads<'_, Seal>,
    id: EntityRef<Piece>,
    rows: &mut RowSet<Seal>,
) -> Result<u64, ProducerStop> {
    let track = r.read_field(id, Piece::TRACK)?;
    let (start, end) = (
        r.read_field(id, Piece::START)?,
        r.read_field(id, Piece::END)?,
    );
    plan.run(Writer::Seal, r, (track, start));
    for (key, time) in [(Ordinal(0), start), (Ordinal(1), end)] {
        let cap = rows.put(key, NewCap { time })?;
        rows.link::<Capped>(id.into(), cap.clone().into())?;
        let occurrence = CapBirth {
            booking: r.read_field(id, Piece::BOOKING)?,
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

pub(super) fn terminals(builder: HomeBuilder<Tiling>, plan: &Plan) -> HomeBuilder<Tiling> {
    let (cut, tiles, roll) = (plan.clone(), plan.clone(), plan.clone());
    builder
        .bind_row_producer::<Cut>(move |r, id, rows| {
            let track = r.read_field(id, Span::TRACK)?;
            let (start, end) = (r.read_field(id, Span::START)?, r.read_field(id, Span::END)?);
            cut.run(Writer::Cut, r, (track, start));
            let area = r.read_field(id, Span::AREA)?;
            let piece = NewPiece {
                booking: r.read_field(id, Span::BOOKING)?,
                start,
                end,
                area,
            };
            rows.put(Ordinal(0), piece)?;
            Ok(1)
        })
        .bind_row_producer::<Fill>(move |r, id, rows| {
            let track = r.read_field(id, Tile::TRACK)?;
            let at = (track, r.read_field(id, Tile::START)?);
            tiles.run(Writer::Fill, r, at);
            Ok(fill(r, (id, track), rows)?)
        })
        .bind_row_producer::<Roll>(move |r, track, rows| {
            roll.run(Writer::Roll, r, (track, 0));
            let mut length = 0;
            for bucket in buckets(r, track)? {
                length += r.read_field(bucket, Bucket::LENGTH)?;
            }
            rows.put(Ordinal(0), NewSummary { length })?;
            Ok(length)
        })
}
