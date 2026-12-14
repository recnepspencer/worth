//! Reverse lanes for forward reachability. A search drops each discovered
//! posting from a path-copy scratch tree, so a dense key is visited once.
use super::{Arc, EntityId, Error, Footprint, Item, RankedFootprint};
use worth_ptree::{Count, HeapNodeStore, PTree, Summary};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lane {
    Population,
    Barrier,
    Key(u64),
    Reader(EntityId),
    Interval,
    Spatial,
}

type Axis = [u64; 3];
type Partition = (u64, Lane);
type Key = (Partition, Axis, Item);

#[derive(Clone, Copy, Default)]
struct Bounds {
    low: Axis,
    high: Axis,
}
impl Bounds {
    fn meets(self, other: Self) -> bool {
        self.low.iter().zip(other.high).all(|(&a, b)| a <= b)
            && other.low.iter().zip(self.high).all(|(&a, b)| a <= b)
    }
}

#[derive(Clone)]
struct Envelope {
    first: Partition,
    last: Partition,
    min: u64,
    max: u64,
    area: Bounds,
}
#[derive(Clone)]
struct Cover(Option<Envelope>);
impl Summary<Key, Bounds> for Cover {
    fn empty() -> Self {
        Self(None)
    }
    fn entry(&(p, _, (r, _)): &Key, &area: &Bounds) -> Self {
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

pub(super) fn ordered(x: f64) -> u64 {
    let bits = (x + 0.0).to_bits();
    if bits >> 63 == 0 {
        bits ^ (1 << 63)
    } else {
        !bits
    }
}
pub(super) fn signed(x: i64) -> u64 {
    x.cast_unsigned() ^ (1 << 63)
}

fn lanes(value: &RankedFootprint, mut visit: impl FnMut(Lane, Bounds)) {
    match value.extent() {
        Footprint::All => visit(Lane::Barrier, Bounds::default()),
        Footprint::Keys(keys) => {
            for &k in keys {
                visit(Lane::Key(k), Bounds::default())
            }
        }
        Footprint::Interval { low, high } => visit(
            Lane::Interval,
            Bounds {
                low: [signed(*low), 0, 0],
                high: [signed(*high), 0, 0],
            },
        ),
        Footprint::SpatialBox3D { min, max } => visit(
            Lane::Spatial,
            Bounds {
                low: min.map(ordered),
                high: max.map(ordered),
            },
        ),
    }
}

pub(super) type Posting = (u64, u64, Arc<RankedFootprint>);
#[derive(Clone)]
pub(crate) struct FootprintIndex {
    pub(super) by_id: PTree<EntityId, Posting, Count>,
    reverse: PTree<Key, Bounds, Cover>,
}
impl Default for FootprintIndex {
    fn default() -> Self {
        Self {
            by_id: PTree::new(HeapNodeStore::new()),
            reverse: PTree::new(HeapNodeStore::new()),
        }
    }
}

impl FootprintIndex {
    pub(super) fn get(&self, id: EntityId) -> Option<Posting> {
        let Ok(value) = self.by_id.get(&id);
        value.map(|v| v.clone())
    }
    fn change(&mut self, id: EntityId, (cluster, rank, value): &Posting, add: bool) {
        let mut visit = |lane, b: Bounds| {
            let key = ((*cluster, lane), b.low, (*rank, id));
            let Ok(next) = if add {
                self.reverse.insert(key, b)
            } else {
                self.reverse.remove(&key)
            };
            self.reverse = next;
        };
        visit(Lane::Population, Bounds::default());
        for &source in value.references() {
            visit(Lane::Reader(source), Bounds::default())
        }
        lanes(value, &mut visit);
    }
    pub(crate) fn remove(&mut self, id: EntityId) {
        if let Some(v) = self.get(id) {
            self.change(id, &v, false);
            let Ok(next) = self.by_id.remove(&id);
            self.by_id = next;
        }
    }
    pub(super) fn put(&mut self, id: EntityId, posting: Posting) {
        self.remove(id);
        self.change(id, &posting, true);
        let Ok(next) = self.by_id.insert(id, posting);
        self.by_id = next;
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
        let mut query = |lane, area: Bounds| {
            let p = (cluster, lane);
            let Ok(_) = self.reverse.visit(
                ..,
                |c| {
                    c.0.as_ref().is_some_and(|e| {
                        (e.first..=e.last).contains(&p)
                            && e.max > rank
                            && e.min < limit
                            && area.meets(e.area)
                    })
                },
                |&(part, _, item), &b| {
                    if part == p && rank < item.0 && item.0 < limit && area.meets(b) {
                        hits.insert(item);
                    }
                },
            );
        };
        if matches!(value.extent(), Footprint::All) {
            query(Lane::Population, Bounds::default());
        } else {
            query(Lane::Reader(id), Bounds::default());
            query(Lane::Barrier, Bounds::default());
            lanes(value, &mut query);
        }
        hits.into_iter()
            .map(|item| {
                let (_, _, v) = self
                    .get(item.1)
                    .ok_or(Error::Corrupt("missing reachable posting"))?;
                self.remove(item.1);
                Ok((item, v))
            })
            .collect()
    }
}
