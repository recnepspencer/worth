//! Each member a posting names, scheduled on the root that publishes it
//! in the reader's own partition, strictly before the reader.
use super::{rank_of, Error, RowSpace, Schema};
use crate::indexes::position;
use crate::rows::{directory_key, DirectoryRow};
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
        // Missing, unranked and foreign emissions leave a barrier. An
        // independent root stands for itself, without a provenance read.
        let mut publisher = None;
        if !schema.inherits_rank(member.table()) {
            publisher = Some(member);
        } else if home.is_some() && placement(rows, member)? == home {
            let (rank, root) = position(schema, rows, member)?;
            if let Some(root) = root {
                let limit = match reader {
                    Some(rank) => rank,
                    None => *reader.insert(rank_of(schema, rows, id)?),
                };
                publisher = (rank < limit).then_some(root);
            }
        }
        publishers.push(publisher);
    }
    Ok(posting.resolved(publishers))
}

pub(super) fn placement(rows: &RowSpace, id: EntityId) -> Result<Option<u64>, Error> {
    rows.get(&directory_key(id))?
        .map(|place| Ok(DirectoryRow::decode(place.cell())?.cluster))
        .transpose()
}
