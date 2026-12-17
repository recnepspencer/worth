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
        publishers.push(match publisher(schema, rows, member, home)? {
            Published::Itself => Some(member),
            Published::By(source) => {
                let rank = match reader {
                    Some(rank) => rank,
                    None => *reader.insert(rank_of(schema, rows, id)?),
                };
                (source.rank < rank).then_some(source.root)
            }
            Published::Nowhere => None,
        });
    }
    Ok(posting.resolved(publishers))
}

fn placement(rows: &RowSpace, id: EntityId) -> Result<Option<u64>, Error> {
    rows.get(&directory_key(id))?
        .map(|place| Ok(DirectoryRow::decode(place.cell())?.cluster))
        .transpose()
}

enum Published {
    /// An authored entity stands for itself.
    Itself,
    /// An emitted row the ranked root `RootRank` published.
    By(RootRank),
    /// Missing, unranked or placed outside the reader's partition.
    Nowhere,
}

/// Who publishes `member` for a reader placed in `home`. A root at or
/// after the reader's own rank cannot have published it yet once it runs,
/// and the reader may not read its own emission: like a member that is
/// missing, unranked or placed elsewhere, it resolves to none and the
/// reader waits behind every earlier root, any of which may claim it.
fn publisher(
    schema: &Schema,
    rows: &RowSpace,
    member: EntityId,
    home: Option<u64>,
) -> Result<Published, Error> {
    if !schema.emitted(member.table()) {
        return Ok(Published::Itself);
    }
    if home.is_none() || placement(rows, member)? != home {
        return Ok(Published::Nowhere);
    }
    let Some(cell) = rows.get(&source_record(member))? else {
        return Ok(Published::Nowhere);
    };
    Ok(EmissionSource::decode(cell.cell())?
        .rank
        .map_or(Published::Nowhere, Published::By))
}
