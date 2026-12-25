//! Reverse postings for settled predicates. The same immutable trees fork
//! with the graph. Only a changed owner, extent and rank can reach a reader.
mod stats;
use super::{DerivedState, Target};
use crate::indexes::{
    box_of, corners, field, interval, keys_of, meets, position, Extent, IndexSet, KeyProbe, Wanted,
    Watch,
};
use crate::rows::{source_record, RowChange, RowSpace};
use crate::schema::{AspectDecl, IndexDecl, Schema};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Count, HeapNodeStore, PTree, Summary};

type Partition = (u32, EntityId);
type Bounds = ([f64; 3], [f64; 3]);
pub(super) type Key = (Partition, Vec<u8>, (u64, Target, u64));

#[derive(Clone)]
pub(super) struct Subscriptions {
    forward: PTree<Target, Vec<Watch>, Count>,
    reverse: PTree<Key, Watch, Cover>,
}
impl Default for Subscriptions {
    fn default() -> Self {
        Self {
            forward: PTree::new(HeapNodeStore::new()),
            reverse: PTree::new(HeapNodeStore::new()),
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Cover(Option<Envelope>);
#[derive(Clone, PartialEq)]
struct Envelope {
    first: Partition,
    last: Partition,
    limit: u64,
    low: Vec<u8>,
    high: Option<Vec<u8>>,
    area: Option<Bounds>,
}

impl Watch {
    fn span(&self) -> (Vec<u8>, Option<Vec<u8>>, Option<Bounds>) {
        match &self.extent {
            Extent::Gap(range) | Extent::First(range, ..) => {
                let (low, high) = range.envelope();
                (low, high, None)
            }
            Extent::Keys(lo, hi) => (lo.ordered_key().unwrap_or_default(), hi.ordered_key(), None),
            Extent::Point(p) => {
                let key = p.ordered_key().unwrap_or_default();
                (key.clone(), Some(key), None)
            }
            Extent::Box(_, area) => {
                let bits = area.0.first().copied().unwrap_or_default();
                let ordered = if bits >> 63 == 0 {
                    bits ^ (1 << 63)
                } else {
                    !bits
                };
                (ordered.to_be_bytes().to_vec(), None, Some(corners(*area)))
            }
        }
    }
    pub(super) fn key(&self, target: Target, i: usize) -> Key {
        (
            (self.aspect.get(), self.owner),
            self.span().0,
            (self.limit, target, worth_id::usize_to_u64(i)),
        )
    }
}

impl Summary<Key, Watch> for Cover {
    fn empty() -> Self {
        Self(None)
    }
    fn entry(key: &Key, watch: &Watch) -> Self {
        let (low, high, area) = watch.span();
        Self(Some(Envelope {
            first: key.0,
            last: key.0,
            limit: key.2 .0,
            low,
            high,
            area,
        }))
    }
    fn combine(&self, right: &Self) -> Self {
        let Some(a) = &self.0 else {
            return right.clone();
        };
        let Some(b) = &right.0 else {
            return self.clone();
        };
        let area = match (a.area, b.area) {
            (Some((mut low, mut high)), Some((lo, hi))) => {
                for (x, y) in low.iter_mut().zip(lo) {
                    *x = x.min(y);
                }
                for (x, y) in high.iter_mut().zip(hi) {
                    *x = x.max(y);
                }
                Some((low, high))
            }
            (a, b) => a.or(b),
        };
        Self(Some(Envelope {
            first: a.first,
            last: b.last,
            limit: a.limit.max(b.limit),
            low: std::cmp::min(&a.low, &b.low).clone(),
            high: a
                .high
                .as_ref()
                .zip(b.high.as_ref())
                .map(|(x, y)| x.max(y).clone()),
            area,
        }))
    }
}

#[derive(PartialEq)]
enum Image {
    Box(Bounds),
    Interval(Vec<u8>, Vec<u8>),
    Key(Vec<u8>),
    Keys(BTreeSet<Vec<u8>>),
}

#[derive(PartialEq)]
struct Posting {
    partition: Partition,
    rank: u64,
    root: Option<EntityId>,
    image: Image,
}
impl Posting {
    fn read(
        schema: &Schema,
        rows: &RowSpace,
        id: EntityId,
        decl: IndexDecl,
        via: SchemaAspectId,
    ) -> Result<Option<Self>, Error> {
        let aspect = decl.aspect();
        let Some(owner) = field(rows, id, via)?.as_ref().and_then(crate::rows::named) else {
            return Ok(None);
        };
        let index = schema.aspect(aspect)?;
        // Only the indexed fields load: a spilled sibling is never read.
        let cell = if matches!(decl, IndexDecl::Spatial { .. }) {
            None
        } else {
            field(rows, id, aspect)?
        };
        let slot = |at| {
            cell.as_ref()
                .and_then(|c| c.slot(at))
                .map(|s| s.materialize(rows.pages()))
                .transpose()
        };
        let image = match decl {
            IndexDecl::Spatial { .. } => {
                let [source] = index.index_sources() else {
                    return Ok(None);
                };
                let source = field(rows, id, *source)?;
                let source = source.map(|c| c.materialize(rows.pages())).transpose()?;
                box_of(index, source.as_deref())?.map(Image::Box)
            }
            IndexDecl::Interval { low, high, .. } => slot(low)?
                .zip(slot(high)?)
                .and_then(|(a, b)| interval(&a, &b))
                .map(|(lo, hi)| Image::Interval(lo, hi)),
            IndexDecl::Ordered { field, .. } => {
                slot(field)?.and_then(|k| k.ordered_key()).map(Image::Key)
            }
            IndexDecl::Multikey { .. } if schema.emitted(id.table()) => {
                let Some(cell) = cell else { return Ok(None) };
                let fields = cell.materialize(rows.pages())?;
                let keys = IndexSet::row_keys(schema, &decl, &fields, rows.pages())?;
                Some(Image::Keys(keys_of(&keys)))
            }
            IndexDecl::GroupSum { .. }
            | IndexDecl::Text { .. }
            | IndexDecl::Arena { .. }
            | IndexDecl::Multikey { .. } => None,
        };
        let Some(image) = image else { return Ok(None) };
        let (rank, root) = position(schema, rows, id)?;
        Ok(Some(Self {
            partition: (aspect.get(), owner),
            rank,
            root,
            image,
        }))
    }

    fn enters(&self, cover: &Cover) -> bool {
        cover.0.as_ref().is_some_and(|c| {
            if !(c.first..=c.last).contains(&self.partition) || self.rank > c.limit {
                return false;
            }
            let overlaps = |lo: &Vec<u8>, hi: &Vec<u8>| {
                &c.low <= hi && c.high.as_ref().is_none_or(|high| high >= lo)
            };
            match &self.image {
                Image::Box(area) => c.area.is_some_and(|q| meets(&q, area)),
                Image::Interval(lo, hi) => overlaps(lo, hi),
                Image::Key(k) => overlaps(k, k),
                Image::Keys(keys) => keys.iter().any(|k| overlaps(k, k)),
            }
        })
    }

    fn matches(&self, watch: &Watch, id: EntityId) -> bool {
        self.partition == (watch.aspect.get(), watch.owner)
            && crate::indexes::in_scope((self.rank, self.root), watch.limit, watch.predecessor)
                .is_some()
            && match (&self.image, &watch.extent) {
                (Image::Box(area), Extent::Box(_, q)) => meets(area, &corners(*q)),
                (Image::Interval(lo, hi), Extent::Point(p)) => {
                    p.ordered_key().is_some_and(|key| lo <= &key && &key <= hi)
                }
                (Image::Keys(keys), Extent::Keys(lo, hi)) => {
                    Wanted::of(KeyProbe::Range(lo, hi)).matches(keys)
                }
                (Image::Key(k), Extent::Gap(range)) => range.contains(k),
                (Image::Key(k), Extent::First(range, _, hit)) => {
                    range.contains(k)
                        && !hit
                            .as_ref()
                            .is_some_and(|(key, winner)| k == key && id > *winner)
                }
                _ => false,
            }
    }
}

impl Subscriptions {
    pub(super) fn get(&self, target: Target) -> Vec<Watch> {
        let Ok(found) = self.forward.get(&target);
        found.map(|v| v.clone()).unwrap_or_default()
    }

    pub(super) fn replace(&mut self, target: Target, next: Vec<Watch>) {
        let old = self.get(target);
        if old == next {
            return;
        }
        for (i, watch) in old.iter().enumerate() {
            let Ok(tree) = self.reverse.remove(&watch.key(target, i));
            self.reverse = tree;
        }
        for (i, watch) in next.iter().enumerate() {
            let Ok(tree) = self.reverse.insert(watch.key(target, i), watch.clone());
            self.reverse = tree;
        }
        let Ok(tree) = if next.is_empty() {
            self.forward.remove(&target)
        } else {
            self.forward.insert(target, next)
        };
        self.forward = tree;
    }

    pub(super) fn affected(
        &self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[&RowChange],
        causes: Option<&mut super::wave::WakeCauses>,
    ) -> Result<BTreeSet<Target>, Error> {
        let fault = |never| match never {};
        affected(&self.reverse, schema, rows, changes, causes, fault)
    }
}

pub(super) fn affected<N: worth_ptree::NodeStore<Key, Watch, Cover>>(
    reverse: &PTree<Key, Watch, Cover, N>,
    schema: &Schema,
    rows: (&RowSpace, &RowSpace),
    changes: &[&RowChange],
    mut causes: Option<&mut super::wave::WakeCauses>,
    fault: impl Fn(N::Error) -> Error,
) -> Result<BTreeSet<Target>, Error> {
    let mut wake = BTreeSet::new();
    if reverse.is_empty() {
        return Ok(wake);
    }
    changed_postings(schema, rows, changes, |index, id, old, new| {
        for (root, other) in [(&old, &new), (&new, &old)] {
            let Some(post) = root else { continue };
            let mut record = |key: &Key, w: &Watch| {
                if !post.matches(w, id)
                    || other.as_ref().is_some_and(|p| {
                        p.rank == post.rank
                            && p.matches(w, id)
                            && !matches!(post.image, Image::Key(_))
                    })
                {
                    return;
                }
                let target = key.2 .1;
                wake.insert(target);
                if let Some(causes) = &mut causes {
                    let emitter = schema.emitter(index.table());
                    causes.note(target, w, emitter, index.index_sources());
                }
            };
            reverse
                .visit(.., |c| post.enters(c), &mut record)
                .map_err(&fault)?;
        }
        Ok(())
    })?;
    Ok(wake)
}

fn changed_postings(
    schema: &Schema,
    rows: (&RowSpace, &RowSpace),
    changes: &[&RowChange],
    mut visit: impl FnMut(&AspectDecl, EntityId, Option<Posting>, Option<Posting>) -> Result<(), Error>,
) -> Result<(), Error> {
    for &decl in schema.indexes() {
        let aspect = decl.aspect();
        let Some(via) = schema.index_owner(aspect) else {
            continue;
        };
        let index = schema.aspect(aspect)?;
        let rank = schema.rank_field(index.table());
        let relevant = |a| {
            a == via
                || Some(a) == rank
                || a == aspect
                || index.spatial_bounds().is_some() && index.index_sources().contains(&a)
        };
        let mut touched = BTreeSet::new();
        for change in changes {
            let key = change.key;
            let id = key.entity();
            if id.table() == index.table()
                && (key == source_record(id) || key.bundled() && relevant(key.aspect()))
            {
                touched.insert(id);
            }
        }
        for id in touched {
            let old = Posting::read(schema, rows.0, id, decl, via)?;
            let new = Posting::read(schema, rows.1, id, decl, via)?;
            if old == new {
                continue;
            }
            visit(index, id, old, new)?;
        }
    }
    Ok(())
}

impl crate::pages::PageCodec for Cover {
    type Wire = (
        ((Partition, Partition), u64),
        ((Vec<u8>, Option<Vec<u8>>), Option<([u64; 3], [u64; 3])>),
    );
    fn wire(&self, _: &mut crate::pages::Outgoing<'_>) -> Result<Self::Wire, Error> {
        let c = self.0.as_ref().ok_or(Error::Corrupt("empty watch cover"))?;
        let area = c
            .area
            .map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits)));
        let keys = (c.low.clone(), c.high.clone());
        Ok((((c.first, c.last), c.limit), (keys, area)))
    }
    fn unwire(
        (((first, last), limit), ((low, high), area)): Self::Wire,
        _: &mut crate::pages::Incoming<'_>,
    ) -> Result<Self, Error> {
        if first > last {
            return Err(Error::Corrupt("invalid watch partitions"));
        }
        Ok(Self(Some(Envelope {
            first,
            last,
            limit,
            low,
            high,
            area: area.map(corners),
        })))
    }
}
