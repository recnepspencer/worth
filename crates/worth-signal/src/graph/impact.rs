//! Read-only forward cones over the same reverse indexes as commit.
//! The walk owns sparse marks, so it neither copies nor changes dirtiness.

use std::collections::{BTreeMap, BTreeSet};
use worth_ptree::{Crossing, RegionLaw};

use super::dependency::Dep;
use super::{Graph, GraphKey, GraphRow, GraphStore, GraphValue, NoRegions, NodeId, SourceId};
use crate::kernel::{extend_cone, NodeFlags};
use crate::Error;

/// At most this many edges from the subject and this many distinct
/// answers. A zero limit admits no dependent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CausalBudget {
    pub max_depth: usize,
    pub max_nodes: usize,
}

/// A change to a node's value, to a logical key of a source, or to where a
/// row of a source lies.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImpactSeed<K, G: RegionLaw = NoRegions> {
    Node(NodeId),
    Row(SourceId, K),
    Region(SourceId, Crossing<G>),
}

/// Distinct downstream readers, direct readers at depth one.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Impact<T = NodeId> {
    pub readers: Vec<(usize, T)>,
    pub truncated: bool,
}

#[derive(Default)]
struct Visited(BTreeSet<usize>);

impl NodeFlags for Visited {
    fn flag(&self, at: usize) -> bool {
        self.0.contains(&at)
    }

    fn raise(&mut self, at: usize) {
        self.0.insert(at);
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    fn direct_readers(
        &self,
        seeds: &[ImpactSeed<K, G>],
        limit: usize,
    ) -> Result<Vec<usize>, Error<N::Error>> {
        let mut direct = BTreeSet::new();
        let mut add = |reader| {
            // Keep the least readers and one truncation witness, even
            // when the last seed contributes the first reader.
            direct.insert(reader);
            if direct.len() > limit.saturating_add(1) {
                direct.pop_last();
            }
        };
        for seed in seeds {
            let upstream = match seed {
                ImpactSeed::Node(node) => {
                    self.check(*node)?;
                    node.index()
                }
                ImpactSeed::Region(source, change) => {
                    self.region_readers(*source, change, &mut add)?;
                    continue;
                }
                ImpactSeed::Row(source, key) => {
                    let state = self.source_state(source.index())?;
                    let Some((node, _)) = state.producer_of(key) else {
                        // Invalidation conservatively wakes all scans of
                        // the bundle. Inspection names only readers of
                        // the logical part the caller asked about.
                        state.readers_at(key, |reader, ordinal| {
                            let dep = ordinal.and_then(|i| {
                                self.branch
                                    .slots
                                    .get(reader)?
                                    .deps
                                    .targets
                                    .get(worth_id::u32_to_usize(i))
                            });
                            if let Some(Dep::Range { keys, .. }) = dep
                                && let Some(part) = &keys.part
                                && !state.layout.alike(part, key)
                            {
                                return;
                            }
                            add(reader);
                        });
                        continue;
                    };
                    node
                }
            };
            self.branch.dependents.of(upstream).for_each(&mut add);
        }
        Ok(direct.into_iter().collect())
    }

    /// Who depends on changes at `seeds`, without invalidating, settling
    /// or waking anyone. A produced key is read through its producer.
    pub fn impact(
        &self,
        seeds: &[ImpactSeed<K, G>],
        fuel: CausalBudget,
    ) -> Result<Impact, Error<N::Error>> {
        let direct = self.direct_readers(seeds, fuel.max_nodes)?;
        Ok(walk(
            &self.branch.dependents,
            &self.branch.subscribed,
            &direct,
            fuel,
            |node| Some(self.id(node)),
        ))
    }

    /// Prepare a reusable traversal for one source with additional, already disclosed output-to-input
    /// edges. Temporary indices live only in this walk, never in a NodeId.
    pub fn impact_rows(
        &self,
        source: SourceId,
        memos: &BTreeMap<K, BTreeSet<(K, bool)>>,
        output: impl Fn(NodeId) -> Option<K>,
    ) -> Result<impl Fn(K, CausalBudget) -> ImpactResult<K, N::Error>, Error<N::Error>> {
        let mut readers = BTreeMap::<&K, Vec<usize>>::new();
        let mut links = self.branch.dependents.clone();
        let mut subscribed = self.branch.subscribed.clone();
        let base = links.len();
        let limit = crate::kernel::MAX_NODES;
        if memos.len() > limit.saturating_sub(base) {
            return Err(Error::NodeLimit { limit });
        }
        let outputs: Vec<_> = memos.keys().collect();
        let mut indices = BTreeMap::new();
        for &out in &outputs {
            indices.insert(out, links.len());
            links.push_node();
            subscribed.push(false);
        }
        for (out, inputs) in memos {
            let Some(&reader) = indices.get(out) else {
                continue;
            };
            for (input, child) in inputs {
                if *child {
                    if let Some(&upstream) = indices.get(input) {
                        links.link(upstream, reader);
                    }
                } else {
                    if input != out {
                        readers.entry(input).or_default().push(reader);
                    }
                    if let Some((upstream, _)) = self.producer_of(source.index(), input) {
                        links.link(upstream, reader);
                    }
                }
            }
        }
        Ok(move |key: K, fuel: CausalBudget| {
            let mut direct =
                self.direct_readers(&[ImpactSeed::Row(source, key.clone())], fuel.max_nodes)?;
            if let Some(extra) = readers.get(&key) {
                direct.extend(extra);
            }
            Ok(walk(
                &links,
                &subscribed,
                &direct,
                fuel,
                |node| match node.checked_sub(base) {
                    Some(i) => outputs.get(i).map(|k| (*k).clone()),
                    None => output(self.id(node)),
                },
            ))
        })
    }
}

type ImpactResult<K, E> = Result<Impact<K>, Error<E>>;

fn walk<T>(
    links: &super::dependents::Dependents,
    subscribed: &super::flags::Flags,
    direct: &[usize],
    fuel: CausalBudget,
    project: impl Fn(usize) -> Option<T>,
) -> Impact<T> {
    let cone = extend_cone(
        links.lists(),
        subscribed,
        direct,
        &mut Visited::default(),
        Some((fuel.max_depth, fuel.max_nodes)),
    );
    let mut depth = 1;
    let mut ends = cone.ends.into_iter().peekable();
    let readers = cone
        .entered
        .into_iter()
        .enumerate()
        .filter_map(|(i, node)| {
            if ends.next_if_eq(&i).is_some() {
                depth += 1;
            }
            project(node).map(|v| (depth, v))
        })
        .collect();
    Impact {
        readers,
        truncated: cone.truncated,
    }
}
