//! Paged reverse-edge storage seam for `worth-signal`.
//!
//! A caller whose derived state lives on persistent pages implements
//! [`EdgeStore`] over its paged trees so [`extend_cone_with_store`] and
//! [`Graph::impact_with_store`] run the exact same breadth-first forward-cone
//! walk without hydrating the entire graph into RAM.

use std::collections::{BTreeSet, VecDeque};

use worth_ptree::{Crossing, RegionLaw};

use super::{CausalBudget, Graph, GraphKey, GraphRow, GraphStore, GraphValue, Impact, NoRegions};

/// One reverse-edge update applied to a paged [`EdgeStore`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EdgeDelta<K, R, G: RegionLaw = NoRegions> {
    PutRange {
        reader: R,
        low: K,
        high: K,
    },
    RemoveRange {
        reader: R,
        low: K,
        high: K,
    },
    PutRegion {
        reader: R,
        ordinal: u64,
        region: G::Region,
    },
    RemoveRegion {
        reader: R,
        ordinal: u64,
        region: G::Region,
    },
    PutProducer {
        key: K,
        producer: R,
    },
    RemoveProducer {
        key: K,
    },
}

/// Starting point for a forward cone walk over an [`EdgeStore`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EdgeSeed<K, R, G: RegionLaw = NoRegions> {
    Reader(R),
    Row(K),
    Region(Crossing<G>),
}

/// Paged reverse-edge storage: maps changed rows and crossed regions to the
/// readers that observed them, and accepts batched delta updates.
// v2-guard: law-trait
pub trait EdgeStore<K, G: RegionLaw = NoRegions> {
    type Reader: Ord + Clone;
    type Error;

    /// Reports every reader whose recorded point or range read covers `key`.
    fn readers_of_row(
        &self,
        key: &K,
        each: &mut dyn FnMut(Self::Reader),
    ) -> Result<(), Self::Error>;

    /// Reports every reader whose recorded region `crossing` crossed.
    fn readers_of_region(
        &self,
        crossing: &Crossing<G>,
        each: &mut dyn FnMut(Self::Reader),
    ) -> Result<(), Self::Error>;

    /// Applies `deltas` atomically to this reverse-edge index.
    fn apply_edge_deltas(
        &mut self,
        deltas: &[EdgeDelta<K, Self::Reader, G>],
    ) -> Result<(), Self::Error>;
}

/// Breadth-first forward-cone walk over a paged [`EdgeStore`], matching
/// [`crate::kernel::extend_cone`] without loading unaffected graph nodes.
pub fn extend_cone_with_store<K, G, S>(
    store: &S,
    seeds: &[EdgeSeed<K, S::Reader, G>],
    visited: &mut BTreeSet<S::Reader>,
    fuel: Option<CausalBudget>,
    output: impl FnMut(&S::Reader) -> Result<Option<K>, S::Error>,
) -> Result<Impact<S::Reader>, S::Error>
where
    G: RegionLaw,
    S: EdgeStore<K, G>,
{
    extend_cone_inner(store, seeds, visited, fuel, output)
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Forward cone of `seeds` walked directly over `store`, bounded by `fuel`.
    pub fn impact_with_store<S: EdgeStore<K, G>>(
        &self,
        store: &S,
        seeds: &[EdgeSeed<K, S::Reader, G>],
        fuel: CausalBudget,
        output: impl FnMut(&S::Reader) -> Result<Option<K>, S::Error>,
    ) -> Result<Impact<S::Reader>, S::Error> {
        let mut visited = BTreeSet::new();
        extend_cone_inner(store, seeds, &mut visited, Some(fuel), output)
    }
}

fn extend_cone_inner<K, G, S>(
    store: &S,
    seeds: &[EdgeSeed<K, S::Reader, G>],
    visited: &mut BTreeSet<S::Reader>,
    fuel: Option<CausalBudget>,
    mut output: impl FnMut(&S::Reader) -> Result<Option<K>, S::Error>,
) -> Result<Impact<S::Reader>, S::Error>
where
    G: RegionLaw,
    S: EdgeStore<K, G>,
{
    let direct = collect_direct(store, seeds, visited, fuel)?;
    let mut readers = Vec::new();
    let mut queue = VecDeque::new();
    let mut truncated = false;
    for reader in direct {
        if let Some(budget) = fuel
            && (budget.max_depth == 0 || readers.len() >= budget.max_nodes)
        {
            truncated = true;
            return Ok(Impact { readers, truncated });
        }
        visited.insert(reader.clone());
        readers.push((1, reader.clone()));
        queue.push_back((1_usize, reader));
    }
    let mut next_layer = BTreeSet::new();
    while let Some((depth, current)) = queue.pop_front() {
        let Some(key) = output(&current)? else {
            continue;
        };
        next_layer.clear();
        store.readers_of_row(&key, &mut |reader| {
            next_layer.insert(reader);
        })?;
        for reader in &next_layer {
            if visited.contains(reader) {
                continue;
            }
            if let Some(budget) = fuel
                && (depth >= budget.max_depth || readers.len() >= budget.max_nodes)
            {
                truncated = true;
                return Ok(Impact { readers, truncated });
            }
            visited.insert(reader.clone());
            readers.push((depth + 1, reader.clone()));
            queue.push_back((depth + 1, reader.clone()));
        }
    }
    Ok(Impact { readers, truncated })
}

/// The least unvisited direct readers, one more than `fuel` admits so the walk
/// can witness its truncation. A visited reader spends none of that room.
fn collect_direct<K, G, S>(
    store: &S,
    seeds: &[EdgeSeed<K, S::Reader, G>],
    visited: &BTreeSet<S::Reader>,
    fuel: Option<CausalBudget>,
) -> Result<BTreeSet<S::Reader>, S::Error>
where
    G: RegionLaw,
    S: EdgeStore<K, G>,
{
    let mut direct = BTreeSet::new();
    let cap = fuel.map(|budget| budget.max_nodes.saturating_add(1));
    let mut add = |reader: S::Reader| {
        if visited.contains(&reader) {
            return;
        }
        direct.insert(reader);
        if let Some(limit) = cap
            && direct.len() > limit
        {
            direct.pop_last();
        }
    };
    for seed in seeds {
        match seed {
            EdgeSeed::Reader(reader) => add(reader.clone()),
            EdgeSeed::Row(key) => store.readers_of_row(key, &mut add)?,
            EdgeSeed::Region(crossing) => store.readers_of_region(crossing, &mut add)?,
        }
    }
    Ok(direct)
}
