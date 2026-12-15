//! One checkpoint pass flushes every retained commit's trees, and those
//! trees share most of their resident nodes. Each shared node is walked,
//! encoded and written once per pass, not once per tree that reaches it.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

use worth_id::HomeId;
use worth_ptree::{Count, Edit, Link, NodeBody, NodeStore, PTree};
use worth_relational::{
    put_tree, take_tree, Error, Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, TreeWire,
};
use worth_store::{PageRef, RamDisk, RamMedia, Store, StoreConfig};

/// A key that counts how often a page encodes it.
#[derive(Clone)]
struct Key(u64, Arc<AtomicU64>);

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}

impl PageCodec for Key {
    type Wire = u64;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<u64, Error> {
        self.1.fetch_add(1, Relaxed);
        Ok(self.0)
    }

    fn unwire(wire: u64, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self(wire, Arc::default()))
    }
}

type Paged = PagedTreeStore<Key, u64, Count>;
type Tree = PTree<Key, u64, Count, Paged>;

struct Fixture {
    _store: Store,
    pages: Pages,
    wires: Arc<AtomicU64>,
}

impl Fixture {
    fn new() -> Self {
        let config = StoreConfig::new(HomeId::from_bytes([31; 16]));
        let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), config).unwrap();
        let pages = Pages::recovering(store.checkpoint_reader().unwrap());
        pages.activate(&store).unwrap();
        Self {
            _store: store,
            pages,
            wires: Arc::default(),
        }
    }

    fn key(&self, at: u64) -> Key {
        Key(at, self.wires.clone())
    }

    fn tree(&self, keys: impl Iterator<Item = u64>) -> Tree {
        let empty = take_tree(None, &mut Incoming::new(&self.pages, Vec::new())).unwrap();
        empty
            .edit_batch(keys.map(|at| Edit::Put(self.key(at), at)))
            .unwrap()
    }

    /// Each tree's wire and root page, flushed in one checkpoint pass, and
    /// the key encodings and page writes that pass cost.
    fn checkpoint(&self, trees: &[&Tree]) -> (Vec<(TreeWire<u64>, PageRef)>, u64, u64) {
        let (wires, persists) = (self.wires.load(Relaxed), self.pages.persists());
        let roots = self
            .pages
            .flushing(|| {
                let put = |tree: &&Tree| {
                    let mut out = Outgoing::new(&self.pages);
                    let wire = put_tree(tree, &mut out)?;
                    Ok((wire, out.into_links()[0]))
                };
                trees.iter().map(put).collect::<Result<Vec<_>, Error>>()
            })
            .unwrap();
        let cost = self.wires.load(Relaxed) - wires;
        (roots, cost, self.pages.persists() - persists)
    }

    /// The distinct pages below `roots`, and the keys they hold: what
    /// encoding each node once costs.
    fn distinct(&self, roots: &[(TreeWire<u64>, PageRef)]) -> (u64, u64) {
        let store = take_tree::<Key, u64, Count>(None, &mut Incoming::new(&self.pages, vec![]))
            .unwrap()
            .store()
            .clone();
        let (mut seen, mut keys) = (BTreeSet::new(), 0);
        let mut todo: Vec<PageRef> = roots.iter().map(|(_, page)| *page).collect();
        while let Some(page) = todo.pop() {
            if !seen.insert(page) {
                continue;
            }
            let node = store.load(&page).unwrap();
            keys += match node.body() {
                NodeBody::Leaf(entries) => entries.len(),
                NodeBody::Branch(children) => {
                    todo.extend(children.iter().map(|child| match child.link() {
                        Link::Cold(page) => *page,
                        Link::Resident(_) => panic!("a persisted branch links a resident child"),
                    }));
                    children.len()
                }
            } as u64;
        }
        (seen.len() as u64, keys)
    }
}

