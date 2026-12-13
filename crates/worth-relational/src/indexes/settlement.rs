//! A producer observes a partition, a rank ceiling and a closed extent.
//! A seek contracts to the winning key before either subscription or fence.
use super::{IndexProbe, IndexQuery, IndexSet, KeyRange};
use crate::rows::{
    aspect_key, directory_key, source_record, DirectoryRow, EmissionSource, RowSpace,
};
use crate::schema::Schema;
use crate::Error;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Extent {
    Point(Value),
    Gap(KeyRange),
    Box(Aabb, ([u64; 3], [u64; 3])),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Watch {
    pub(crate) owner: EntityId,
    pub(crate) aspect: SchemaAspectId,
    pub(crate) limit: u64,
    pub(crate) extent: Extent,
}

/// Keep exact wire identity in history, including signed zero.
pub(crate) fn corners((lo, hi): ([u64; 3], [u64; 3])) -> ([f64; 3], [f64; 3]) {
    (lo.map(f64::from_bits), hi.map(f64::from_bits))
}

pub(crate) fn field(
    rows: &RowSpace,
    id: EntityId,
    aspect: SchemaAspectId,
) -> Result<Option<crate::rows::Cell>, Error> {
    let Some(place) = rows.get(&directory_key(id))? else {
        return Ok(None);
    };
    let key = aspect_key(DirectoryRow::decode(place.cell())?, id, aspect);
    Ok(rows.get(&key)?.map(|a| a.cell().clone()))
}

pub(crate) fn rank_of(schema: &Schema, rows: &RowSpace, id: EntityId) -> Result<u64, Error> {
    if schema.emitted(id.table()) {
        return rows
            .get(&source_record(id))?
            .map(|a| EmissionSource::decode(a.cell()))
            .transpose()
            .map(|s| s.and_then(|s| s.rank).map_or(0, |r| r.rank));
    }
    if let Some(key) = schema.rank_field(id.table()) {
        return match field(rows, id, key)?.as_deref() {
            Some([Value::UInt(rank)]) => Ok(*rank),
            _ => Err(Error::Schema("missing indexed rank")),
        };
    }
    Ok(0)
}

impl Watch {
    pub(crate) fn select(
        schema: &Schema,
        indexes: &IndexSet,
        rows: &RowSpace,
        owner: EntityId,
        aspect: SchemaAspectId,
        query: IndexQuery,
        limit: u64,
    ) -> Result<(Self, Vec<EntityId>), Error> {
        let mut found = None;
        let extent = match query {
            IndexQuery::Stab(p) => Extent::Point(p),
            IndexQuery::Overlap(grid, (lo, hi)) => {
                Extent::Box(grid, (lo.map(f64::to_bits), hi.map(f64::to_bits)))
            }
            IndexQuery::Neighbor { .. } => {
                let (ids, range) = indexes.nearest(schema, aspect, Some(owner), &query, |id| {
                    Ok(rank_of(schema, rows, id)? <= limit)
                })?;
                found = Some(ids);
                Extent::Gap(range)
            }
            IndexQuery::Exact(_)
            | IndexQuery::All(_)
            | IndexQuery::Any(_)
            | IndexQuery::Range(..)
            | IndexQuery::Spatial(_) => {
                return Err(Error::Schema(
                    "expected a spatial, interval or neighbor probe",
                ))
            }
        };
        let watch = Self {
            owner,
            aspect,
            limit,
            extent,
        };
        let ids = match found {
            Some(ids) => ids,
            None => watch
                .observe(schema, indexes, rows)?
                .into_iter()
                .map(|(_, id, _)| id)
                .collect(),
        };
        Ok((watch, ids))
    }

    /// Use the candidate gap on both opening and receiving roots, even
    /// when this transaction itself removed the former nearest neighbor.
    pub(crate) fn observe(
        &self,
        schema: &Schema,
        indexes: &IndexSet,
        rows: &RowSpace,
    ) -> Result<Vec<(u64, EntityId, Vec<u8>)>, Error> {
        let owner = Some(self.owner);
        let mut found = Vec::new();
        let query = match &self.extent {
            Extent::Point(p) => IndexQuery::Stab(p.clone()),
            Extent::Box(grid, bits) => IndexQuery::Overlap(*grid, corners(*bits)),
            Extent::Gap(range) => {
                indexes.ordered_entries(
                    schema,
                    self.aspect,
                    owner,
                    range,
                    false,
                    |(key, id)| {
                        let rank = rank_of(schema, rows, *id)?;
                        if rank <= self.limit {
                            found.push((rank, *id, key.clone()));
                        }
                        Ok(true)
                    },
                )?;
                return Ok(found);
            }
        };
        for id in indexes.answer(schema, &query, self.aspect, owner)? {
            let rank = rank_of(schema, rows, id)?;
            if rank <= self.limit {
                if let Extent::Box(_, area) = &self.extent
                    && !super::meets(&corners(*area), &bounds(schema, rows, id, self.aspect)?)
                {
                    continue;
                }
                found.push((rank, id, Vec::new()));
            }
        }
        found.sort_unstable();
        Ok(found)
    }

    pub(crate) fn fence(
        &self,
        schema: &Schema,
        indexes: &IndexSet,
        rows: &RowSpace,
    ) -> Result<IndexProbe, Error> {
        Ok(IndexProbe::Producer {
            watch: self.clone(),
            seen: self.observe(schema, indexes, rows)?,
        })
    }
}

pub(crate) fn bounds(
    schema: &Schema,
    rows: &RowSpace,
    id: EntityId,
    aspect: SchemaAspectId,
) -> Result<([f64; 3], [f64; 3]), Error> {
    let decl = schema.aspect(aspect)?;
    let [source] = decl.index_sources() else {
        return Err(Error::Schema("expected box source"));
    };
    box_of(decl, field(rows, id, *source)?.as_deref())?
        .ok_or(Error::Corrupt("missing spatial source"))
}

pub(crate) fn box_of(
    decl: &crate::schema::AspectDecl,
    cell: Option<&[worth_value::Value]>,
) -> Result<Option<([f64; 3], [f64; 3])>, Error> {
    let (Some(decode), Some(axes), Some([value])) =
        (decl.spatial_bounds(), decl.spatial_axes(), cell)
    else {
        return Ok(None);
    };
    decode(value, axes)
        .map(Some)
        .ok_or(Error::Schema("invalid spatial index source"))
}
