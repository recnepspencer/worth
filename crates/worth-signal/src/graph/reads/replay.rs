//! Re-recording a pure host computation on a different graph snapshot.
use super::super::dependency::Holds;
use super::super::hydrate::dep_of;
use super::super::settled::SettledRead;
use super::super::stage::SnapshotId;
use super::{GraphKey, GraphRow, GraphStore, GraphValue, NoRegions, Reads, SourceId};
use crate::graph::Graph;
use worth_ptree::{Crossing, RegionLaw};

/// One commit outside a speculative computation, as its rows and keys
/// changed between its own before and after states.
// v2-guard: plain-data
pub struct OutsidePhase<'a, K, G: RegionLaw = NoRegions> {
    pub crossings: &'a [(SourceId, Crossing<G>)],
    /// Every key changed, as the source's rows are keyed.
    pub keys: &'a [(SourceId, K)],
}

impl<K: Ord, G: RegionLaw> OutsidePhase<'_, K, G> {
    fn reaches(&self, read: &SettledRead<K, G>) -> bool {
        match read {
            SettledRead::Region { source, region } => (self.crossings.iter())
                .any(|(changed, crossing)| changed == source && crossing.crosses(region)),
            // A private write can hide an outside edit behind an equal
            // count and stamp.
            SettledRead::Range {
                source, low, high, ..
            } => (self.keys.iter())
                .any(|(changed, key)| changed == source && low <= key && key <= high),
            SettledRead::Node { .. } | SettledRead::Row { .. } => false,
        }
    }
}

/// Proof, for one receiving graph as it stands, that no outside phase since
/// a computation's base crossed a region it read or touched a key in a range
/// it read. It holds the reads it was made for, and only
/// [`Graph::clear_reads`] makes one.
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
    /// Tests `reads`, computed elsewhere, against every phase from their
    /// base to this graph, each on its own: a row that enters a region and
    /// leaves it again still counts. A phase whose evidence is gone is
    /// `None`, and leaves nothing proved. The computation's own writes are
    /// not an outside phase; the host checks those itself.
    pub fn clear_reads<'r, 'a>(
        &self,
        reads: &'r [SettledRead<K, G>],
        outside: impl IntoIterator<Item = Option<OutsidePhase<'a, K, G>>>,
    ) -> Option<ReadsClear<'r, K, V, R, N, G>>
    where
        K: 'a,
    {
        for phase in outside {
            let phase = phase?;
            if reads.iter().any(|read| phase.reaches(read)) {
                return None;
            }
        }
        Some(ReadsClear {
            reads,
            receiver: self.snapshot_id(),
        })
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
