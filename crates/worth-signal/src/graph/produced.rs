//! Produced keys: rows a derived node's output stands for.
//!
//! A node declared with [`produces`](crate::Signal::produces) owns its
//! keys: each source maps them, in a persistent tree a fork shares whole,
//! to the producer's slot. A read of a produced key is a dependency on the
//! producer, so it waits while the producer is dirty (`Blocked`) and is
//! pushed the moment the producer's output moves past early cutoff: a chain
//! of producers of any depth settles in one eager pass, and a cycle through
//! produced keys is refused like any other.
//!
//! Declaring a producer takes its keys away from the snapshot rows that
//! nodes may already have read there: each such reader is dirtied and made
//! to recompute, so it reads the producer from then on. Removing a
//! producer gives the keys back; its readers recompute, as readers of any
//! removed node do.

use std::collections::BTreeSet;
use std::sync::Arc;
use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::node::{NodeId, Produce};
use crate::graph::settled::SettledRead;
use crate::graph::source::Producer;
use crate::graph::Graph;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Collect only new invalidations caused by adding produced keys.
    pub fn track_registration_wakes(&mut self) {
        self.branch.scratch.registration_wakes = Some(Vec::new());
    }

    pub fn take_registration_wakes(&mut self) -> Vec<NodeId> {
        self.branch
            .scratch
            .registration_wakes
            .take()
            .unwrap_or_default()
    }

    /// The producer of `key` in `source`, if a node produces it.
    pub(super) fn producer_of(&self, source: usize, key: &K) -> Option<Producer> {
        self.branch.sources.get(source)?.producer_of(key)
    }

    pub(super) fn observes_projection(&self, node: usize) -> bool {
        self.schema
            .derived(node)
            .is_some_and(|d| d.same_observed.is_some())
    }

    /// The row producer `node` makes for its `ordinal`th produced key from
    /// its settled output; `None` while it has no output.
    pub(super) fn produced_row(
        &self,
        (node, ordinal): Producer,
        seen: worth_id::Stamp,
    ) -> Option<R> {
        let produce = self
            .schema
            .derived(node)?
            .produces
            .get(worth_id::u32_to_usize(ordinal))?;
        let super::Serving::Ready(value) = self.served(node) else {
            return None;
        };
        (produce.row)(value, seen)
    }

    /// Refuses produced keys in unknown sources, and keys another node or
    /// this declaration already produces.
    pub(super) fn admit_produces(&self, produces: &[Produce<K, V, R>]) -> Result<(), Error> {
        for (at, produce) in produces.iter().enumerate() {
            let source = produce.source;
            if source.index() >= self.branch.sources.len() {
                return Err(Error::UnknownSource { source });
            }
            if let Some((producer, _)) = self.producer_of(source.index(), &produce.key) {
                return Err(Error::DuplicateObligation {
                    node: self.id(producer),
                });
            }
            let earlier = produces.iter().take(at);
            if earlier
                .into_iter()
                .any(|other| other.source == source && other.key == produce.key)
            {
                return Err(Error::DuplicateObligation {
                    node: self.next_id(),
                });
            }
        }
        Ok(())
    }

    /// Maps the admitted `produces` of `node` to it, and dirties every node
    /// that read one of those keys from the snapshot, making it recompute.
    pub(super) fn register_produces(&mut self, node: usize, produces: &Arc<Vec<Produce<K, V, R>>>) {
        if produces.is_empty() {
            return;
        }
        let mut seeds = std::mem::take(&mut self.branch.scratch.seeds);
        for (ordinal, produce) in (0..=u32::MAX).zip(produces.iter()) {
            let Some(state) = self.branch.sources.get_mut(produce.source.index()) else {
                continue;
            };
            let Ok(produced) = state.produced.insert(produce.key.clone(), (node, ordinal));
            state.produced = produced;
            state.readers_at(&produce.key, |reader, _| seeds.push(reader));
        }
        for reader in &seeds {
            if let Some(slot) = self.branch.slots.get_mut(*reader) {
                slot.recompute = true;
            }
        }
        // Those readers change between commits: no node hydration started
        // stands as its exporter settled it any more.
        if !seeds.is_empty() {
            self.branch.hydrated.forget();
        }
        let revision = self.branch.revision;
        let declared = self.mark_seeds(revision, &seeds);
        if let Some(wakes) = &mut self.branch.scratch.registration_wakes {
            wakes.extend_from_slice(declared.entered());
        }
        seeds.clear();
        self.branch.scratch.seeds = seeds;
    }

    /// Gives every key the removed `node` produced back to its snapshot.
    pub(super) fn unregister_produces(&mut self, node: usize) {
        let Some(derived) = self.schema.derived(node) else {
            return;
        };
        let produces = Arc::clone(&derived.produces);
        for produce in produces.iter() {
            if let Some(state) = self.branch.sources.get_mut(produce.source.index()) {
                let Ok(produced) = state.produced.remove(&produce.key);
                state.produced = produced;
            }
        }
    }

    /// Whether every key produced inside a range `reads` scans, of the part
    /// it scans if it names one, is also read as its producer: a scan over
    /// such a key reads that producer, so settled reads without it were
    /// made before the producer existed. The node reads it checks against
    /// are collected once, and only for a range over produced keys.
    pub(super) fn ranges_read_producers(&self, reads: &[SettledRead<K, G>]) -> bool {
        let mut nodes_read: Option<BTreeSet<NodeId>> = None;
        for read in reads {
            let SettledRead::Range { source, keys, .. } = read else {
                continue;
            };
            let super::dependency::RangeKeys { low, high, part } = keys.as_ref();
            let Some(state) = self.branch.sources.get(source.index()) else {
                continue;
            };
            if state.produced.is_empty() || low > high {
                continue;
            }
            let nodes_read = nodes_read.get_or_insert_with(|| {
                reads
                    .iter()
                    .filter_map(|read| match read {
                        SettledRead::Node { node, observed, .. }
                            if *observed == self.observes_projection(node.index()) =>
                        {
                            Some(*node)
                        }
                        SettledRead::Node { .. }
                        | SettledRead::Row { .. }
                        | SettledRead::Range { .. }
                        | SettledRead::Region { .. } => None,
                    })
                    .collect()
            });
            let mut all = true;
            let Ok(_entered) = state.produced.visit(
                low..=high,
                |_| true,
                |key, (node, _)| {
                    let read = part
                        .as_ref()
                        .is_none_or(|part| state.layout.alike(part, key));
                    all &= !read || nodes_read.contains(&self.id(*node));
                },
            );
            if !all {
                return false;
            }
        }
        true
    }

    /// Whether every produced key maps to a live producer declaring it, and
    /// every live producer's keys are mapped to it.
    pub(super) fn produced_agree(&self) -> bool {
        let mut declared = 0;
        for node in 0..self.branch.slots.len() {
            let Some(derived) = self.schema.derived(node) else {
                continue;
            };
            for (ordinal, produce) in (0..=u32::MAX).zip(derived.produces.iter()) {
                declared += 1;
                if self.producer_of(produce.source.index(), &produce.key) != Some((node, ordinal)) {
                    return false;
                }
            }
        }
        let mapped: usize = self
            .branch
            .sources
            .iter()
            .map(|state| state.produced.len())
            .sum();
        mapped == declared
    }
}
