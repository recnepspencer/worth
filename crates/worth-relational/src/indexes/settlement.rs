//! A producer observes a partition, a rank ceiling and a closed extent.
//! A seek contracts to the winning key before either region or fence.
use super::{IndexProbe, IndexQuery, IndexSet};
use crate::regions::{corners, in_scope, Extent, Lane, RowRegion};
use crate::rows::{
    aspect_key, directory_key, source_record, DirectoryRow, EmissionSource, RowSpace, StoredCell,
};
use crate::schema::{ProbeRows, Schema};
use crate::Error;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

/// Transient work carried with a wave until its result is accepted.
#[derive(Clone, Default)]
pub(crate) struct Probes {
    pub(crate) pair_checks: u64,
    pub(crate) spatial: u64,
    pub(crate) candidates: u64,
    pub(crate) hits: u64,
}

type Entry = (u64, EntityId, Vec<u8>);

/// A first-row fence holds its answer inline, even on a large tie.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Observation {
    First(Option<Entry>),
    All(Vec<Entry>),
    Reduction(Vec<u8>),
}

impl Observation {
    pub(crate) fn entries(&self) -> &[Entry] {
        match self {
            Self::First(hit) => hit.as_slice(),
            Self::All(entries) => entries,
            // A reduction has no individual winning rows. Its supplier
            // must have completed in an earlier settlement stage.
            Self::Reduction(_) => &[],
        }
    }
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
        let parent = if let Some(via) = schema.rank_parent(id.table()) {
            let parent = field(rows, id, via)?
                .as_ref()
                .and_then(crate::rows::named)
                .ok_or(Error::Schema("missing rank parent"))?;
            if parent.table() != schema.aspect(key)?.table()
                || rows.placement(parent)? != rows.placement(id)?
            {
                return Err(Error::Schema("rank parent outside disclosure partition"));
            }
            Some(parent)
        } else {
            None
        };
        return match field(rows, parent.unwrap_or(id), key)?
            .as_ref()
            .and_then(StoredCell::inline)
        {
            Some([Value::UInt(rank)]) => Ok((*rank, parent)),
            _ => Err(Error::Schema("missing indexed rank")),
        };
    }
    Ok((0, None))
}

impl RowRegion {
    /// Answers a producer's probe and names the region the answer rests on,
    /// even when it found nothing.
    pub(crate) fn select(
        view @ (schema, indexes, rows): (&Schema, &IndexSet, &RowSpace),
        lane: Lane,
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
        let region = |extent| Self {
            projected: crate::FieldSelection::Fields(Default::default()),
            lane,
            limit,
            predecessor: predecessor.map(Box::new),
            extent,
        };
        let ids = match output {
            ProbeRows::First(first) => {
                let (mut range, predecessor) = super::neighbor::search(&query)?;
                let search = (&range, predecessor);
                let entry = indexes.nearest_first(schema, rows, lane, limit, search)?;
                let hit = entry.map(|(_, id, key)| (key, id));
                if let Some((key, id)) = &hit {
                    range.contract(predecessor, key.clone());
                    *first = Some(*id);
                }
                return Ok(region(Extent::First(range, predecessor, hit.map(Box::new))));
            }
            ProbeRows::All(ids, _) => ids,
        };
        let selected = match query {
            IndexQuery::Stab(p) => region(Extent::Point(p)),
            IndexQuery::Overlap(_, (lo, hi), key) => region(Extent::Box(
                (lo.map(f64::to_bits), hi.map(f64::to_bits)),
                key,
            )),
            IndexQuery::Neighbor { .. } => {
                let (found, range) = indexes.nearest(schema, lane, &query, visible)?;
                *ids = found;
                return Ok(region(Extent::Gap(range)));
            }
            IndexQuery::Exact(k) => region(Extent::Keys(k.clone(), k)),
            IndexQuery::Range(lo, hi) => region(Extent::Keys(lo, hi)),
            IndexQuery::All(_) | IndexQuery::Any(_) | IndexQuery::Spatial(_) => {
                return Err(Error::Schema("unsupported producer probe"))
            }
        };
        probes.spatial += u64::from(matches!(selected.extent, Extent::Box(..)));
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
        let mut found = Vec::new();
        let (limit, predecessor) = (self.limit, self.predecessor.as_deref().copied());
        let visible = |id| position(schema, rows, id).map(|p| in_scope(p, limit, predecessor));
        let query = match &self.extent {
            Extent::Keys(lo, hi) => IndexQuery::Range(lo.clone(), hi.clone()),
            Extent::Point(p) => IndexQuery::Stab(p.clone()),
            Extent::Box(bits, key) => {
                let (min, max) = corners(*bits);
                let cover = Aabb::quantize(min, max).ok_or(Error::Schema("invalid probe box"))?;
                IndexQuery::Overlap(cover, (min, max), key.clone())
            }
            Extent::Every(_) | Extent::Any(_) | Extent::Grid(_) => {
                return Err(Error::Schema("unsupported producer probe"))
            }
            Extent::First(range, predecessor, _) => {
                let search = (range, *predecessor);
                return indexes
                    .nearest_first(schema, rows, self.lane, self.limit, search)
                    .map(Observation::First);
            }
            Extent::Reduction(owner, key) => {
                let slot = schema.group_slot(self.lane.aspect())?;
                return indexes
                    .reduction(schema, slot, *owner, key)
                    .map(Observation::Reduction);
            }
            Extent::Gap(range) => {
                indexes.listed(schema, self.lane, range, false, |(key, id)| {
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
        for id in indexes.answer(schema, &query, self.lane)? {
            probes.candidates += u64::from(spatial);
            if let Some(rank) = visible(id)? {
                if let Extent::Box(area, _) = &self.extent {
                    let found = bounds(schema.aspect(self.lane.aspect())?, rows, id)?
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
            region: self.clone(),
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
