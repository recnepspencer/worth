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
//! [`FreshNode`]: crate::FreshNode

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_id::Stamp;

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::Graph;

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
/// evaluations without any lock between them.
///
/// Each recipe keeps its `per_recipe` most recent entries; older ones are
/// evicted first.
pub struct TierTwoCache<K, V> {
    per_recipe: usize,
    entries: Arc<BTreeMap<RecipeId, Arc<VecDeque<Entry<K, V>>>>>,
}

impl<K, V> Clone for TierTwoCache<K, V> {
    fn clone(&self) -> Self {
        Self {
            per_recipe: self.per_recipe,
            entries: Arc::clone(&self.entries),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Entry<K, V> {
    reads: Vec<Observed<K, V>>,
    output: Option<V>,
}

/// One read and the content it saw.
#[derive(Clone)]
enum Observed<K, V> {
    Node {
        node: usize,
        tolerant: bool,
        value: Option<V>,
    },
    Row {
        source: usize,
        key: K,
        aspects: AspectMask,
        value: Option<V>,
    },
}

impl<K, V> TierTwoCache<K, V> {
    pub fn new(per_recipe: NonZeroUsize) -> Self {
        Self {
            per_recipe: per_recipe.get(),
            entries: Arc::new(BTreeMap::new()),
        }
    }

    /// How many entries the memo holds across recipes.
    pub fn len(&self) -> usize {
        self.entries.values().map(|entries| entries.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> TierTwoCache<K, V> {
    /// The output and reads of an entry for `recipe` whose every read sees
    /// the same content in `graph` now, newest entry first.
    pub(crate) fn lookup(
        &self,
        graph: &Graph<K, V>,
        recipe: RecipeId,
    ) -> Option<(Option<V>, Vec<Dep<K>>)> {
        let entry = self
            .entries
            .get(&recipe)?
            .iter()
            .find(|entry| entry.reads.iter().all(|read| read.still_seen(graph)))?;
        let deps = entry.reads.iter().map(|read| read.as_dep(graph)).collect();
        Some((entry.output.clone(), deps))
    }

    /// Records that `deps`, as `graph` holds them now, produced `output`.
    pub(crate) fn insert(&mut self, entry: Entry<K, V>, recipe: RecipeId) {
        let entries = Arc::make_mut(&mut self.entries).entry(recipe).or_default();
        let entries = Arc::make_mut(entries);
        entries.push_front(entry);
        entries.truncate(self.per_recipe);
    }

    /// The entry recording that `deps`, as `graph` holds them now, produced
    /// `output`; none if they include a range scan or an async node.
    pub(crate) fn entry(
        graph: &Graph<K, V>,
        deps: &[Dep<K>],
        output: Option<V>,
    ) -> Option<Entry<K, V>> {
        let reads = deps
            .iter()
            .map(|dep| Observed::of(graph, dep))
            .collect::<Option<_>>()?;
        Some(Entry { reads, output })
    }
}

impl<K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> Observed<K, V> {
    fn of(graph: &Graph<K, V>, dep: &Dep<K>) -> Option<Self> {
        Some(match dep {
            Dep::Node { node, .. } if graph.obligations.get(*node).is_some() => return None,
            Dep::Node { node, tolerant, .. } => Self::Node {
                node: *node,
                tolerant: *tolerant,
                value: graph.nodes[*node].value.clone(),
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
                value: {
                    let Ok(row) = graph.sources[*source].rows.get(key);
                    row.map(|row| row.value.clone())
                },
            },
            Dep::Range { .. } => return None,
        })
    }

    /// Whether reading again in `graph` would see this content. A node not
    /// up to date, or a target the graph does not have, never matches.
    fn still_seen(&self, graph: &Graph<K, V>) -> bool {
        match self {
            Self::Node { node, value, .. } => {
                *node < graph.nodes.len()
                    && !graph.marks[*node]
                    && graph.obligations.get(*node).is_none()
                    && graph.nodes[*node].value == *value
            }
            Self::Row {
                source, key, value, ..
            } => graph.sources.get(*source).is_some_and(|rows| {
                let Ok(row) = rows.rows.get(key);
                row.as_deref().map(|row| &row.value) == value.as_ref()
            }),
        }
    }

    fn as_dep(&self, graph: &Graph<K, V>) -> Dep<K> {
        let dep = match self {
            Self::Node { node, tolerant, .. } => Dep::Node {
                node: *node,
                seen: Stamp::ZERO,
                tolerant: *tolerant,
            },
            Self::Row {
                source,
                key,
                aspects,
                value,
            } => Dep::Row {
                source: *source,
                key: key.clone(),
                aspects: *aspects,
                read_at: Stamp::ZERO,
                present: value.is_some(),
            },
        };
        graph.reobserved(&dep)
    }
}
