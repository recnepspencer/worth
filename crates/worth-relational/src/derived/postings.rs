//! One interval per target and lower bound, including absent keys, empty scans,
//! rank gaps and the cluster scans behind spatial and interval probes.
//! Output ownership also indexes producers a new read may demand.
use super::delta::{Entry, Replacement};
use super::parts::ColdParts;
use super::persist::Read;
use super::state::Target;
use super::subscriptions::{Cover, Key};
use crate::indexes::Watch;
use crate::pages::{
    put_tree, take_tree, Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, TreeWire,
};
use crate::rows::{RowKey, RowSpace};
use crate::schema::Schema;
use crate::Error;
use std::collections::BTreeSet;
use worth_ptree::{Count, Edit, Interval, IntervalEdit, IntervalIndex, IntervalSummary, PTree};

type Reverse = IntervalIndex<
    RowKey,
    Target,
    PagedTreeStore<(RowKey, Target), RowKey, IntervalSummary<RowKey>>,
>;
type ProbePostings = PTree<Key, Watch, Cover, PagedTreeStore<Key, Watch, Cover>>;
type Owners = PTree<RowKey, Target, Count, PagedTreeStore<RowKey, Target, Count>>;
pub(super) type PostingWire = (
    TreeWire<<IntervalSummary<RowKey> as PageCodec>::Wire>,
    TreeWire<u64>,
    TreeWire<<Cover as PageCodec>::Wire>,
);

