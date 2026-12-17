//! Each member a posting names, scheduled on the root that publishes it
//! in the reader's own partition.
use super::{Error, RowSpace, Schema};
use crate::rows::{directory_key, source_record, DirectoryRow, EmissionSource};
use worth_id::EntityId;
use worth_value::RankedFootprint;

/// `posting` of the root `id`, with each member resolved to its publisher.
pub(super) fn resolve(
    schema: &Schema,
    rows: &RowSpace,
    id: EntityId,
    posting: RankedFootprint,
) -> Result<RankedFootprint, Error> {
    let home = placement(rows, id)?;
    let publishers = (posting.references().iter())
        .map(|&member| publisher(schema, rows, member, home))
        .collect::<Result<_, _>>()?;
    Ok(posting.resolved(publishers))
}

fn placement(rows: &RowSpace, id: EntityId) -> Result<Option<u64>, Error> {
    rows.get(&directory_key(id))?
        .map(|place| Ok(DirectoryRow::decode(place.cell())?.cluster))
        .transpose()
}

/// The root that schedules `member` for a reader placed in `home`. An
/// authored entity stands for itself. An emitted row stands for the
/// ranked root that published it in the reader's own partition; a row
/// that is missing, unranked or placed elsewhere resolves to none, alike.
fn publisher(
    schema: &Schema,
    rows: &RowSpace,
    member: EntityId,
    home: Option<u64>,
) -> Result<Option<EntityId>, Error> {
    if !schema.emitted(member.table()) {
        return Ok(Some(member));
    }
    if home.is_none() || placement(rows, member)? != home {
        return Ok(None);
    }
    let Some(cell) = rows.get(&source_record(member))? else {
        return Ok(None);
    };
    Ok(EmissionSource::decode(cell.cell())?.rank.map(|r| r.root))
}
