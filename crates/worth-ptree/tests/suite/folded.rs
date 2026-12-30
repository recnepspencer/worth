use crate::{page_codec::Codec, paged_store::PageStore, reopened, tree_shape, Paged, Seed};
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_ptree::{Edit, Folded, PTree};
use worth_value::{
    ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue, WorthSummary,
};

// Concatenate sequences modulo 2^64. Reversing even a single child
// changes the answer. The optional meter belongs to one test's leaves.
#[derive(Clone, Debug)]
struct Sequence(u64, u64, Option<Arc<AtomicUsize>>);

impl PartialEq for Sequence {
    fn eq(&self, other: &Self) -> bool {
        (self.0, self.1) == (other.0, other.1)
    }
}
impl Eq for Sequence {}

impl Sequence {
    fn one(n: u64) -> Self {
        Self(n, 257, None)
    }
}

impl WorthBinaryValue for Sequence {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("tree.sequence", 1);
    const MIN_WIRE_BYTES: usize = 16;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&(self.0, self.1))
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let (a, b) = input.read()?;
        Ok(Self(a, b, None))
    }
}

impl WorthSummary for Sequence {
    const MAX_WIRE_BYTES: usize = 16;
    fn empty() -> Self {
        Self(0, 1, None)
    }
    fn combine(&self, later: &Self) -> Self {
        let meter = self.2.as_ref().or(later.2.as_ref());
        if let Some(counter) = meter {
            counter.fetch_add(1, Ordering::Relaxed);
        }
        Self(
            self.0.wrapping_mul(later.1).wrapping_add(later.0),
            self.1.wrapping_mul(later.1),
            meter.cloned(),
        )
    }
    fn samples() -> Vec<Self> {
        vec![Self::empty(), Self::one(0), Self::one(u64::MAX)]
    }
}

impl Codec for Sequence {
    fn encode(&self, out: &mut Vec<u8>) {
        Codec::encode(&(self.0, self.1), out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let (a, b) = Codec::decode(input)?;
        Some(Self(a, b, None))
    }
}

impl Codec for Folded<Sequence> {
    fn encode(&self, out: &mut Vec<u8>) {
        Codec::encode(self.value(), out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        Codec::decode(input).map(Self::new)
    }
}

type Key = (u64, u64);
type Tree = Paged<Key, Sequence, Folded<Sequence>>;

fn linear<'a>(values: impl Iterator<Item = &'a u64>) -> Sequence {
    values.fold(Sequence::empty(), |s, &x| {
        Sequence(
            s.0.wrapping_mul(257).wrapping_add(x),
            s.1.wrapping_mul(257),
            None,
        )
    })
}

#[test]
fn lean_ordered_replacement_and_tie_vector() {
    let source = include_str!("../../../../proofs/lean/relational/Reduction.lean");
    let vector: Vec<u64> = source
        .split_once("def reduction_vector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect();
    let tree = Tree::new(PageStore::default())
        .insert((1, 3), Sequence::one(3))
        .unwrap()
        .insert((1, 2), Sequence::one(2))
        .unwrap()
        .insert((0, 1), Sequence::one(1))
        .unwrap();
    assert_eq!(tree.summary().value(), &linear([1, 2, 3].iter()));
    let updated = tree
        .edit_batch([
            Edit::Remove((1, 2)),
            Edit::Put((2, 2), Sequence::one(2)),
            Edit::Put((1, 3), Sequence::one(4)),
        ])
        .unwrap();
    assert_eq!(updated.summary().value(), &linear(vector.iter()));
}

#[test]
fn seeded_moves_replacements_splits_and_merges_match_ordered_map_after_reopen() {
    let mut seed = Seed(0xabc_9965);
    let mut tree = Tree::new(PageStore::default());
    let mut oracle = BTreeMap::new();
    let mut positions = BTreeMap::new();
    for step in 0..1600 {
        let id = if step < 400 { step } else { seed.below(400) };
        let mut edits = Vec::new();
        let old = positions.remove(&id);
        if let Some(key) = old {
            edits.push(Edit::Remove(key));
            oracle.remove(&key);
        }
        if step < 400 || seed.below(4) != 0 {
            let key = if step % 5 == 0 {
                old.unwrap_or((1, id))
            } else {
                (seed.below(16), id)
            };
            let x = seed.below(256);
            positions.insert(id, key);
            oracle.insert(key, x);
            edits.push(Edit::Put(key, Sequence::one(x)));
        }
        tree = tree.edit_owned(edits).unwrap();
        if step % 37 == 0 {
            tree = reopened(&tree);
            tree.store().evict_all();
            tree_shape::assert_shape(&tree);
            let fresh = Tree::new(PageStore::default())
                .edit_batch(
                    oracle
                        .iter()
                        .rev()
                        .map(|(&k, &v)| Edit::Put(k, Sequence::one(v))),
                )
                .unwrap();
            assert_eq!(fresh.summary(), tree.summary());
        }
        assert_eq!(tree.summary().value(), &linear(oracle.values()));
        let range = (3, 0)..(9, 0);
        assert_eq!(
            tree.range_summary(range.clone()).unwrap().value(),
            &linear(oracle.range(range).map(|(_, v)| v))
        );
    }
    let keys: Vec<_> = oracle.keys().copied().collect();
    for key in keys {
        oracle.remove(&key);
        tree = tree.remove(&key).unwrap();
        assert_eq!(tree.summary().value(), &linear(oracle.values()));
    }
}

#[test]
fn one_member_cost_stays_within_fanout_times_height() {
    for n in [100, 100_000] {
        let counter = Arc::new(AtomicUsize::new(0));
        let leaf = |n| Sequence(n, 257, Some(counter.clone()));
        let tree = PTree::<Key, Sequence, Folded<Sequence>>::default()
            .edit_owned((0..n).map(|i| Edit::Put((i / 2, i), leaf(i))))
            .unwrap();
        let height = tree.height().unwrap();
        for edits in [
            vec![Edit::Put((0, n), leaf(n))],
            vec![Edit::Put((0, 0), leaf(999))],
            vec![Edit::Remove((0, 0))],
            vec![
                Edit::Remove(((n - 1) / 2, n - 1)),
                Edit::Put((0, n - 1), leaf(n - 1)),
            ],
        ] {
            counter.store(0, Ordering::Relaxed);
            let next = tree.edit_batch(edits).unwrap();
            let count = counter.load(Ordering::Relaxed);
            let levels = height.max(next.height().unwrap());
            assert!(
                (1..=32 * levels).contains(&count),
                "{count} combines at {n} members and {levels} levels"
            );
        }

        // Repeated moves leave different page fills and run boundaries
        // from a packed bulk build. Exercise both ends of a move together.
        let mut seed = Seed(0x1234_5678);
        let mut keys = BTreeMap::new();
        let mut moved = tree;
        for _ in 0..1000 {
            let id = seed.below(n);
            let key = (seed.below(n / 2), id);
            let old = keys.insert(id, key).unwrap_or((id / 2, id));
            let before = moved.height().unwrap();
            counter.store(0, Ordering::Relaxed);
            moved = moved
                .edit_owned([Edit::Remove(old), Edit::Put(key, leaf(id))])
                .unwrap();
            let count = counter.load(Ordering::Relaxed);
            let levels = before.max(moved.height().unwrap());
            assert!(count <= 32*levels, "{count} combines after moving {old:?} to {key:?} at {n} members and {levels} levels");
        }
    }
}
