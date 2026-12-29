//! Re-recording a pure host computation on a different graph snapshot.
use super::super::dependency::Holds;
use super::super::hydrate::dep_of;
use super::super::settled::SettledRead;
use super::super::stage::SnapshotId;
use super::{GraphKey, GraphRow, GraphStore, GraphValue, Reads};
use crate::graph::Graph;
use worth_ptree::RegionLaw;

/// Saved reads bound to one state of the receiving graph by [Graph::clear_reads].
pub struct ReadsClear<'r, K, V, R, N, G: RegionLaw>
where
    N: GraphStore<K, R>,
{
    reads: &'r [SettledRead<K, G>],
    receiver: SnapshotId<K, V, R, N, G>,
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Bind saved reads to this snapshot for [Reads::replay_exact]. The host
    /// must first validate changes to regions it maintains outside the graph.
    pub fn clear_reads<'r>(&self, reads: &'r [SettledRead<K, G>]) -> ReadsClear<'r, K, V, R, N, G> {
        ReadsClear {
            reads,
            receiver: self.snapshot_id(),
        }
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Reads<'_, K, V, R, N, G>
{
    /// Record the exact observations `clear` was made for, only on the graph
    /// and in the state it was made for, and only if every binding and stamp
    /// still holds. On failure nothing is recorded. The host must establish the same
    /// producer identities and projected keys, including any remapped private
    /// writes, and validate dependencies outside the graph separately.
    /// Producers calling [Self::revision] cannot transfer results across
    /// graphs because the read list omits that observation. Tolerant reads
    /// lack an exact value stamp. Held values would lose their inherited hold.
    pub fn replay_exact(
        &mut self,
        clock: crate::Tick,
        clear: &ReadsClear<'_, K, V, R, N, G>,
    ) -> bool {
        let reads = clear.reads;
        if clock != self.graph.clock()
            || !self.graph.stands(&clear.receiver)
            || !self.exact_reads_hold(reads)
        {
            return false;
        }
        for read in reads {
            self.deps.push(dep_of(read.clone()));
        }
        true
    }

    fn exact_reads_hold(&self, reads: &[SettledRead<K, G>]) -> bool {
        if !self.graph.ranges_read_producers(reads) {
            return false;
        }
        for (at, read) in reads.iter().enumerate() {
            let bound = match read {
                SettledRead::Node { node, tolerant, .. } => {
                    !tolerant
                        && self.graph.check(*node).is_ok()
                        && self
                            .graph
                            .displayed(node.index())
                            .is_some_and(|(_, held)| !held)
                }
                SettledRead::Row { source, key, .. } => {
                    self.graph.producer_of(source.index(), key).is_none()
                }
                SettledRead::Range { .. } => true,
                SettledRead::Region { source, .. } => self.source(*source).is_ok(),
            };
            if !bound
                || !matches!(
                    self.graph.holds(&dep_of(read.clone()), None, at),
                    Ok(Holds::Yes)
                )
            {
                return false;
            }
        }
        true
    }
}