/// `count` commits over `base` rows, each one row edit on top of the last,
/// scattered as edits to a large home are. Pages fold nodes of equal
/// content, so no edit here rebuilds a node it leaves unchanged.
fn commits(fixture: &Fixture, base: u64, count: u64) -> Vec<Tree> {
    let mut tree = fixture.tree((0..base).map(|row| row * 8));
    (0..count)
        .map(|at| {
            let row = (at * 61 % base) * 8 + 1;
            tree = tree.insert(fixture.key(row), at).unwrap();
            tree.clone()
        })
        .collect()
}

#[test]
fn sixty_four_commits_sharing_resident_nodes_encode_each_node_once() {
    let fixture = Fixture::new();
    let commits = commits(&fixture, 4_000, 64);
    let (roots, encoded, written) = fixture.checkpoint(&commits.iter().collect::<Vec<_>>());
    let (pages, keys) = fixture.distinct(&roots);
    assert_eq!(written, pages, "each distinct node is one page");
    assert_eq!(encoded, keys, "each distinct node is encoded once");
    // Encoding every commit's tree whole would cost 64 trees of ~4,000.
    assert!(encoded < 2 * 4_064 + 64 * 64, "{encoded} key encodings");
}

#[test]
fn an_abandoned_checkpoint_leaves_the_next_pass_nothing_to_answer_with() {
    let fixture = Fixture::new();
    let commits = commits(&fixture, 1_000, 8);
    let trees: Vec<_> = commits.iter().collect();
    let abandoned = fixture.pages.flushing(|| {
        for tree in &trees {
            put_tree(tree, &mut Outgoing::new(&fixture.pages))?;
        }
        Err::<(), _>(Error::Corrupt("the manifest write failed"))
    });
    assert!(abandoned.is_err());
    let (roots, encoded, written) = fixture.checkpoint(&trees);
    assert_eq!(fixture.distinct(&roots), (written, encoded));
    assert!(written > 0);
    for ((wire, root), tree) in roots.into_iter().zip(&commits) {
        let reopened =
            take_tree::<Key, u64, Count>(wire, &mut Incoming::new(&fixture.pages, vec![root]))
                .unwrap();
        assert!(reopened
            .iter()
            .map(|row| row.unwrap())
            .eq(tree.iter().map(|row| row.unwrap())));
    }
}

#[test]
fn trees_built_and_dropped_within_one_pass_never_answer_for_each_other() {
    let fixture = Fixture::new();
    let roots = fixture
        .pages
        .flushing(|| {
            (0..64)
                .map(|value| {
                    let tree = fixture
                        .tree(0..40)
                        .edit_batch((0..40).map(|at| Edit::Put(fixture.key(at), value)))?;
                    let mut out = Outgoing::new(&fixture.pages);
                    Ok((put_tree(&tree, &mut out)?, out.into_links()))
                })
                .collect::<Result<Vec<_>, Error>>()
        })
        .unwrap();
    for (value, (wire, links)) in (0..).zip(roots) {
        let tree =
            take_tree::<Key, u64, Count>(wire, &mut Incoming::new(&fixture.pages, links)).unwrap();
        assert!(
            tree.iter().all(|row| row.unwrap().1 == value),
            "tree {value}"
        );
    }
}

static OFFERS: AtomicU64 = AtomicU64::new(0);

fn offer(_: &Paged, _: worth_ptree::Eviction<Key, u64, Count, Paged>) {
    OFFERS.fetch_add(1, Relaxed);
}

#[test]
fn nodes_a_fixed_tree_flushed_first_are_still_offered_once_for_eviction() {
    let fixture = Fixture::new();
    let fixed = fixture.tree(0..2_000);
    let mut retained = fixed.insert(fixture.key(5_000), 1).unwrap();
    retained.evict_on_flush(offer);
    let mut later = retained.insert(fixture.key(5_001), 2).unwrap();
    later.evict_on_flush(offer);
    let before = OFFERS.load(Relaxed);
    let (roots, _, _) = fixture.checkpoint(&[&fixed, &retained, &later]);
    let (pages, _) = fixture.distinct(&roots[1..]);
    // Every node of the two retained trees once, then each of their roots.
    assert_eq!(OFFERS.load(Relaxed) - before, pages + 2);
}
