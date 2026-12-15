//! A commit whose producer probes the tiles another producer emitted, each
//! with an attached image an index extracts, rebases over a commit racing
//! it on another wall: rechecking the probe on the new head feeds the
//! index the images the commit attached before they are stored.

use super::{picture, shade, Picture, Shade};
use crate::suite::fixture::{config, principal, EDITOR};
use std::cell::Cell;
use worth_query_decl::{
    encode_column, worth_program, BlobField, BranchAuthorization, EntityRef, RebacPolicy,
    WorthAction, WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Acted, Committed, Emit, Error, Home, IndexProbe, RamDisk, RamMedia, Run, Session, Value,
};

#[derive(WorthSchema, Clone)]
#[worth(entity = "mural.wall")]
pub struct Wall {
    pub seed: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "mural.tile", disclosed_with = Wall)]
pub struct Tile {
    pub wall: EntityRef<Wall>,
    pub low: i64,
    pub high: i64,
    pub image: Option<BlobField<Picture>>,
}

#[derive(WorthManagedIndex)]
#[worth(index = "mural.spans", on = Tile, interval(low, high))]
pub struct TileSpan;

#[derive(WorthMultikeyIndex)]
#[worth(index = "mural.by_shade", on = Tile, postings(image), extract = Shade)]
pub struct TileShade;

#[derive(WorthProducer)]
#[worth(producer = "mural.lay", evaluation = fresh, output = u64, reads(Wall), required, emits(Tile))]
pub struct Lay;

#[derive(WorthProducer)]
#[worth(producer = "mural.matched", evaluation = fresh, output = u64, reads(Wall, Tile), required)]
pub struct Matched;

#[derive(WorthAction)]
#[worth(action = "mural.paint", writes(Wall))]
pub struct Paint {}

worth_program! {
    pub struct Mural;
    name: "mural",
    entities: [Wall, Tile],
    indexes: [TileSpan, TileShade],
    actions: [Paint],
    producers: [Lay, Matched],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const SIZE: u64 = 3000;

fn shaded(seed: u64) -> IndexProbe {
    let content = encode_column(&picture(seed, 0, SIZE)).unwrap();
    IndexProbe::Exact(Value::Int(shade(content.as_bytes())))
}

fn mural() -> (Session<Mural>, Session<Mural>) {
    let home = Home::<Mural>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Lay, Wall>(|reads, wall, rows| {
            let seed = reads.field(wall, Wall::SEED)?;
            let tile = Tile {
                wall,
                low: seed as i64,
                high: seed as i64 + 10,
                image: None,
            };
            let slot = rows.put(b"tile", tile)?;
            rows.attach_blob(&slot, Tile::IMAGE, &picture(seed, 0, SIZE))?;
            Ok(seed)
        })
        .produce::<Matched, Wall>(|reads, wall| {
            let at = Value::Int(reads.field(wall, Wall::SEED)? as i64 + 5);
            let hits = reads.probe_owned::<TileSpan>(wall, &IndexProbe::Stab(at))?;
            Ok(hits.len() as u64)
        })
        .open()
        .unwrap()
        .0;
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let racer = home.session(session.principal()).unwrap();
    (session, racer)
}

fn paint<T>(
    session: &Session<Mural>,
    write: impl FnMut(&mut worth_query_host::Draft<'_, Mural, Paint>) -> Result<T, Error>,
) -> Result<(T, Committed), Error> {
    session
        .act::<Paint, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed)
}

#[test]
fn a_producer_probing_emitted_tiles_rebases_over_a_racing_commit_on_another_wall() {
    let (session, racer) = mural();
    let (left, _) = paint(&session, |d| d.insert(Wall { seed: 1 })).unwrap();
    let (right, _) = paint(&session, |d| d.insert(Wall { seed: 5 })).unwrap();
    let fired = Cell::new(false);
    let (_, committed) = paint(&session, |d| {
        if !fired.replace(true) {
            paint(&racer, |d| d.set(right, Wall::SEED, 6)).unwrap();
        }
        d.set(left, Wall::SEED, 2)
    })
    .unwrap();
    assert_eq!(committed.attempts(), 1, "rebased, not rerun");
    let pin = session.pin().unwrap();
    for wall in [left, right] {
        assert_eq!(pin.produced::<Matched, _>(wall).unwrap(), Some(1));
    }
    assert_eq!(pin.probe::<TileShade>(&shaded(2)).unwrap().len(), 1);
    assert!(pin.probe::<TileShade>(&shaded(1)).unwrap().is_empty());
}
