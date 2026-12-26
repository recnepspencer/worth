//! A producer observes a partition, a rank ceiling and a closed extent.
//! A seek contracts to the winning key before either subscription or fence.
use super::{IndexProbe, IndexQuery, IndexSet, KeyRange};
use crate::rows::{
    aspect_key, directory_key, source_record, DirectoryRow, EmissionSource, RowSpace, StoredCell,
};
use crate::schema::{ProbeRows, Schema};
use crate::Error;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Extent {
    Keys(Value, Value),
    Point(Value),
    Gap(KeyRange),
    First(KeyRange, bool, Option<(Vec<u8>, EntityId)>),
    Box(Aabb, ([u64; 3], [u64; 3]), Vec<u8>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Watch {
    pub(crate) owner: EntityId,
    pub(crate) predecessor: Option<EntityId>,
    pub(crate) aspect: SchemaAspectId,
    pub(crate) limit: u64,
    pub(crate) extent: Extent,
}

/// Transient work carried with a wave until its result is accepted.
#[derive(Clone, Default)]
pub(crate) struct Probes {
    pub(crate) watches: Vec<Watch>,
    pub(crate) candidates: u64,
    pub(crate) hits: u64,
}

type Entry = (u64, EntityId, Vec<u8>);

/// A first-row fence holds its answer inline, even on a large tie.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Observation {
    First(Option<Entry>),
    All(Vec<Entry>),
}

impl Observation {
    pub(crate) fn entries(&self) -> &[Entry] {
        match self {
            Self::First(hit) => hit.as_slice(),
            Self::All(entries) => entries,
        }
    }
}

/// Keep exact wire identity in history, including signed zero.
pub(crate) fn corners((lo, hi): ([u64; 3], [u64; 3])) -> ([f64; 3], [f64; 3]) {
    (lo.map(f64::from_bits), hi.map(f64::from_bits))
}

pub(crate) fn field(
    rows: &RowSpace,
    id: EntityId,
    aspect: SchemaAspectId,
) -> Result<Option<crate::rows::StoredCell>, Error> {
    let Some(place) = rows.get(&directory_key(id))? else {
        return Ok(None);
    };
    let key = aspect_key(DirectoryRow::decode(place.cell())?, id, aspect);
    Ok(rows.get(&key)?.map(|a| a.cell().clone()))
}

pub(crate) fn rank_of(schema: &Schema, rows: &RowSpace, id: EntityId) -> Result<u64, Error> {
    Ok(position(schema, rows, id)?.0)
}

pub(crate) fn position(
    schema: &Schema,
    rows: &RowSpace,
    id: EntityId,
) -> Result<(u64, Option<EntityId>), Error> {
    if schema.emitted(id.table()) {
        return rows
            .get(&source_record(id))?
            .map(|a| EmissionSource::decode(a.cell()))
            .transpose()
            .map(|s| {
                s.and_then(|s| s.rank)
                    .map_or((0, None), |r| (r.rank, Some(r.root)))
            });
    }
    if let Some(key) = schema.rank_field(id.table()) {
        return match field(rows, id, key)?.as_ref().and_then(StoredCell::inline) {
            Some([Value::UInt(rank)]) => Ok((*rank, None)),
            _ => Err(Error::Schema("missing indexed rank")),
        };
    }
    Ok((0, None))
}

pub(crate) fn in_scope(
    (rank, root): (u64, Option<EntityId>),
    limit: u64,
    predecessor: Option<EntityId>,
) -> Option<u64> {
    (rank <= limit && predecessor.is_none_or(|p| Some(p) == root)).then_some(rank)
}

impl Watch {
    pub(crate) fn select(
        view @ (schema, indexes, rows): (&Schema, &IndexSet, &RowSpace),
        (owner, aspect): (EntityId, SchemaAspectId),
        query: IndexQuery,
        limit: u64,
        output: ProbeRows<'_>,
        probes: &mut Probes,
    ) -> Result<Self, Error> {
        let predecessor = match &output {
            ProbeRows::All(_, root) => *root,
            ProbeRows::First(_) => None,
        };
        let visible = |id| Ok(in_scope(position(schema, rows, id)?, limit, predecessor).is_some());
        let watch = |extent| Self {
            predecessor,
            owner,
            aspect,
            limit,
            extent,
        };
        let ids = match output {
            ProbeRows::First(first) => {
                let (mut range, predecessor) = super::neighbor::search(&query)?;
                let index = (owner, aspect);
                let search = (&range, predecessor);
                let entry = indexes.nearest_first(schema, rows, index, limit, search)?;
                let hit = entry.map(|(_, id, key)| (key, id));
                if let Some((key, id)) = &hit {
                    range.contract(predecessor, key.clone());
                    *first = Some(*id);
                }
                return Ok(watch(Extent::First(range, predecessor, hit)));
            }
            ProbeRows::All(ids, _) => ids,
        };
        let selected = match query {
            IndexQuery::Stab(p) => watch(Extent::Point(p)),
            IndexQuery::Overlap(grid, (lo, hi), key) => watch(Extent::Box(
                grid,
                (lo.map(f64::to_bits), hi.map(f64::to_bits)),
                key,
            )),
            IndexQuery::Neighbor { .. } => {
                let (found, range) =
                    indexes.nearest(schema, aspect, Some(owner), &query, visible)?;
                *ids = found;
                return Ok(watch(Extent::Gap(range)));
            }
            IndexQuery::Exact(k) => watch(Extent::Keys(k.clone(), k)),
            IndexQuery::Range(lo, hi) => watch(Extent::Keys(lo, hi)),
            IndexQuery::All(_) | IndexQuery::Any(_) | IndexQuery::Spatial(_) => {
                return Err(Error::Schema("unsupported producer probe"))
            }
        };
        let seen = selected.measure(view, probes)?;
        ids.extend(seen.entries().iter().map(|(_, id, _)| *id));
        Ok(selected)
    }

    /// Use the candidate gap on both opening and receiving roots, even
    /// when this transaction itself removed the former nearest neighbor.
    pub(crate) fn observe(
        &self,
        schema: &Schema,
        indexes: &IndexSet,
        rows: &RowSpace,
    ) -> Result<Observation, Error> {
        self.measure((schema, indexes, rows), &mut Probes::default())
    }

    fn measure(
        &self,
        (schema, indexes, rows): (&Schema, &IndexSet, &RowSpace),
        probes: &mut Probes,
    ) -> Result<Observation, Error> {
        let owner = Some(self.owner);
        let mut found = Vec::new();
        let (limit, predecessor) = (self.limit, self.predecessor);
        let visible = |id| position(schema, rows, id).map(|p| in_scope(p, limit, predecessor));
        let query = match &self.extent {
            Extent::Keys(lo, hi) => IndexQuery::Range(lo.clone(), hi.clone()),
            Extent::Point(p) => IndexQuery::Stab(p.clone()),
            Extent::Box(grid, bits, key) => IndexQuery::Overlap(*grid, corners(*bits), key.clone()),
            Extent::First(range, predecessor, _) => {
                let index = (self.owner, self.aspect);
                let search = (range, *predecessor);
                return indexes
                    .nearest_first(schema, rows, index, self.limit, search)
                    .map(Observation::First);
            }
            Extent::Gap(range) => {
                let aspect = self.aspect;
                indexes.ordered_entries(schema, aspect, owner, range, false, |(key, id)| {
                    if let Some(rank) = visible(*id)? {
                        found.push((rank, *id, key.clone()));
                    }
                    Ok(true)
                })?;
                return Ok(Observation::All(found));
            }
        };
        // Spatial answers are exactly GridIndex::query's raw IDs, including
        // rows later excluded by the rank limit or predecessor.
        let spatial = matches!(self.extent, Extent::Box(..));
        for id in indexes.answer(schema, &query, self.aspect, owner)? {
            probes.candidates += u64::from(spatial);
            if let Some(rank) = visible(id)? {
                if let Extent::Box(_, area, _) = &self.extent {
                    let found = bounds(schema.aspect(self.aspect)?, rows, id)?
                        .ok_or(Error::Corrupt("missing spatial source"))?;
                    let (min, max) = corners(*area);
                    if !worth_id::closed_extents_meet((&min, &max), (&found.0, &found.1)) {
                        continue;
                    }
                    probes.hits += 1;
                }
                found.push((rank, id, Vec::new()));
            }
        }
        found.sort_unstable();
        Ok(Observation::All(found))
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
    decl: &crate::schema::AspectDecl,
    rows: &RowSpace,
    id: EntityId,
) -> Result<Option<([f64; 3], [f64; 3])>, Error> {
    let [source, ..] = decl.index_sources() else {
        return Ok(None);
    };
    let source = field(rows, id, *source)?;
    let source = source.map(|c| c.materialize(rows.pages())).transpose()?;
    box_of(decl, source.as_deref())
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