impl PageCodec for IntervalSummary<RowKey> {
    type Wire = (u64, (Option<RowKey>, Option<RowKey>));
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((
            self.count(),
            (self.lowest().copied(), self.highest().copied()),
        ))
    }
    fn unwire((count, (low, high)): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        if low.is_none() || low > high {
            return Err(Error::Corrupt("derived posting bounds"));
        }
        Ok(Self::new(count, low, high))
    }
    fn validate_length(&self, len: usize) -> Result<(), Error> {
        if self.count() != worth_id::usize_to_u64(len) {
            return Err(Error::Corrupt("derived posting count"));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Postings {
    reverse: Reverse,
    pub(super) watches: ProbePostings,
    pub(super) owners: Owners,
}

impl Postings {
    pub(super) fn new(pages: &Pages) -> Self {
        Self {
            reverse: IntervalIndex::new(PagedTreeStore::over(pages)),
            watches: PTree::new(PagedTreeStore::over(pages)),
            owners: PTree::new(PagedTreeStore::over(pages)),
        }
    }
    pub(super) fn wire(&self, out: &mut Outgoing<'_>) -> Result<PostingWire, Error> {
        Ok((
            put_tree(self.reverse.tree(), out)?,
            put_tree(&self.owners, out)?,
            put_tree(&self.watches, out)?,
        ))
    }
    pub(super) fn take(
        (reverse, owners, watches): PostingWire,
        input: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        Ok(Self {
            reverse: IntervalIndex::from_tree(take_tree(reverse, input)?),
            owners: take_tree(owners, input)?,
            watches: take_tree(watches, input)?,
        })
    }
    pub(super) fn readers(&self, key: RowKey, pending: &mut Vec<Target>) -> Result<(), Error> {
        self.reverse
            .stab(&key, |target, _, _| pending.push(*target))?;
        Ok(())
    }

    pub(super) fn edit(&mut self, changes: &[Replacement], forward: bool) -> Result<(), Error> {
        let mut outputs = Vec::new();
        let mut watches = Vec::new();
        // Release all old keys before inserting new ones (rank swaps).
        for insert in [false, true] {
            for (target, (before, after)) in changes {
                let (old, new) = if insert == forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let Some((key, settled)) = new else { continue };
                if old.as_ref().is_none_or(|o| o.0 != *key) {
                    outputs.push(if insert {
                        Edit::Put(*key, *target)
                    } else {
                        Edit::Remove(*key)
                    });
                }
                for (i, watch) in settled.watches.iter().enumerate() {
                    if old.as_ref().and_then(|o| o.1.watches.get(i)) != Some(watch) {
                        let key = watch.key(*target, i);
                        watches.push(if insert {
                            Edit::Put(key, watch.clone())
                        } else {
                            Edit::Remove(key)
                        });
                    }
                }
            }
        }
        self.watches = self.watches.edit_batch(watches)?;
        self.edit_reads(changes, forward)?;
        self.owners = self.owners.edit_batch(outputs)?;
        Ok(())
    }

    fn edit_reads(&mut self, changes: &[Replacement], forward: bool) -> Result<(), Error> {
        let mut reads = Vec::new();
        for (target, (before, after)) in changes {
            let (old, new) = if forward {
                (before, after)
            } else {
                (after, before)
            };
            let prior = intervals(old)?;
            let next = intervals(new)?;
            for &(low, _) in &prior {
                if next.binary_search_by_key(&low, |pair| pair.0).is_err() {
                    reads.push((low, *target, None));
                }
            }
            for (low, high) in next {
                if prior.binary_search(&(low, high)).is_err() {
                    reads.push((low, *target, Some(high)));
                }
            }
        }
        // Sort borrowed bounds into tree order before expanding to owned
        // edits. This keeps the tree's merge scratch bounded even when a
        // single target records millions of reads.
        reads.sort_unstable();
        for batch in reads.chunks(16 * 1024) {
            let mut edits = Vec::with_capacity(batch.len());
            for &(low, id, high) in batch {
                edits.push(match high {
                    Some(high) => IntervalEdit::Put(id, Interval::new(*low, *high)?),
                    None => IntervalEdit::Remove(id, *low),
                });
            }
            self.reverse = self.reverse.edit_batch(edits)?;
        }
        Ok(())
    }

    pub(super) fn demanded(
        &self,
        low: RowKey,
        high: RowKey,
        part: Option<RowKey>,
        into: &mut BTreeSet<Target>,
    ) -> Result<(), Error> {
        self.owners.visit(
            low..=high,
            |_| true,
            |key, target| {
                if part.is_none_or(|p| p.aspect() == key.aspect()) {
                    into.insert(*target);
                }
            },
        )?;
        Ok(())
    }
}

// For one reader, intervals with a common low have exactly the same
// union as the widest one. Only the forward record needs read order and
// multiplicity. Diff the unions so a removed maximum exposes its successor.
fn intervals(entry: &Option<Entry>) -> Result<Vec<(&RowKey, &RowKey)>, Error> {
    let Some((_, settled)) = entry else {
        return Ok(Vec::new());
    };
    let mut bounds: Vec<_> = settled.reads.iter().map(interval).collect();
    // A wider valid interval must never mask an inverted one on replay.
    if bounds.iter().any(|(low, high)| low > high) {
        return Err(worth_ptree::Error::InvertedInterval.into());
    }
    bounds.sort_unstable();
    bounds.dedup_by(|later, earlier| {
        if earlier.0 != later.0 {
            return false;
        }
        earlier.1 = later.1;
        true
    });
    Ok(bounds)
}

fn interval(read: &Read) -> (&RowKey, &RowKey) {
    match read {
        Read::Row { key, .. } | Read::Output { row: key, .. } => (key, key),
        Read::Range { low, high, .. } => (low, high),
    }
}

// For tiny heads the target leaf itself is the complete posting list.
// Bound the inline representation independently of tree height.
pub(super) const INLINE: usize = 8;
impl ColdParts {
    pub(super) fn indexed(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        pages: &Pages,
    ) -> Result<Postings, Error> {
        if let Some(index) = &self.postings {
            return Ok(index.clone());
        }
        if self.tree.len() > INLINE {
            return Err(Error::Corrupt("missing derived postings"));
        }
        let mut postings = Postings::new(pages);
        let mut edits = Vec::new();
        for (target, value) in self.entries()? {
            let part = value.ok_or(Error::Corrupt("unsettled checkpoint target"))?;
            let entry: Entry = (super::subset::output(schema, rows, target)?, part);
            edits.push((target, (None, Some(entry))));
        }
        postings.edit(&edits, true)?;
        Ok(postings)
    }
}
