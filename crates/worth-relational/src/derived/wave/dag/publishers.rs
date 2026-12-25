//! Each member a posting names, scheduled on the root that publishes it
//! in the reader's own partition, strictly before the reader.
use super::{rank_of, Error, RowSpace, Schema};
use crate::rows::{directory_key, source_record, DirectoryRow, EmissionSource, RootRank};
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
    let mut reader = None;
    let mut publishers = Vec::with_capacity(posting.references().len());
    for &member in posting.references() {
        let root = if !schema.emitted(member.table()) {
            Some(member)
        } else if home.is_some()
            && placement(rows, member)? == home
            && let Some(source) = emitted_rank(rows, member)?
        {
            let rank = match reader {
                Some(rank) => rank,
                None => *reader.insert(rank_of(schema, rows, id)?),
            };
            (source.rank < rank).then_some(source.root)
        } else {
            None
        };
        publishers.push(root);
    }
    Ok(posting.resolved(publishers))
}

pub(super) fn placement(rows: &RowSpace, id: EntityId) -> Result<Option<u64>, Error> {
    rows.get(&directory_key(id))?
        .map(|place| Ok(DirectoryRow::decode(place.cell())?.cluster))
        .transpose()
}

pub(super) fn emitted_rank(rows: &RowSpace, id: EntityId) -> Result<Option<RootRank>, Error> {
    rows.get(&source_record(id))?
        .map(|cell| Ok(EmissionSource::decode(cell.cell())?.rank))
        .transpose()
        .map(Option::flatten)
}
