//! Batched closed-box intersection as dominance reporting. For each axis
//! require a.low <= b.high and -a.high <= -b.low. Split the two lists at
//! their highest differing bit. Only equal halves need another comparison
//! on this axis. The lower-to-upper cross product advances one dimension,
//! the reverse product is impossible. At fixed coordinate width and six
//! dimensions the partition work is bounded per posting independently of
//! clean population. Only actual hits reach the Cartesian product.
use super::{
    index::{ordered, signed},
    Arc, BTreeMap, BTreeSet, Dag, Error, Footprint, Item, RankedFootprint,
};

type Root = (usize, Item, Vec<Arc<RankedFootprint>>);
pub(super) fn connect(roots: &[Root], dag: &mut Dag) -> Result<(), Error> {
    let mut earlier = BTreeMap::new();
    let mut barriers = Vec::new();
    let mut since = Vec::new();
    let mut keys = BTreeMap::<_, Vec<_>>::new();
    let mut boxes = Vec::new();
    let mut intervals = Vec::new();
    // Transitive reduction at strict rank boundaries. Peers at equal
    // rank cannot stand in for each other, including on a barrier rank.
    for group in roots.chunk_by(|a, b| a.1 .0 == b.1 .0) {
        let mut here = Vec::new();
        let mut touched = BTreeMap::<_, BTreeSet<_>>::new();
        for (slot, (_, id), values) in group {
            let item = *slot;
            for &writer in &barriers {
                dag.edge(writer, item)?
            }
            for posting in values {
                for named in posting.references() {
                    if let Some(&writer) = earlier.get(named) {
                        dag.edge(writer, item)?
                    }
                }
                match posting.extent() {
                    Footprint::All => {
                        for &writer in &since {
                            dag.edge(writer, item)?
                        }
                        here.push(item);
                    }
                    Footprint::Keys(values) => {
                        for key in values {
                            touched.entry(*key).or_default().insert(item);
                        }
                    }
                    Footprint::Interval { low, high } => {
                        if low > high {
                            return Err(Error::Schema("inverted footprint interval"));
                        }
                        intervals.push((
                            item,
                            [signed(*low), !signed(*high)],
                            [signed(*high), !signed(*low)],
                        ));
                    }
                    Footprint::SpatialBox3D { min, max } => {
                        if min
                            .iter()
                            .zip(max)
                            .any(|(l, h)| !l.is_finite() || !h.is_finite() || l > h)
                        {
                            return Err(Error::Schema("invalid spatial footprint"));
                        }
                        let [a, b, c] = min.map(ordered);
                        let [x, y, z] = max.map(ordered);
                        boxes.push((item, [a, !x, b, !y, c, !z], [x, !a, y, !b, z, !c]));
                    }
                }
            }
            earlier.insert(*id, item);
        }
        for (key, current) in touched {
            let previous = keys.entry(key).or_default();
            for &writer in previous.iter() {
                for &reader in &current {
                    dag.edge(writer, reader)?
                }
            }
            *previous = current.into_iter().collect();
        }
        if !here.is_empty() {
            barriers = here;
            since.clear();
        }
        since.extend(group.iter().map(|r| r.0));
    }
    intersections(&boxes, dag)?;
    intersections(&intervals, dag)
}

type Entry<const D: usize> = (usize, [u64; D], [u64; D]);

fn intersections<const D: usize>(postings: &[Entry<D>], dag: &mut Dag) -> Result<(), Error> {
    if postings.len() < 2 {
        return Ok(());
    }
    let all: Vec<_> = postings.iter().collect();
    let mut stack = vec![(all.clone(), all, 0)];
    while let Some((left, right, axis)) = stack.pop() {
        if left.is_empty() || right.is_empty() {
            continue;
        }
        if axis == D {
            for a in left {
                for b in &right {
                    if a.0 < b.0 {
                        dag.edge(a.0, b.0)?;
                    }
                }
            }
            continue;
        }
        let lo = |x: &&Entry<D>| x.1.get(axis).copied().unwrap_or_default();
        let hi = |x: &&Entry<D>| x.2.get(axis).copied().unwrap_or_default();
        let bounds = |(l, h): (u64, u64), x: u64| (l.min(x), h.max(x));
        let (l, m) = left.iter().map(lo).fold((u64::MAX, 0), bounds);
        let (n, h) = right.iter().map(hi).fold((u64::MAX, 0), bounds);
        if l > h {
            continue;
        }
        if m <= n {
            stack.push((left, right, axis + 1));
            continue;
        }
        let bit = 1u64 << (63 - (l.min(n) ^ m.max(h)).leading_zeros());
        let (a, b): (Vec<_>, Vec<_>) = left.into_iter().partition(|x| lo(x) & bit == 0);
        let (c, d): (Vec<_>, Vec<_>) = right.into_iter().partition(|x| hi(x) & bit == 0);
        if !a.is_empty() && !d.is_empty() {
            stack.push((a.clone(), d.clone(), axis + 1));
        }
        stack.push((a, c, axis));
        stack.push((b, d, axis));
    }
    Ok(())
}
