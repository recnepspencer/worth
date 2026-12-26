//! Recording a region as a read.
use super::{GraphKey, GraphRow, GraphStore, GraphValue, Pending, Reads, SourceId};
use worth_ptree::RegionLaw;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Reads<'_, K, V, R, N, G>
{
    /// Depends on `region` of `source` whether or not the computation found
    /// a row in it: a commit whose [`crossings`](crate::Batch::crossings)
    /// cross it re-evaluates the reader. Call it in read order, beside the
    /// lookup it stands for.
    pub fn region(&mut self, source: SourceId, region: G::Region) -> Result<(), Pending> {
        self.source(source)?;
        self.deps.region(source.index(), region);
        Ok(())
    }
}
