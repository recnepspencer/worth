use super::*;

/// The pairs whose boxes are no further apart than the clearance.
pub(super) fn expected(blocks: &[(EntityRef<Block>, SpatialBox<3>)]) -> BTreeSet<Pair> {
    let mut pairs = BTreeSet::new();
    for (a, first) in blocks {
        for (b, second) in blocks {
            let apart = (0..3).any(|axis| {
                first.min()[axis] - second.max()[axis] > PAD
                    || second.min()[axis] - first.max()[axis] > PAD
            });
            if a < b && !apart {
                pairs.insert((a.id(), b.id()));
            }
        }
    }
    pairs
}
