//! Reverse lanes for forward reachability. A search drops each discovered
//! posting from a path-copy scratch tree, so a dense key is visited once.
use super::{Arc, EntityId, Error, Footprint, Item, RankedFootprint};
use crate::pages::{PagedTreeStore, Pages};
use std::collections::{BTreeMap, BTreeSet};
use worth_ptree::{Count, PTree, Summary};

mod wire;
pub(crate) use wire::FootprintWire;
type Tree<K, V, S> = PTree<K, V, S, PagedTreeStore<K, V, S>>;

use worth_value::{FootprintBounds as Bounds, FootprintLane as Lane};
type Partition = (u64, Lane);
// Member lanes sit above every application cluster a placement uses.
const MEMBERS: u64 = u64::MAX;
// Two boxes of one item can share a lower corner without either containing the other.
type Key = (Partition, Bounds, Item);

#[derive(Clone, PartialEq)]
struct Envelope {
    first: Partition,
    last: Partition,
    min: u64,
    max: u64,
    area: Bounds,
}
#[derive(Clone, PartialEq)]
struct Cover(Option<Envelope>);
impl Summary<Key, ()> for Cover {
    fn empty() -> Self {
        Self(None)
    }
    fn entry(&(p, area, (r, _)): &Key, (): &()) -> Self {
        Self(Some(Envelope {
            first: p,
            last: p,
            min: r,
            max: r,
            area,
        }))
    }
    fn combine(&self, other: &Self) -> Self {
        let Some(a) = &self.0 else {
            return other.clone();
        };
        let Some(b) = &other.0 else {
            return self.clone();
        };
        let mut area = a.area;
        for (x, y) in area.low.iter_mut().zip(b.area.low) {
            *x = (*x).min(y)
        }
        for (x, y) in area.high.iter_mut().zip(b.area.high) {
            *x = (*x).max(y)
        }
        Self(Some(Envelope {
            first: a.first,
            last: b.last,
            min: a.min.min(b.min),
            max: a.max.max(b.max),
            area,
        }))
    }
}

pub(super) type Posting = (u64, u64, Arc<RankedFootprint>);
#[derive(Clone)]
pub(crate) struct FootprintIndex {
    layers: BTreeMap<u16, Layer>,
    pages: Pages,
    pub(super) rebuild: bool,
}

impl FootprintIndex {
    pub(crate) fn new(pages: &Pages) -> Self {
        Self {
            layers: BTreeMap::new(),
            pages: pages.clone(),
            rebuild: false,
        }
    }

    // A clean predecessor is not in the dispatched wave. Its persisted
    // image must still justify a read, even when only the reader ran. A
    // named member is resolved to the root that publishes it, so that
    // root is among the reader's own and covers the read.
    pub(super) fn require_edge(
        &self,
        schema: &super::Schema,
        (stage, writer_stage): (u16, u16),
        writer: EntityId,
        reader: EntityId,
    ) -> Result<(), Error> {
        // A later-stage read is justified by the very authored edge that
        // drained the lower rank. Its local layer number may differ.
        let posting = |id: EntityId| {
            let at = if writer_stage > stage {
                schema.prerequisite_stage(id.table()).ok_or_else(|| {
                    Error::Producer("missing authored prerequisite footprint".into())
                })?
            } else {
                stage
            };
            self.layers
                .get(&at)
                .ok_or(Error::FootprintViolation)?
                .get(id)?
                .ok_or(Error::FootprintViolation)
        };
        let (_, _, a) = posting(writer)?;
        let (_, _, b) = posting(reader)?;
        if !b.covers(writer, &a) {
            if writer_stage > stage {
                return Err(Error::Producer(
                    "read outside the ranked prerequisite footprint".into(),
                ));
            }
            return Err(Error::FootprintViolation);
        }
        Ok(())
    }

    pub(crate) fn layer(&mut self, stage: u16) -> &mut Layer {
        self.layers
            .entry(stage)
            .or_insert_with(|| Layer::new(&self.pages))
    }

    /// Every stage's roots that name `member`, now placed in `home`, and
    /// that its move can reschedule.
    pub(super) fn readers_of(
        &self,
        member: EntityId,
        home: Option<u64>,
    ) -> Result<Vec<(u16, EntityId)>, Error> {
        let mut found = Vec::new();
        for (&stage, layer) in &self.layers {
            let readers = layer.readers_of(member, home)?;
            found.extend(readers.into_iter().map(|id| (stage, id)));
        }
        Ok(found)
    }

