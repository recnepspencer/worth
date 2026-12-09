//! The Tier-2 memo: outputs of pure producers, addressed by the content of
//! what they read rather than by where they ran.
//!
//! An entry records a recipe's exact reads — each read's target and the
//! value or row it saw — and the output they produced. A fresh node naming
//! the recipe reuses the output when every recorded read would see the same
//! content now, in its own graph. Only [`FreshNode`]s can name a recipe, so a
//! history-dependent output, which is a fact about one node's past rather
//! than about its reads, never enters or leaves the memo.
//!
//! An evaluation that scanned a range is never memoized. A range summary
//! (row count and newest stamp) identifies the rows only within one graph's
//! history: two graphs, or two forks, can remove different rows in the same
//! commit and be left with equal summaries over different content. Within a
//! graph, scans stay cheap to keep current through their Tier-1 range
//! dependency. Nor is an evaluation that read an async node: what an async
//! node serves is more than its value.
//!
//! An entry keeps a copy of each row its recipe read, since a row's stamp
//! names its content only within one history; rows a memoized recipe never
//! read are never copied.
//!
//! [`FreshNode`]: crate::FreshNode

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{Count, CountAndMaxStamp, HeapNodeStore, NodeStore, PTree, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
use crate::graph::Graph;
use crate::Error;

/// Names one pure computation, whichever node or graph runs it. Two nodes
/// may name one recipe only if they compute the same function of the same
/// reads.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RecipeId(u64);

impl RecipeId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A content-addressed memo of pure outputs. It is a persistent value:
/// cloning it is O(1) and the clone shares every entry, so a graph forked
/// from another, or built with a copy of another's cache, reuses its
/// evaluations without any lock between them. Recipes live in a persistent
/// tree, so recording an entry after a fork copies one path and one
/// recipe's entries, never the other recipes.
///
/// Each recipe keeps its `per_recipe` most recent entries; older ones are
/// evicted first.
pub struct TierTwoCache<K, V, R = Stamp> {
    per_recipe: usize,
    entries: PTree<RecipeId, Recent<K, V, R>, Count>,
}

/// One recipe's entries, newest first.
type Recent<K, V, R> = Arc<VecDeque<Arc<Entry<K, V, R>>>>;

impl<K, V, R> Clone for TierTwoCache<K, V, R> {
    fn clone(&self) -> Self {
        Self {
            per_recipe: self.per_recipe,
            entries: self.entries.clone(),
        }
    }
}

pub(crate) struct Entry<K, V, R> {
    reads: Vec<Observed<K, V, R>>,
    output: Option<V>,
}

/// One read and the content it saw.
enum Observed<K, V, R> {
    /// The node by id, so a node declared into a removed node's slot is
    /// never taken for the node read.
    Node {
        node: NodeId,
        tolerant: bool,
        value: Option<V>,
    },
    Row {
        source: usize,
        key: K,
        aspects: AspectMask,
        row: Option<R>,
    },
}

impl<K, V, R> TierTwoCache<K, V, R> {
    pub fn new(per_recipe: NonZeroUsize) -> Self {
        Self {
            per_recipe: per_recipe.get(),
            entries: PTree::new(HeapNodeStore::new()),
        }
    }

    /// How many entries the memo holds across recipes.
    pub fn len(&self) -> usize {
        self.entries
            .iter()
            .map(|recipe| {
                let Ok((_, entries)) = recipe;
                entries.len()
            })
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<K, V, R> TierTwoCache<K, V, R>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
{
    /// The output and reads of an entry for `recipe` whose every read sees
    /// the same content in `graph` now, newest entry first.
    pub(crate) fn lookup<N>(
        &self,
        graph: &Graph<K, V, R, N>,
        recipe: RecipeId,
    ) -> Result<Option<(Option<V>, Vec<Dep<K>>)>, Error<N::Error>>
    where
        N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send>
            + Clone
            + Send
            + Sync,
    {
        let Ok(found) = self.entries.get(&recipe);
        let Some(entries) = found else {
            return Ok(None);
        };
        for entry in entries.iter() {
            if still_seen_all(&entry.reads, graph)? {
                let deps = entry
                    .reads
                    .iter()
                    .map(|read| graph.reobserved(&read.as_dep()))
                    .collect::<Result<_, _>>()?;
                return Ok(Some((entry.output.clone(), deps)));
            }
        }
        Ok(None)
    }

    /// Records an entry for `recipe`.
    pub(crate) fn insert(&mut self, entry: Entry<K, V, R>, recipe: RecipeId) {
        let Ok(found) = self.entries.get(&recipe);
        let mut recent: VecDeque<_> = found.map_or_else(VecDeque::new, |entries| {
            entries.iter().take(self.per_recipe - 1).cloned().collect()
        });
        recent.push_front(Arc::new(entry));
        let Ok(entries) = self.entries.insert(recipe, Arc::new(recent));
        self.entries = entries;
    }

    /// The entry recording that `deps`, as `graph` holds them now, produced
    /// `output`; none if they include a range scan or an async node.
    pub(crate) fn entry<N>(
        graph: &Graph<K, V, R, N>,
        deps: &[Dep<K>],
        output: Option<V>,
    ) -> Result<Option<Entry<K, V, R>>, Error<N::Error>>
    where
        N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send>
            + Clone
            + Send
            + Sync,
    {
        let mut reads = Vec::with_capacity(deps.len());
        for dep in deps {
            match Observed::of(graph, dep)? {
                Some(read) => reads.push(read),
                None => return Ok(None),
            }
        }
        Ok(Some(Entry { reads, output }))
    }
}

fn still_seen_all<K, V, R, N>(
    reads: &[Observed<K, V, R>],
    graph: &Graph<K, V, R, N>,
) -> Result<bool, Error<N::Error>>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    for read in reads {
        if !read.still_seen(graph)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl<K, V, R> Observed<K, V, R>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
{
    fn of<N>(graph: &Graph<K, V, R, N>, dep: &Dep<K>) -> Result<Option<Self>, Error<N::Error>>
    where
        N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send>
            + Clone
            + Send
            + Sync,
    {
        Ok(Some(match dep {
            Dep::Node { node, .. } if graph.branch.obligations.get(*node).is_some() => {
                return Ok(None)
            }
            Dep::Node { node, tolerant, .. } => match graph.branch.slots.get(*node) {
                Some(slot) => Self::Node {
                    node: graph.id(*node),
                    tolerant: *tolerant,
                    value: slot.value.clone(),
                },
                // Every node read has a slot; a read of one without is not
                // remembered.
                None => return Ok(None),
            },
            Dep::Row {
                source,
                key,
                aspects,
                ..
            } => Self::Row {
                source: *source,
                key: key.clone(),
                aspects: *aspects,
                row: graph.row_at(*source, key)?,
            },
            Dep::Range { .. } => return Ok(None),
        }))
    }

    /// Whether reading again in `graph` would see this content. A node not
    /// up to date, or a target the graph does not have, never matches.
    fn still_seen<N>(&self, graph: &Graph<K, V, R, N>) -> Result<bool, Error<N::Error>>
    where
        N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send>
            + Clone
            + Send
            + Sync,
    {
        Ok(match self {
            Self::Node { node, value, .. } => {
                let index = node.index();
                graph.check(*node).is_ok()
                    && !graph.branch.marks[index]
                    && graph.branch.obligations.get(index).is_none()
                    && graph
                        .branch
                        .slots
                        .get(index)
                        .is_some_and(|slot| slot.value == *value)
            }
            Self::Row {
                source, key, row, ..
            } => match graph.branch.sources.get(*source) {
                Some(state) => {
                    let now = state.rows.get(key).map_err(Error::SourceRead)?;
                    now.as_deref() == row.as_ref()
                }
                None => false,
            },
        })
    }

    /// This read as a dependency; its stamps are observed again before use.
    fn as_dep(&self) -> Dep<K> {
        match self {
            Self::Node { node, tolerant, .. } => Dep::Node {
                node: node.index(),
                seen: Stamp::ZERO,
                tolerant: *tolerant,
            },
            Self::Row {
                source,
                key,
                aspects,
                row,
            } => Dep::Row {
                source: *source,
                key: key.clone(),
                aspects: *aspects,
                read_at: Stamp::ZERO,
                present: row.is_some(),
            },
        }
    }
}