    pub(super) fn remove(&mut self, id: EntityId) -> Result<(), Error> {
        for layer in self.layers.values_mut() {
            layer.remove(id)?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Layer {
    by_id: Tree<EntityId, Posting, Count>,
    reverse: Tree<Key, (), Cover>,
}

impl Layer {
    fn new(pages: &Pages) -> Self {
        Self {
            by_id: PTree::new(PagedTreeStore::over(pages)),
            reverse: PTree::new(PagedTreeStore::over(pages)),
        }
    }
    pub(super) fn get(&self, id: EntityId) -> Result<Option<Posting>, Error> {
        Ok(self.by_id.get(&id)?.map(|v| v.clone()))
    }
    fn change(
        &mut self,
        id: EntityId,
        (cluster, rank, value): &Posting,
        add: bool,
    ) -> Result<(), Error> {
        let mut visit = |partition, b: Bounds| {
            let key = (partition, b, (*rank, id));
            self.reverse = if add {
                self.reverse.insert(key, ())?
            } else {
                self.reverse.remove(&key)?
            };
            Ok::<_, Error>(())
        };
        let at = |lane| (*cluster, lane);
        visit(at(Lane::Population), Bounds::default())?;
        for source in value.roots().collect::<BTreeSet<_>>() {
            visit(at(Lane::Reader(source)), Bounds::default())?
        }
        // Any earlier root may still publish an unresolved member.
        if value.unresolved() && !matches!(value.extent(), Footprint::All) {
            visit(at(Lane::Barrier), Bounds::default())?
        }
        value
            .lanes()
            .try_for_each(|(lane, area)| visit(at(lane), area))?;
        // Members are found by entity alone: their publisher and partition
        // may both change while the reader's declaration does not.
        for member in value.members().collect::<BTreeSet<_>>() {
            visit((MEMBERS, Lane::Member(member)), Bounds::default())?
        }
        Ok(())
    }
    /// The roots whose posting names `member` without resolving to it,
    /// and that resolved it to a publisher or stand where it is placed
    /// now, in `home`. Any other reader resolves it to none either side of
    /// the move: no partition reschedules for another's rows.
    pub(super) fn readers_of(
        &self,
        member: EntityId,
        home: Option<u64>,
    ) -> Result<Vec<EntityId>, Error> {
        let p = (MEMBERS, Lane::Member(member));
        let mut found = Vec::new();
        self.reverse.visit(
            ..,
            |c| {
                c.0.as_ref()
                    .is_some_and(|e| (e.first..=e.last).contains(&p))
            },
            |&(part, _, (_, id)), _| {
                if part == p {
                    found.push(id)
                }
            },
        )?;
        let mut affected = Vec::with_capacity(found.len());
        for id in found {
            let Some((cluster, _, posting)) = self.get(id)? else {
                continue;
            };
            let published = (posting.resolution()).any(|(m, root)| m == member && root.is_some());
            if published || Some(cluster) == home {
                affected.push(id);
            }
        }
        Ok(affected)
    }
    pub(super) fn remove(&mut self, id: EntityId) -> Result<(), Error> {
        if let Some(v) = self.get(id)? {
            self.change(id, &v, false)?;
            self.by_id = self.by_id.remove(&id)?;
        }
        Ok(())
    }
    // Every image comes from `project_root`, which checked it.
    pub(super) fn put(&mut self, id: EntityId, posting: Posting) -> Result<(), Error> {
        if let Some(old) = self.get(id)? {
            if old == posting {
                return Ok(());
            }
            self.change(id, &old, false)?;
        }
        self.change(id, &posting, true)?;
        self.by_id = self.by_id.insert(id, posting)?;
        Ok(())
    }
    pub(super) fn take_successors(
        &mut self,
        cluster: u64,
        (rank, id): Item,
        limit: u64,
        value: &RankedFootprint,
    ) -> Result<Vec<(Item, Arc<RankedFootprint>)>, Error> {
        if rank.saturating_add(1) >= limit || self.reverse.is_empty() {
            return Ok(Vec::new());
        }
        let mut hits = std::collections::BTreeSet::new();
        let mut query = |lane, area: Bounds| -> Result<(), Error> {
            let p = (cluster, lane);
            self.reverse.visit(
                ..,
                |c| {
                    c.0.as_ref().is_some_and(|e| {
                        (e.first..=e.last).contains(&p)
                            && e.max > rank
                            && e.min < limit
                            && area.meets(e.area)
                    })
                },
                |&(part, b, item), ()| {
                    if part == p && rank < item.0 && item.0 < limit && area.meets(b) {
                        hits.insert(item);
                    }
                },
            )?;
            Ok(())
        };
        if matches!(value.extent(), Footprint::All) {
            query(Lane::Population, Bounds::default())?;
        } else {
            query(Lane::Reader(id), Bounds::default())?;
            query(Lane::Barrier, Bounds::default())?;
            value
                .lanes()
                .try_for_each(|(lane, area)| query(lane, area))?;
        }
        hits.into_iter()
            .map(|item| {
                let (_, _, v) = self
                    .get(item.1)?
                    .ok_or(Error::Corrupt("missing reachable posting"))?;
                self.remove(item.1)?;
                Ok((item, v))
            })
            .collect()
    }
}
